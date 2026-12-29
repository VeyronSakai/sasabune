use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::assets::Assets;
use crate::diagnostic::Diagnostic;
use crate::entity::Entity;
use crate::json::{self, ReadError, join};
use crate::registry::Registry;
use crate::transform::{Transform, TransformSource};
use crate::world::World;

/// 1 つのシーンから作れるエンティティの上限。入れ子の置き方の誤りで際限なく増えるのを止める。
const MAX_ENTITIES: usize = 100_000;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SceneSource {
    /// 置く側から変えられる値。`"$名前"` と書いた場所に入る。`$` で始まる文字列は `$$` と書く。
    #[serde(default)]
    params: BTreeMap<String, Param>,
    root: NodeSource,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Param {
    r#type: ParamType,
    default: Value,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum ParamType {
    Bool,
    I32,
    U32,
    F32,
    String,
}

impl ParamType {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Bool => value.is_boolean(),
            Self::I32 => value.as_i64().is_some_and(|value| i32::try_from(value).is_ok()),
            Self::U32 => value.as_u64().is_some_and(|value| u32::try_from(value).is_ok()),
            Self::F32 => value.as_f64().is_some_and(|value| (value as f32).is_finite()),
            Self::String => value.is_string(),
        }
    }
}

/// エンティティ 1 つ。`scene` を書くと、その場所に別のシーンを置く。
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NodeSource {
    name: String,
    /// シーンの一番上には書けない。置く側が決める。
    #[serde(default)]
    #[schemars(with = "Option<TransformSource>")]
    transform: Option<Value>,
    #[serde(default)]
    components: BTreeMap<String, Value>,
    #[serde(default)]
    children: Vec<NodeSource>,
    #[serde(default)]
    scene: Option<String>,
    #[serde(default)]
    args: BTreeMap<String, Value>,
}

pub(crate) type Args = BTreeMap<String, Value>;

/// シーンを展開する。検査と実行で同じ処理を使い、結果が食い違わないようにする。
pub(crate) struct Loader {
    assets: Assets,
    registry: Registry,
    scenes: BTreeMap<String, Option<Rc<SceneSource>>>,
    /// 値は別のシーンから置いたときにだけ起きる問題の、置いた側のファイル。
    problems: BTreeMap<Diagnostic, Option<String>>,
}

impl Loader {
    pub fn new(assets: &Assets, registry: Registry) -> Self {
        Self {
            assets: assets.clone(),
            registry,
            scenes: BTreeMap::new(),
            problems: BTreeMap::new(),
        }
    }

