use std::any::Any;
use std::collections::BTreeMap;

use schemars::{JsonSchema, SchemaGenerator};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::assets::AssetPath;
use crate::entity::Entity;
use crate::json::{self, ReadError};
use crate::scene::SceneSource;
use crate::world::World;

/// エンティティに付けるデータ。`NAME` はシーンのファイルに書く名前になる。
///
/// 中身はすべて直列化されて状態のハッシュに入る。`#[serde(skip)]` を付けた項目は
/// 再現性の検査から漏れるので使わない。
pub trait Component: Any + Clone + Serialize + DeserializeOwned + JsonSchema {
    const NAME: &'static str;
    /// 手数や経過時間のように、ルールに影響しない記録なら `true` にする。
    /// `explore` は、この値だけが違う状態を同じものとして扱う。
    const RECORD_ONLY: bool = false;
}

/// ゲーム全体で 1 つだけ持つデータ。物理エンジンの内部の状態などに使う。シーンには書けない。
pub trait Resource: Any + Clone + Serialize {
    const NAME: &'static str;
}

pub(crate) trait AnyComponent {
    fn insert(self: Box<Self>, world: &mut World, entity: Entity);
}

impl<T: Component> AnyComponent for T {
    fn insert(self: Box<Self>, world: &mut World, entity: Entity) {
        world.insert(entity, *self);
    }
}

pub(crate) struct ReadComponent {
    pub component: Box<dyn AnyComponent>,
    pub assets: Vec<String>,
}

#[derive(Clone)]
struct Entry {
    read: fn(&Value) -> Result<ReadComponent, ReadError>,
    schema: fn(&mut SchemaGenerator) -> Value,
}

/// シーンのファイルに書けるコンポーネントの一覧。
#[derive(Clone)]
pub struct Registry {
    entries: BTreeMap<&'static str, Entry>,
}

impl Default for Registry {
    fn default() -> Self {
        let mut registry = Self { entries: BTreeMap::new() };
        crate::view::register(&mut registry);
        registry
    }
}

impl Registry {
    pub fn component<T: Component>(&mut self) -> &mut Self {
        let entry = Entry {
            read: |value| {
                let (component, assets) = AssetPath::collect(|| json::read::<T>(value));
                Ok(ReadComponent { component: Box::new(component?), assets })
            },
            schema: |generator| generator.subschema_for::<T>().into(),
        };
        let old = self.entries.insert(T::NAME, entry);
        assert!(old.is_none(), "コンポーネント `{}` が 2 回登録されています", T::NAME);
        self
    }

    pub(crate) fn read(
        &self,
        name: &str,
        value: &Value,
    ) -> Option<Result<ReadComponent, ReadError>> {
        self.entries.get(name).map(|entry| (entry.read)(value))
    }

    pub(crate) fn names(&self) -> Vec<&'static str> {
        self.entries.keys().copied().collect()
    }

    /// シーンのファイルとコンポーネントの JSON Schema。値の代わりに書ける `$引数名` は表していない。
    pub fn schema(&self) -> Value {
        let mut generator = SchemaGenerator::default();
        let scene: Value = generator.subschema_for::<SceneSource>().into();
        let components: serde_json::Map<String, Value> = self
            .entries
            .iter()
            .map(|(name, entry)| (name.to_string(), (entry.schema)(&mut generator)))
            .collect();
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "scene": scene,
            "components": components,
            "$defs": generator.take_definitions(true),
        })
    }
}
