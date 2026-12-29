use std::fs;

use engine::glam::Vec3;
use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::serde_json::json;
use engine::{
    AssetPath, Assets, Component, Diagnostic, Game, Registry, Replay, ReplayError, Simulation,
    System, World, check,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
struct Health {
    max: u32,
}
impl Component for Health {
    const NAME: &'static str = "Health";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
struct Label {
    text: String,
    icon: Option<AssetPath>,
}
impl Component for Label {
    const NAME: &'static str = "Label";
}

struct Spin;
impl Game for Spin {
    const NAME: &'static str = "spin";
    const START_SCENE: &'static str = "main.scene.json";
    type Input = f32;

    fn register(registry: &mut Registry) {
        registry.component::<Health>().component::<Label>();
    }

    /// Exercises floating-point math, trigonometric functions, random numbers, spawning and
    /// despawning.
    fn systems() -> Vec<System<f32>> {
        fn spin(world: &mut World, input: &f32) {
            let random = (world.random_u64() % 1000) as f32 / 1000.0;
            let entities: Vec<_> = world.entities().collect();
            for entity in entities {
                let transform = world.transform_mut(entity).unwrap();
                transform.rotation *= engine::glam::Quat::from_rotation_y(input + random);
                transform.position += transform.rotation * Vec3::new(0.1, 0.2, 0.3);
                transform.scale *= 1.0 + engine::libm::sinf(random) * 0.01;
            }
            let root = world.entities().next().unwrap();
            let position = world.world_matrix(root).unwrap().transform_point3(Vec3::ONE);
            let spark = engine::Transform { position, ..Default::default() };
            let spark = world.spawn("Spark", Some(root), spark).unwrap();
            if world.tick().is_multiple_of(3) {
                world.despawn(spark);
            }
        }
        vec![System { name: "spin", run: spin }]
    }
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, Assets) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let assets = Assets::open(dir.path()).unwrap();
    (dir, assets)
}

fn problems(files: &[(&str, &str)]) -> Vec<Diagnostic> {
    let (_dir, assets) = project(files);
    check(&assets, &Spin::registry(), Spin::START_SCENE)
}

/// Returns the location and kind of the problems in `main.scene.json` alone.
fn found(main: &str) -> Vec<(String, &'static str)> {
    problems(&[("main.scene.json", main), ("enemy.scene.json", ENEMY)])
        .into_iter()
        .map(|problem| {
            assert_eq!(problem.file, "main.scene.json", "{problem:?}");
            (problem.at, problem.code)
        })
        .collect()
}

const ENEMY: &str = r#"{
  "params": { "hp": { "type": "u32", "default": 3 }, "side": { "type": "f32", "default": 1 } },
  "root": {
    "name": "Enemy",
    "components": { "Health": { "max": "$hp" } },
    "children": [{ "name": "Shield", "transform": { "position": ["$side", 0, 0] } }]
  }
}"#;

const MAIN: &str = r#"{
  "root": {
    "name": "Main",
    "components": { "Label": { "text": "$$5" } },
    "children": [
      { "name": "Weak", "scene": "enemy.scene.json" },
      {
        "name": "Boss",
        "scene": "enemy.scene.json",
        "args": { "hp": 99, "side": -2.5 },
        "transform": { "position": [1, 2, 3], "rotation": [10, 20, 30] }
      }
    ]
  }
}"#;

#[test]
fn 引数と置いた位置が反映される() {
    let (_dir, assets) = project(&[("main.scene.json", MAIN), ("enemy.scene.json", ENEMY)]);
    let simulation = Simulation::<Spin>::start(&assets, "main.scene.json", 0).unwrap();
    let world = simulation.world();
    let healths: Vec<_> = world
        .query::<Health>()
        .map(|(entity, health)| (world.path(entity).unwrap(), health.max))
        .collect();
    assert_eq!(healths, [("Main/Weak".into(), 3), ("Main/Boss".into(), 99)]);

    let (boss, _) = world.query::<Health>().nth(1).unwrap();
    assert_eq!(world.transform(boss).unwrap().position, Vec3::new(1.0, 2.0, 3.0));
    let shield = world.children(boss)[0];
    assert_eq!(world.transform(shield).unwrap().position.x, -2.5);
    assert_eq!(world.query::<Label>().next().unwrap().1.text, "$5");
}

