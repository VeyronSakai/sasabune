use engine::glam::{Vec2, Vec3};
use engine::{Assets, Devices, Frame, Game, Key, Phase, Pointer, Simulation, check};
use marble::{ASSETS, Ball, Input, Main, State, gems_left, state};

const RESTART: &str = "Main/Panel/Restart";

/// The actions from start to clear: `x`, `y` and the number of ticks to hold.
const CLEAR: &[(i8, i8, usize)] = &[
    // The 2 gems on the first floor
    (-37, 46, 55),
    (0, 0, 58),
    (7, 59, 29),
    (0, 0, 59),
    (59, -5, 66),
    (0, 0, 59),
    // Down the step to the 2 gems on the lower floor
    (0, 59, 76),
    (0, 0, 58),
    (-9, 59, 37),
    (0, 0, 59),
    (-59, -6, 67),
    (0, 0, 59),
    (26, -53, 15),
    (0, 0, 41),
    (2, 59, 16),
    (0, 0, 43),
    // Up the slope
    (59, -3, 63),
    (0, 0, 58),
    (-3, 59, 117),
    (0, 0, 58),
    // Take the last gem and get onto the disc
    (-59, -7, 57),
    (0, 0, 59),
    (6, 59, 57),
    (0, 0, 59),
    (59, -3, 66),
    (0, 0, 58),
    (-58, 12, 69),
    (0, 0, 59),
];

fn start() -> Simulation<Main> {
    Simulation::start(&Assets::open(ASSETS).unwrap(), Main::START_SCENE, 0).unwrap()
}

fn play(simulation: &mut Simulation<Main>, moves: &[(i8, i8, usize)]) {
    for &(x, y, ticks) in moves {
        for _ in 0..ticks {
            simulation.step(&Input { x, y, restart: false });
        }
    }
}

/// Takes the first gem, then falls off where there is no wall on the right.
fn fall(simulation: &mut Simulation<Main>) {
    play(simulation, &CLEAR[..4]);
    play(simulation, &[(100, 0, 240)]);
}

fn ball(simulation: &Simulation<Main>) -> Vec3 {
    let world = simulation.world();
    let (ball, _) = world.query::<Ball>().next().unwrap();
    world.transform(ball).unwrap().position
}

fn input(simulation: &Simulation<Main>, devices: &Devices) -> Input {
    Main::input(&Frame { world: simulation.world(), devices })
}

/// Presses the button and confirms that the state is back to what it was at the start.
fn restart_and_check(simulation: &mut Simulation<Main>) {
    let devices = Devices::click(simulation.world(), RESTART).unwrap();
    let input = input(simulation, &devices);
    assert!(input.restart);
    simulation.step(&input);
    assert_eq!(state(simulation.world()), State::Playing);
    assert_eq!(gems_left(simulation.world()), 5);
    play(simulation, &[(0, 0, 30)]);
    assert!(ball(simulation).distance(Vec3::new(0.0, 0.4, 1.5)) < 0.01, "{}", ball(simulation));
}

#[test]
fn すべてのシーンに問題がない() {
    assert_eq!(check(&Assets::open(ASSETS).unwrap(), &Main::registry(), Main::START_SCENE), []);
}

#[test]
fn 開始からクリアまで遊べる() {
    let mut simulation = start();
    play(&mut simulation, CLEAR);
    assert_eq!(gems_left(simulation.world()), 0);
    assert_eq!(state(simulation.world()), State::Cleared);
}

#[test]
fn 床から落ちると失敗する() {
    let mut simulation = start();
    fall(&mut simulation);
    assert_eq!(state(simulation.world()), State::Failed);
}

#[test]
fn もう一度を押すと最初に戻り_またクリアできる() {
    let mut simulation = start();
    fall(&mut simulation);
    restart_and_check(&mut simulation);
    play(&mut simulation, CLEAR);
    assert_eq!(state(simulation.world()), State::Cleared);
    restart_and_check(&mut simulation);
}

#[test]
fn 指で引いた向きとキーの向きに転がる() {
    let mut simulation = start();
    let mut devices = Devices::idle(Vec2::new(9.0, 16.0));
    let (start, position) = (Vec2::new(180.0, 200.0), Vec2::new(150.0, 240.0));
    devices.pointers = vec![Pointer { id: 0, phase: Phase::Held, start, position }];
    let dragged = input(&simulation, &devices);
    assert_eq!((dragged.x, dragged.y), (-50, 66));
    let before = ball(&simulation);
    for _ in 0..30 {
        simulation.step(&dragged);
    }
    let after = ball(&simulation);
    assert!(after.x < before.x - 0.3 && after.z < before.z - 0.3, "{after}");

    devices.pointers.clear();
    devices.held.insert(Key::Right);
    let pushed = input(&simulation, &devices);
    assert_eq!((pushed.x, pushed.y), (100, 0));
}