    /// 見つかった問題を取り出す。
    pub fn finish(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.problems)
            .into_iter()
            .map(|(mut problem, placed_by)| {
                if let Some(file) = placed_by {
                    problem.message += &format!("（`{file}` から置いたとき）");
                }
                problem
            })
            .collect()
    }

    /// 実行中に使うものも含め、すべてのシーンを読んでおく。途中でファイルが変わっても影響を受けない。
    pub fn read_all(&mut self) {
        let paths: Vec<String> = self.assets.scenes().map(Into::into).collect();
        for path in paths {
            self.source(&path);
        }
        self.problems.clear();
    }

    /// 引数をすべて既定値にして展開する。
    pub fn load(&mut self, path: &str, world: &mut World) {
        self.place(path, &Args::new(), None, None, Transform::IDENTITY, world);
    }

    /// 実行中に展開する。`name` がなければ、シーンに書かれた名前を使う。
    pub fn place(
        &mut self,
        path: &str,
        args: &Args,
        name: Option<&str>,
        parent: Option<Entity>,
        transform: Transform,
        world: &mut World,
    ) -> Option<Entity> {
        if !self.assets.contains(path) {
            let message = format!("`{path}` がありません");
            self.report(Diagnostic::new(path, "", "missing-asset", message), None);
            return None;
        }
        let scene = self.source(path)?;
        let mut expansion =
            Expansion { loader: self, world, stack: vec![path.to_owned()], count: 0 };
        let args = expansion.arguments(&scene, path, args, "", None);
        let name = name.unwrap_or(&scene.root.name);
        expansion.scene(&scene, args, name, parent, transform)
    }

    fn report(&mut self, problem: Diagnostic, placed_by: Option<&String>) {
        self.problems
            .entry(problem)
            .and_modify(|old| {
                if placed_by.is_none() {
                    *old = None;
                }
            })
            .or_insert_with(|| placed_by.cloned());
    }

    fn source(&mut self, path: &str) -> Option<Rc<SceneSource>> {
        if let Some(scene) = self.scenes.get(path) {
            return scene.clone();
        }
        let scene = match self.parse(path) {
            Ok(scene) => {
                self.check_source(path, &scene);
                Some(Rc::new(scene))
            }
            Err(problem) => {
                self.report(problem, None);
                None
            }
        };
        self.scenes.insert(path.to_owned(), scene.clone());
        scene
    }

    fn parse(&self, path: &str) -> Result<SceneSource, Diagnostic> {
        let text = self
            .assets
            .read(path)
            .and_then(|bytes| String::from_utf8(bytes).map_err(std::io::Error::other))
            .map_err(|error| Diagnostic::new(path, "", "unreadable", error.to_string()))?;
        let value = json::parse(&text)
            .map_err(|error| Diagnostic::new(path, "", "invalid-json", error.to_string()))?;
        json::read(&value).map_err(|ReadError { at, message }| {
            Diagnostic::new(path, at, "invalid-scene", message)
        })
    }

    /// 引数の値によらない検査。
    fn check_source(&mut self, path: &str, scene: &SceneSource) {
        for (name, param) in &scene.params {
            if !param.r#type.accepts(&param.default) {
                let message =
                    format!("既定値 {} は {:?} ではありません", param.default, param.r#type);
                let at = format!("params.{name}.default");
                self.report(Diagnostic::new(path, at, "param-type", message), None);
            }
        }
        if scene.root.transform.is_some() {
            let message = "シーンの一番上には transform を書けません。置く側で指定してください";
            let at = "root.transform";
            self.report(Diagnostic::new(path, at, "root-transform", message), None);
        }
        let mut used = BTreeSet::new();
        self.check_node(path, "root", &scene.root, &mut used);
        for name in scene.params.keys().filter(|name| !used.contains(*name)) {
            let message = format!("引数 `{name}` はどこでも使われていません");
            let at = format!("params.{name}");
            self.report(Diagnostic::new(path, at, "unused-param", message), None);
        }
    }

    fn check_node(&mut self, path: &str, at: &str, node: &NodeSource, used: &mut BTreeSet<String>) {
        if node.name.is_empty() || node.name.contains('/') {
            let message = format!("名前 `{}` は空か、`/` を含んでいます", node.name);
            self.report(Diagnostic::new(path, join(at, "name"), "invalid-name", message), None);
        }
        if node.scene.is_some() && !(node.components.is_empty() && node.children.is_empty()) {
            let message = "scene を書いたエンティティには components と children を書けません。\
                           変えたい値は置くシーンの引数にしてください";
            self.report(Diagnostic::new(path, at, "scene-override", message), None);
        }
        if node.scene.is_none() && !node.args.is_empty() {
            let message = "args は scene と一緒に書いてください";
            self.report(
                Diagnostic::new(path, join(at, "args"), "args-without-scene", message),
                None,
            );
        }
        let values =
            node.transform.iter().chain(node.components.values()).chain(node.args.values());
        values.for_each(|value| collect_references(value, used));

        let mut names = BTreeSet::new();
        for (index, child) in node.children.iter().enumerate() {
            let at = format!("{at}.children[{index}]");
            if !names.insert(&child.name) {
                let message = format!("同じ親の下に `{}` が 2 つあります", child.name);
                self.report(
                    Diagnostic::new(path, join(&at, "name"), "duplicate-name", message),
                    None,
                );
            }
            self.check_node(path, &at, child, used);
        }
    }
}

struct Expansion<'a> {
    loader: &'a mut Loader,
    world: &'a mut World,
    /// 展開中のシーン。最後が今のファイル。
    stack: Vec<String>,
    count: usize,
}

