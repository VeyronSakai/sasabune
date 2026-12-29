use engine::{Assets, FindingKind, Game, Replay, Simulation, check, explore};
use sokoban::{ASSETS, Crate, Grid, Input, Moves, Player, Progress, Sokoban};

fn play(inputs: &[Input]) -> Simulation<Sokoban> {
    let mut simulation =
        Simulation::start(&Assets::open(ASSETS).unwrap(), Sokoban::START_SCENE, 0).unwrap();
    inputs.iter().for_each(|input| simulation.step(input));
    simulation
}

fn solved(simulation: &Simulation<Sokoban>) -> bool {
    simulation.world().query::<Progress>().next().unwrap().1.solved
}

fn moves(simulation: &Simulation<Sokoban>) -> u32 {
    simulation.world().query::<Moves>().next().unwrap().1.count
}

fn player(simulation: &Simulation<Sokoban>) -> Grid {
    let (entity, _) = simulation.world().query::<Player>().next().unwrap();
    *simulation.world().get::<Grid>(entity).unwrap()
}

#[test]
fn すべてのシーンに問題がない() {
    let problems =
        check(&Assets::open(ASSETS).unwrap(), &Sokoban::registry(), Sokoban::START_SCENE);
    assert_eq!(problems, []);
}

/// The recording was made on macOS (arm64). If this passes on another OS, the state hashes match.
#[test]
fn 記録した解き方で最後まで解ける() {
    let replay: Replay<Input> = serde_json::from_str(include_str!("solution.replay.json")).unwrap();
    let simulation = replay.verify::<Sokoban>(&Assets::open(ASSETS).unwrap()).unwrap();
    assert!(solved(&simulation));
    assert_eq!(moves(&simulation), 13);
}

#[test]
fn 壁には進めず_手数も増えない() {
    let simulation = play(&[Input::Left]);
    assert_eq!(player(&simulation), Grid { x: 1, y: 2 });
    assert_eq!(moves(&simulation), 0);
}

#[test]
fn 並んだ木箱は押せない() {
    // The first push puts the crates side by side, and the second does not move them.
    let simulation = play(&[Input::Right, Input::Right]);
    assert_eq!(player(&simulation), Grid { x: 2, y: 2 });
    let world = simulation.world();
    let crates: Vec<Grid> =
        world.query::<Crate>().map(|(e, _)| *world.get::<Grid>(e).unwrap()).collect();
    assert_eq!(crates, [Grid { x: 3, y: 2 }, Grid { x: 4, y: 2 }]);
}

/// Sokoban inherently has dead ends, such as pushing a crate into a corner.
#[test]
fn 詰みを見つけ_木箱は重ならない() {
    let assets = Assets::open(ASSETS).unwrap();
    let result = explore::<Sokoban>(&assets, Sokoban::START_SCENE, 0, 100_000).unwrap();
    assert!(result.complete);
    let kinds: Vec<_> = result.findings.iter().map(|finding| finding.kind.clone()).collect();
    assert_eq!(kinds, [FindingKind::Stuck]);
}