#[test]
fn 誤りの場所と種類を報告する() {
    let root = |body: &str| found(&format!(r#"{{ "root": {{ "name": "Main", {body} }} }}"#));
    let one = |at: &str, code| vec![(at.to_owned(), code)];

    assert_eq!(root(r#""childs": []"#), one("root.childs", "invalid-scene"));
    assert_eq!(
        root(r#""components": { "Helth": {} }"#),
        one("root.components.Helth", "unknown-component")
    );
    assert_eq!(
        root(r#""components": { "Health": { "max": -1 } }"#),
        one("root.components.Health.max", "invalid-component")
    );
    assert_eq!(
        root(r#""components": { "Health": { "max": 1, "min": 0 } }"#),
        one("root.components.Health.min", "invalid-component")
    );
    assert_eq!(
        root(r#""components": { "Health": { "max": "$hp" } }"#),
        one("root.components.Health.max", "unknown-param")
    );
    assert_eq!(root(r#""transform": {}"#), one("root.transform", "root-transform"));
    assert_eq!(
        root(r#""children": [{ "name": "A", "transform": { "scale": [1e99, 1, 1] } }]"#),
        one("root.children[0].transform", "invalid-transform")
    );
    assert_eq!(
        root(r#""children": [{ "name": "A" }, { "name": "A" }]"#),
        one("root.children[1].name", "duplicate-name")
    );
    assert_eq!(
        root(r#""children": [{ "name": "A", "scene": "Enemy.scene.json" }]"#),
        one("root.children[0].scene", "missing-asset"),
        "大文字と小文字の違いも、ない参照として扱う"
    );
    assert_eq!(
        root(
            r#""children": [{ "name": "A", "scene": "enemy.scene.json", "args": { "hp": "x", "mp": 1 } }]"#
        ),
        [
            ("root.children[0].args.hp".into(), "arg-type"),
            ("root.children[0].args.mp".into(), "unknown-arg"),
        ]
    );
    assert_eq!(
        root(
            r#""children": [{ "name": "A", "scene": "enemy.scene.json", "components": { "Health": { "max": 1 } } }]"#
        ),
        one("root.children[0]", "scene-override")
    );
    assert_eq!(
        root(r#""components": { "Label": { "text": "", "icon": "art/none.png" } }"#),
        one("root.components.Label", "missing-asset")
    );
    assert_eq!(root(r#""name": "Again""#), one("", "invalid-json"));
    assert_eq!(
        found(
            r#"{ "params": { "a": { "type": "i32", "default": 0 } }, "root": { "name": "Main" } }"#
        ),
        one("params.a", "unused-param")
    );
}

#[test]
fn シーンの循環を止める() {
    let a =
        r#"{ "root": { "name": "A", "children": [{ "name": "B", "scene": "b.scene.json" }] } }"#;
    let b =
        r#"{ "root": { "name": "B", "children": [{ "name": "A", "scene": "main.scene.json" }] } }"#;
    let problems = problems(&[("main.scene.json", a), ("b.scene.json", b)]);
    assert!(!problems.is_empty());
    assert!(problems.iter().all(|problem| problem.code == "scene-cycle"), "{problems:?}");
}

#[test]
fn 倍々に増える置き方を止める() {
    let mut files = vec![
        ("main.scene.json".to_owned(), level(1)),
        ("s20.scene.json".into(), r#"{ "root": { "name": "S" } }"#.into()),
    ];
    files.extend((1..20).map(|i| (format!("s{i}.scene.json"), level(i + 1))));
    fn level(next: u32) -> String {
        format!(
            r#"{{ "root": {{ "name": "S", "children": [
                {{ "name": "A", "scene": "s{next}.scene.json" }},
                {{ "name": "B", "scene": "s{next}.scene.json" }}
            ] }} }}"#
        )
    }
    let files: Vec<_> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let (_dir, assets) = project(&files);
    let problems = Simulation::<Spin>::start(&assets, "main.scene.json", 0).err().unwrap();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, "too-many-entities");
}

#[test]
fn 最初のシーンがなければ報告する() {
    assert_eq!(problems(&[("enemy.scene.json", ENEMY)])[0].code, "missing-start-scene");
}

fn recorded(seed: u64) -> (tempfile::TempDir, Assets, Replay<f32>) {
    let (dir, assets) = project(&[("main.scene.json", MAIN), ("enemy.scene.json", ENEMY)]);
    let inputs = (0..300).map(|i| i as f32 * 0.37).collect();
    let replay = Replay::record::<Spin>(&assets, "main.scene.json", seed, inputs).unwrap();
    (dir, assets, replay)
}

/// The values were generated on macOS (arm64). If this passes on another OS or CPU, even the
/// floating-point math matches.
#[test]
fn どの環境でも同じ状態になる() {
    let (_dir, assets, replay) = recorded(42);
    assert!(replay.verify::<Spin>(&assets).is_ok());
    assert_eq!(replay.hashes[300].to_string(), "ad53d621b28fc1246e2b36da19313688");
    assert_ne!(replay.hashes[300], recorded(43).2.hashes[300]);
}

#[test]
fn 記録と違う入力になった時点を報告する() {
    let (_dir, assets, mut replay) = recorded(1);
    replay.inputs[9] += 0.001;
    let error = replay.verify::<Spin>(&assets).err().unwrap();
    assert!(matches!(error, ReplayError::Diverged { tick: 10, .. }), "{error:?}");
}

/// Breaks a valid scene little by little and confirms that the check finishes without panicking
/// however it is broken.
#[test]
fn 壊れたシーンを読んでも_panic_しない() {
    let mut random = World::new(0);
    let pieces = [
        "\"",
        "{",
        "}",
        "[",
        "]",
        ",",
        "$",
        "null",
        "-1",
        "1e999",
        "\"scene\"",
        "\"$hp\"",
        "/",
        "あ",
    ];
    let (dir, _) = project(&[("main.scene.json", MAIN), ("enemy.scene.json", ENEMY)]);
    let mut broken = 0;
    for round in 0..1500 {
        let (name, source) =
            if round % 2 == 0 { ("main.scene.json", MAIN) } else { ("enemy.scene.json", ENEMY) };
        let mut text: Vec<char> = source.chars().collect();
        for _ in 0..=random.random_u64() % 2 {
            let at = random.random_u64() as usize % text.len();
            let length = (random.random_u64() % 12) as usize;
            let piece = pieces[random.random_u64() as usize % pieces.len()];
            text.splice(at..(at + length).min(text.len()), piece.chars());
        }
        fs::write(dir.path().join(name), text.iter().collect::<String>()).unwrap();
        let assets = Assets::open(dir.path()).unwrap();
        broken += usize::from(!check(&assets, &Spin::registry(), Spin::START_SCENE).is_empty());
        fs::write(dir.path().join(name), source).unwrap();
    }
    assert!(broken > 1000, "{broken}");
}

const BULLET: (&str, &str) = (
    "bullet.scene.json",
    r#"{ "params": { "hp": { "type": "u32", "default": 1 } },
         "root": { "name": "Bullet", "components": { "Health": { "max": "$hp" } },
                   "children": [ { "name": "Tail" } ] } }"#,
);

struct Restarting;
impl Game for Restarting {
    const NAME: &'static str = "restarting";
    const START_SCENE: &'static str = "main.scene.json";
    type Input = Option<u32>;

    fn register(registry: &mut Registry) {
        registry.component::<Health>().component::<Label>();
    }

    /// Keeps adding bullets and, when there is input, switches to a scene with only a bullet of
    /// that health.
    fn systems() -> Vec<System<Self::Input>> {
        fn step(world: &mut World, input: &Option<u32>) {
            let at = Default::default();
            world.spawn_scene("bullet.scene.json", "Shot", json!({ "hp": 5 }), None, at).unwrap();
            if let Some(hp) = input {
                world.change_scene("bullet.scene.json", json!({ "hp": hp }));
            }
        }
        vec![System { name: "step", run: step }]
    }
}

#[test]
fn 実行中にシーンを置いて切り替えられる() {
    let main = r#"{ "root": { "name": "Main" } }"#;
    let (dir, assets) = project(&[("main.scene.json", main), BULLET]);
    let mut game = Simulation::<Restarting>::start(&assets, Restarting::START_SCENE, 0).unwrap();
    // Even if a file changes after the start, the result does not.
    fs::remove_file(dir.path().join("bullet.scene.json")).unwrap();
    game.step(&None);
    game.step(&None);
    let shots: Vec<_> = game.world().query::<Health>().map(|(_, health)| health.max).collect();
    assert_eq!(shots, [5, 5]);
    let shot = game.world().query::<Health>().next().unwrap().0;
    assert_eq!(game.world().origin(shot), Some("bullet.scene.json#root"));

    game.step(&Some(9));
    let after = game.world();
    let paths: Vec<_> = after.entities().map(|entity| after.path(entity).unwrap()).collect();
    assert_eq!(paths, ["Bullet", "Bullet/Tail"]);
    assert_eq!(after.query::<Health>().next().unwrap().1.max, 9);
}

#[test]
fn 実行中に置けないシーンは_何も残さず理由を返す() {
    let (_dir, assets) =
        project(&[("main.scene.json", r#"{ "root": { "name": "Main" } }"#), BULLET]);
    let start = Simulation::<Restarting>::start(&assets, Restarting::START_SCENE, 0).unwrap();
    let mut world = start.world().clone();
    let mut place = |path: &str, args| {
        let result = world.spawn_scene(path, "X", args, None, Default::default());
        let codes: Vec<_> = result.unwrap_err().into_iter().map(|problem| problem.code).collect();
        assert_eq!(world.entities().count(), 1);
        codes
    };
    assert_eq!(place("none.scene.json", json!({})), ["missing-asset"]);
    assert_eq!(place("bullet.scene.json", json!({ "hp": "x" })), ["arg-type"]);
    assert_eq!(place("bullet.scene.json", json!({ "speed": 1 })), ["unknown-arg"]);
    assert_eq!(place("bullet.scene.json", json!(1)), ["invalid-args"]);
}