impl Expansion<'_> {
    fn report(&mut self, at: impl Into<String>, code: &'static str, message: impl Into<String>) {
        let (file, outer) = self.stack.split_last().expect("展開中のシーンがある");
        self.loader.report(Diagnostic::new(file, at, code, message), outer.last());
    }

    fn scene(
        &mut self,
        scene: &SceneSource,
        args: Args,
        name: &str,
        parent: Option<Entity>,
        transform: Transform,
    ) -> Option<Entity> {
        self.node(&scene.root, "root", &args, name, parent, transform)
    }

    fn node(
        &mut self,
        node: &NodeSource,
        at: &str,
        args: &Args,
        name: &str,
        parent: Option<Entity>,
        transform: Transform,
    ) -> Option<Entity> {
        if let Some(path) = &node.scene {
            return self.place(path, node, at, args, name, parent, transform);
        }
        self.count += 1;
        if self.count > MAX_ENTITIES {
            if self.count == MAX_ENTITIES + 1 {
                let message = format!("エンティティが {MAX_ENTITIES} 個を超えました");
                self.report(at, "too-many-entities", message);
            }
            return None;
        }
        let entity = self.world.spawn(name, parent, transform).expect("親は展開中に消えない");
        if let Some(file) = self.stack.last() {
            self.world.set_origin(entity, format!("{file}#{at}"));
        }
        for (component, value) in &node.components {
            self.component(entity, &format!("{at}.components.{component}"), component, value, args);
        }
        for (index, child) in node.children.iter().enumerate() {
            let at = format!("{at}.children[{index}]");
            let transform = self.transform(child, &at, args);
            self.node(child, &at, args, &child.name, Some(entity), transform);
        }
        Some(entity)
    }

    #[expect(clippy::too_many_arguments, reason = "node と同じ文脈をそのまま受け取る")]
    fn place(
        &mut self,
        path: &str,
        node: &NodeSource,
        at: &str,
        args: &Args,
        name: &str,
        parent: Option<Entity>,
        transform: Transform,
    ) -> Option<Entity> {
        if !self.loader.assets.contains(path) {
            self.report(join(at, "scene"), "missing-asset", format!("`{path}` がありません"));
            return None;
        }
        if self.stack.iter().any(|open| open == path) {
            let message = format!("シーンが循環しています: {} -> {path}", self.stack.join(" -> "));
            self.report(join(at, "scene"), "scene-cycle", message);
            return None;
        }
        let scene = self.loader.source(path)?;
        let inner = self.arguments(&scene, path, &node.args, at, Some(args));
        self.stack.push(path.to_owned());
        let entity = self.scene(&scene, inner, name, parent, transform);
        self.stack.pop();
        entity
    }

    /// 渡された引数を確かめ、足りないものは既定値で補う。`outer` は `$名前` で参照できる値。
    fn arguments(
        &mut self,
        scene: &SceneSource,
        path: &str,
        given: &Args,
        at: &str,
        outer: Option<&Args>,
    ) -> Args {
        let mut args: Args =
            scene.params.iter().map(|(k, param)| (k.clone(), param.default.clone())).collect();
        for (key, value) in given {
            let at = join(at, &format!("args.{key}"));
            let Some(param) = scene.params.get(key) else {
                self.report(at, "unknown-arg", format!("`{path}` に引数 `{key}` はありません"));
                continue;
            };
            let value = match outer {
                Some(outer) => self.substitute(value, &at, outer),
                None => Some(value.clone()),
            };
            let Some(value) = value else { continue };
            if param.r#type.accepts(&value) {
                args.insert(key.clone(), value);
            } else {
                self.report(
                    at,
                    "arg-type",
                    format!("{value} は {:?} ではありません", param.r#type),
                );
            }
        }
        args
    }

    fn transform(&mut self, node: &NodeSource, at: &str, args: &Args) -> Transform {
        let at = join(at, "transform");
        let Some(value) = &node.transform else { return Transform::IDENTITY };
        let Some(value) = self.substitute(value, &at, args) else { return Transform::IDENTITY };
        let result = json::read::<TransformSource>(&value).and_then(|source| {
            source
                .build()
                .map_err(|message| ReadError { at: String::new(), message: message.into() })
        });
        result.unwrap_or_else(|error| {
            self.report(join(&at, &error.at), "invalid-transform", error.message);
            Transform::IDENTITY
        })
    }

    fn component(&mut self, entity: Entity, at: &str, name: &str, value: &Value, args: &Args) {
        let Some(value) = self.substitute(value, at, args) else { return };
        match self.loader.registry.read(name, &value) {
            None => {
                let known = self.loader.registry.names().join(", ");
                let message = format!("コンポーネント `{name}` はありません。使えるもの: {known}");
                self.report(at, "unknown-component", message);
            }
            Some(Err(error)) => {
                self.report(join(at, &error.at), "invalid-component", error.message);
            }
            Some(Ok(read)) => {
                for asset in read.assets {
                    if !self.loader.assets.contains(&asset) {
                        self.report(at, "missing-asset", format!("`{asset}` がありません"));
                    }
                }
                read.component.insert(self.world, entity);
            }
        }
    }

    /// `"$名前"` を引数の値に置き換える。ない引数があれば報告して `None` を返す。
    fn substitute(&mut self, value: &Value, at: &str, args: &Args) -> Option<Value> {
        match value {
            Value::String(text) => match reference(text) {
                Text::Plain(text) => Some(text.into()),
                Text::Param(name) => {
                    let found = args.get(name).cloned();
                    if found.is_none() {
                        let message = format!("引数 `{name}` は params にありません");
                        self.report(at, "unknown-param", message);
                    }
                    found
                }
            },
            Value::Array(values) => {
                // 途中で止めず、残りの問題もまとめて報告する。
                let values: Vec<_> = values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| self.substitute(value, &format!("{at}[{index}]"), args))
                    .collect();
                values.into_iter().collect::<Option<Vec<_>>>().map(Value::Array)
            }
            Value::Object(map) => {
                let entries: Vec<_> = map
                    .iter()
                    .map(|(key, value)| {
                        let value = self.substitute(value, &format!("{at}.{key}"), args)?;
                        Some((key.clone(), value))
                    })
                    .collect();
                entries.into_iter().collect::<Option<_>>().map(Value::Object)
            }
            other => Some(other.clone()),
        }
    }
}

enum Text<'a> {
    Plain(&'a str),
    Param(&'a str),
}

fn reference(text: &str) -> Text<'_> {
    match text.strip_prefix('$') {
        Some(rest) if rest.starts_with('$') => Text::Plain(rest),
        Some(name) => Text::Param(name),
        None => Text::Plain(text),
    }
}

fn collect_references(value: &Value, used: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            if let Text::Param(name) = reference(text) {
                used.insert(name.to_owned());
            }
        }
        Value::Array(values) => values.iter().for_each(|value| collect_references(value, used)),
        Value::Object(map) => map.values().for_each(|value| collect_references(value, used)),
        _ => {}
    }
}
