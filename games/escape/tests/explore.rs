use engine::{Assets, FindingKind, Game, Replay, check, explore};
use escape::{ASSETS, Escape, Input};

fn assets() -> Assets {
    Assets::open(ASSETS).unwrap()
}

#[test]
fn すべてのシーンに問題がない() {
    assert_eq!(check(&assets(), &Escape::registry(), Escape::START_SCENE), []);
}

#[test]
fn 本番の家は_どの順に開けても詰まない() {
    let result = explore::<Escape>(&assets(), Escape::START_SCENE, 0, 10_000).unwrap();
    assert!(result.complete);
    assert!(result.findings.is_empty(), "{:?}", result.findings);
}

/// `trap.scene.json` contains a deliberate dead end. The storeroom has no key, so opening it first
/// leaves the front door locked.
#[test]
fn わざと入れた詰みを見つけ_再生できる記録にする() {
    let scene = "levels/trap.scene.json";
    let result = explore::<Escape>(&assets(), scene, 0, 10_000).unwrap();
    assert!(result.complete);
    let [stuck] = result.findings.as_slice() else { panic!("{:?}", result.findings) };
    assert_eq!(stuck.kind, FindingKind::Stuck);
    assert_eq!(stuck.inputs, [Input::Open(1)]);

    let replay = Replay::record::<Escape>(&assets(), scene, 0, stuck.inputs.clone()).unwrap();
    let simulation = replay.verify::<Escape>(&assets()).unwrap();
    let cleared = Escape::rules().unwrap().cleared.unwrap();
    assert!(!cleared(simulation.world()));
}
