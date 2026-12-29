use std::fs;

use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::{
    Assets, Component, Exploration, FindingKind, Game, Invariant, Registry, Rules, System, World,
    explore,
};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
struct Counter {
    value: u32,
}
impl Component for Counter {
    const NAME: &'static str = "Counter";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
struct Presses {
    count: u32,
}
impl Component for Presses {
    const NAME: &'static str = "Presses";
    const RECORD_ONLY: bool = true;
}

/// Chooses between adding and just waiting. With `CHEAT`, `Presses`, which should only be a record,
/// affects the rules.
struct Count<const CHEAT: bool>;

impl<const CHEAT: bool> Game for Count<CHEAT> {
    const NAME: &'static str = "count";
    const START_SCENE: &'static str = "main.scene.json";
    type Input = u32;

    fn register(registry: &mut Registry) {
        registry.component::<Counter>().component::<Presses>();
    }

    fn systems() -> Vec<System<u32>> {
        fn step<const CHEAT: bool>(world: &mut World, input: &u32) {
            let entity = world.entities().next().unwrap();
            let presses = world.get_mut::<Presses>(entity).unwrap();
            presses.count += 1;
            let extra = u32::from(CHEAT && presses.count > 3);
            let counter = world.get_mut::<Counter>(entity).unwrap();
            counter.value = (counter.value + input + extra).min(10);
        }
        vec![System { name: "step", run: step::<CHEAT> }]
    }

    fn rules() -> Option<Rules<u32>> {
        fn value(world: &World) -> u32 {
            world.query::<Counter>().next().unwrap().1.value
        }
        Some(Rules {
            inputs: vec![0, 1, 3],
            invariants: vec![Invariant { name: "not_seven", holds: |world| value(world) != 7 }],
            cleared: Some(|world| value(world) == 5),
        })
    }
}

fn run<const CHEAT: bool>(limit: usize) -> Exploration<u32> {
    let dir = tempfile::tempdir().unwrap();
    let scene = r#"{ "root": { "name": "Main", "components": {
        "Counter": { "value": 0 }, "Presses": { "count": 0 } } } }"#;
    fs::write(dir.path().join("main.scene.json"), scene).unwrap();
    explore::<Count<CHEAT>>(&Assets::open(dir.path()).unwrap(), "main.scene.json", 0, limit)
        .unwrap()
}

#[test]
fn 最短の反例を種類ごとに返す() {
    let result = run::<false>(1000);
    assert!(result.complete);
    assert_eq!(result.states, 11, "記録だけが違う状態は同じとみなす");
    let findings: Vec<_> = result
        .findings
        .iter()
        .map(|f| (f.kind.clone(), f.inputs.iter().sum(), f.inputs.len()))
        .collect();
    assert_eq!(
        findings,
        [(FindingKind::Invariant { name: "not_seven" }, 7u32, 3), (FindingKind::Stuck, 6, 2),]
    );
}

#[test]
fn 調べきれなければ完了とせず_詰みとも言わない() {
    let result = run::<false>(4);
    assert!(!result.complete);
    assert!(result.findings.is_empty(), "{:?}", result.findings);
}

#[test]
fn 記録がルールに影響していれば報告する() {
    let result = run::<true>(1000);
    assert!(result.findings.iter().any(|f| f.kind == FindingKind::RecordAffectsRules));
}
