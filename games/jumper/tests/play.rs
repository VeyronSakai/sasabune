use engine::glam::Vec2;
use engine::serde_json::json;
use engine::{
    Assets, Component, Devices, Entity, Frame, Game, Key, NativeMessage, Phase, Pointer,
    Simulation, check,
};
use jumper::{ASSETS, Coin, Goal, Input, Main, Outcome, Player, Stage, fake_ads};

/// The actions from start to clear. Each lists the horizontal direction, jump, and the number of
/// ticks to hold.
const CLEAR: &[(i8, bool, u32)] = &[
    (0, false, 20),
    // The coin on the ground to the right.
    (1, false, 37),
    (1, true, 2),
    (1, false, 62),
    // The coin on the left platform.
    (-1, false, 31),
    (-1, true, 2),
    (-1, false, 40),
    (0, false, 1),
    (1, false, 8),
    (-1, true, 2),
    (-1, false, 32),
    // Jump over the enemy to the coin at the right end of the bridge.
    (1, false, 11),
    (1, true, 2),
    (1, false, 30),
    (0, false, 20),
    (1, true, 2),
    (1, false, 46),
    // Jump back over the enemy to the middle coin.
    (-1, true, 2),
    (-1, false, 46),
    (-1, true, 2),
    (-1, false, 38),
    // Take the upper coin and head for the goal.
    (0, false, 1),
    (1, false, 17),
    (1, true, 2),
    (1, false, 49),
    (1, true, 2),
    (1, false, 60),
];

/// Keeps walking right and falls into the gap in the ground.
const FALL: &[(i8, bool, u32)] = &[(1, false, 50), (0, false, 60)];

fn start() -> Simulation<Main> {
    Simulation::start(&Assets::open(ASSETS).unwrap(), Main::START_SCENE, 0).unwrap()
}

fn play(simulation: &mut Simulation<Main>, steps: &[(i8, bool, u32)]) {
    for &(x, jump, ticks) in steps {
        for _ in 0..ticks {
            simulation.step(&Input { x, jump, ..Input::default() });
        }
    }
}

fn first<T: Component>(simulation: &Simulation<Main>) -> (Entity, &T) {
    simulation.world().query::<T>().next().unwrap()
}

fn position<T: Component>(simulation: &Simulation<Main>) -> [f32; 3] {
    let (entity, _) = first::<T>(simulation);
    simulation.world().transform(entity).unwrap().position.to_array()
}

fn step_devices(simulation: &mut Simulation<Main>, devices: &Devices) {
    let input = Main::input(&Frame { world: simulation.world(), devices });
    simulation.step(&input);
}

/// The state in which each of these buttons is held down by a different finger.
fn hold(simulation: &Simulation<Main>, paths: &[&str]) -> Devices {
    let mut devices = Devices::idle(Vec2::new(9.0, 16.0));
    for path in paths {
        let click = Devices::click(simulation.world(), path).unwrap();
        devices.pointers.push(Pointer { phase: Phase::Held, ..click.pointers[0] });
    }
    devices
}

#[test]
fn すべてのシーンに問題がない() {
    assert_eq!(check(&Assets::open(ASSETS).unwrap(), &Main::registry(), Main::START_SCENE), []);
}

#[test]
fn 開始からクリアまでの入力の列でクリアできる() {
    let mut simulation = start();
    play(&mut simulation, &CLEAR[..CLEAR.len() - 6]);
    assert_eq!(first::<Stage>(&simulation).1.score, 400);
    assert!(!first::<Goal>(&simulation).1.open);

    play(&mut simulation, &CLEAR[CLEAR.len() - 6..]);
    let (_, stage) = first::<Stage>(&simulation);
    assert_eq!((stage.outcome, stage.score), (Outcome::Cleared, 600));
    assert!(first::<Goal>(&simulation).1.open);
}

#[test]
fn 落ちると失敗する() {
    let mut simulation = start();
    play(&mut simulation, FALL);
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Failed);
    assert!(position::<Player>(&simulation)[1] < -9.0);
}

#[test]
fn 敵に触れると失敗する() {
    let mut simulation = start();
    // After jumping onto the bridge, walk towards the enemy.
    play(&mut simulation, &CLEAR[..15]);
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Playing);
    play(&mut simulation, &[(1, false, 60)]);
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Failed);
    assert!(position::<Player>(&simulation)[1] > -1.0);
}

#[test]
fn もう一度を押すと最初に戻る() {
    let mut simulation = start();
    play(&mut simulation, CLEAR);
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Cleared);
    let devices = Devices::click(simulation.world(), "Main/Result/Restart").unwrap();
    step_devices(&mut simulation, &devices);

    let (_, stage) = first::<Stage>(&simulation);
    assert_eq!((stage.outcome, stage.score), (Outcome::Playing, 0));
    assert!(simulation.world().query::<Coin>().all(|(_, coin)| !coin.taken));
    assert_eq!(position::<Player>(&simulation), position::<Player>(&start()));

    // The same actions clear the game again.
    play(&mut simulation, CLEAR);
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Cleared);
}

#[test]
fn 広告を見終えると_コインを残したまま続けられる() {
    let mut simulation = start();
    play(&mut simulation, &CLEAR[..4]);
    play(&mut simulation, &[(-1, false, 120)]);
    let (_, stage) = first::<Stage>(&simulation);
    assert_eq!((stage.outcome, stage.score), (Outcome::Failed, 100));

    let click = Devices::click(simulation.world(), "Main/Result/WatchAd").unwrap();
    step_devices(&mut simulation, &click);
    let (_, requests) = simulation.world().requests();
    assert_eq!((requests.len(), requests[0].plugin.as_str()), (1, "ads"));
    let answer = fake_ads(&requests[0]).unwrap();

    let mut reply = Devices::idle(Vec2::new(9.0, 16.0));
    reply.native =
        vec![NativeMessage { plugin: "ads".into(), payload: json!({ "rewarded": false }) }];
    step_devices(&mut simulation, &reply);
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Failed);
    reply.native = vec![NativeMessage { plugin: "ads".into(), payload: answer }];
    step_devices(&mut simulation, &reply);
    play(&mut simulation, &[(0, false, 30)]);
    let (_, stage) = first::<Stage>(&simulation);
    assert_eq!((stage.outcome, stage.score), (Outcome::Playing, 100));
    assert!(position::<Player>(&simulation)[1] > -4.5);
}

#[test]
fn 遊んでいる間は_もう一度のボタンを押せない() {
    let simulation = start();
    assert!(Devices::click(simulation.world(), "Main/Result/Restart").is_none());
}

#[test]
fn 画面のボタンだけで_切れ目を跳び越えられる() {
    let mut simulation = start();
    for tick in 0..100 {
        let paths: &[&str] = if tick < 37 { &["Main/Right"] } else { &["Main/Right", "Main/Jump"] };
        let devices = hold(&simulation, paths);
        step_devices(&mut simulation, &devices);
    }
    assert_eq!(first::<Stage>(&simulation).1.outcome, Outcome::Playing);
    let [x, y, _] = position::<Player>(&simulation);
    assert!(x > 1.0 && y > -4.0, "{x} {y}");
}

#[test]
fn キーボードでも操作できる() {
    let simulation = start();
    let mut devices = Devices::idle(Vec2::new(9.0, 16.0));
    devices.held.extend([Key::Left, Key::Space]);
    let input = Main::input(&Frame { world: simulation.world(), devices: &devices });
    assert_eq!(input, Input { x: -1, jump: true, ..Input::default() });
}
