//! A marble-rolling game. Collect every gem and get onto the goal disc to clear it.

use engine::glam::{Quat, Vec2, Vec3};
use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::serde_json::json;
use engine::view::{Hidden, Mesh, Text};
use engine::{
    Component, Entity, Frame, Game, Key, Phase, Registry, System, TICKS_PER_SECOND, World, libm,
};
use physics::d3::{self, Body};

pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

/// Dragging farther than this does not make the marble any faster. In UI units.
const FULL_DRAG: f32 = 60.0;
/// Lengths up to this are treated as finger jitter. In UI units.
const DEAD_DRAG: f32 = 6.0;

pub struct Main;

app::mobile!(Main);

impl Game for Main {
    const NAME: &'static str = "marble";
    const START_SCENE: &'static str = "main.scene.json";
    type Input = Input;

    fn register(registry: &mut Registry) {
        registry
            .component::<Ball>()
            .component::<Gem>()
            .component::<Goal>()
            .component::<Follow>()
            .component::<Stage>()
            .component::<Label>()
            .component::<Panel>()
            .component::<Restart>();
        d3::register(registry);
    }

    fn systems() -> Vec<System<Input>> {
        vec![
            System { name: "restart", run: restart },
            System { name: "roll_ball", run: roll_ball },
            d3::system(),
            System { name: "collect_gems", run: collect_gems },
            System { name: "judge", run: judge },
            System { name: "spin_gems", run: spin_gems },
            System { name: "light_goal", run: light_goal },
            System { name: "follow_ball", run: follow_ball },
            System { name: "update_labels", run: update_labels },
            System { name: "update_panel", run: update_panel },
        ]
    }

    fn input(frame: &Frame) -> Input {
        let axis =
            |minus, plus| f32::from(i8::from(frame.held(plus)) - i8::from(frame.held(minus)));
        let mut pull = Vec2::new(axis(Key::Left, Key::Right), axis(Key::Down, Key::Up));
        if let Some(pointer) = frame.pointer()
            && pointer.phase != Phase::Released
        {
            let drag = pointer.position - pointer.start;
            if drag.length() > DEAD_DRAG {
                pull = drag / FULL_DRAG;
            }
        }
        let pull = pull.clamp_length_max(1.0) * 100.0;
        Input {
            x: pull.x as i8,
            y: pull.y as i8,
            restart: frame.clicked::<Restart>().is_some() || frame.pressed(Key::Char('R')),
        }
    }
}

/// The input for one tick. `x` is positive to the right and `y` is positive away from the viewer,
/// from -100 to 100.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "engine::serde", default)]
pub struct Input {
    pub x: i8,
    pub y: i8,
    pub restart: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Ball {
    /// Meters per second.
    pub max_speed: f32,
    /// How much the speed can change per second.
    pub acceleration: f32,
    /// How much speed is lost per second when there is no input.
    pub brake: f32,
}

impl Component for Ball {
    const NAME: &'static str = "Ball";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Gem {}

impl Component for Gem {
    const NAME: &'static str = "Gem";
}

/// The goal disc. Turns the `ready` color once all the gems are collected.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Goal {
    pub waiting: [f32; 4],
    pub ready: [f32; 4],
}

impl Component for Goal {
    const NAME: &'static str = "Goal";
}

/// A camera that follows the marble at a distance of `offset`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Follow {
    pub offset: [f32; 3],
}

impl Component for Follow {
    const NAME: &'static str = "Follow";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde", rename_all = "snake_case")]
pub enum State {
    Playing,
    Cleared,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Stage {
    pub state: State,
    /// The game is failed when the marble falls below this height.
    pub bottom: f32,
}

impl Component for Stage {
    const NAME: &'static str = "Stage";
}

/// Text that is rewritten to match the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde", rename_all = "snake_case")]
pub enum Label {
    Gems,
    Hint,
    Result,
}

impl Component for Label {
    const NAME: &'static str = "Label";
}

/// The result screen. Hidden during play.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Panel {}

impl Component for Panel {
    const NAME: &'static str = "Panel";
}

/// The "Play again" button.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Restart {}

impl Component for Restart {
    const NAME: &'static str = "Restart";
}

fn all<T: Component>(world: &World) -> Vec<Entity> {
    world.query::<T>().map(|(entity, _)| entity).collect()
}

pub fn state(world: &World) -> State {
    world.query::<Stage>().next().map_or(State::Playing, |(_, stage)| stage.state)
}

pub fn gems_left(world: &World) -> usize {
    world.query::<Gem>().count()
}

fn restart(world: &mut World, input: &Input) {
    if input.restart {
        world.change_scene(Main::START_SCENE, json!({}));
    }
}

fn set_state(world: &mut World, state: State) {
    for entity in all::<Stage>(world) {
        if let Some(stage) = world.get_mut::<Stage>(entity) {
            stage.state = state;
        }
    }
}

fn roll_ball(world: &mut World, input: &Input) {
    let state = state(world);
    let pull = if state == State::Playing {
        Vec2::new(f32::from(input.x), -f32::from(input.y)) / 100.0
    } else {
        Vec2::ZERO
    };
    let balls: Vec<(Entity, Ball)> = world.query::<Ball>().map(|(e, b)| (e, b.clone())).collect();
    for (entity, ball) in balls {
        // The direction cannot be changed in midair.
        if !d3::grounded(world, entity) {
            continue;
        }
        let Some(body) = world.get_mut::<Body>(entity) else { continue };
        let now = Vec2::new(body.velocity[0], body.velocity[2]);
        let target = pull.clamp_length_max(1.0) * ball.max_speed;
        let rate = if pull == Vec2::ZERO { ball.brake } else { ball.acceleration };
        let change = (target - now).clamp_length_max(rate / TICKS_PER_SECOND as f32);
        body.velocity[0] += change.x;
        body.velocity[2] += change.y;
    }
}

fn collect_gems(world: &mut World, _: &Input) {
    if state(world) != State::Playing {
        return;
    }
    for ball in all::<Ball>(world) {
        for touch in d3::touches(world, ball) {
            if world.get::<Gem>(touch.other).is_some() {
                world.despawn(touch.other);
            }
        }
    }
}

fn judge(world: &mut World, _: &Input) {
    let Some(stage) = world.query::<Stage>().next().map(|(_, stage)| stage.clone()) else { return };
    if stage.state != State::Playing {
        return;
    }
    for ball in all::<Ball>(world) {
        let fallen = world.transform(ball).is_some_and(|t| t.position.y < stage.bottom);
        let on_goal = d3::touches(world, ball).iter().any(|t| world.get::<Goal>(t.other).is_some());
        if fallen {
            set_state(world, State::Failed);
        } else if on_goal && gems_left(world) == 0 {
            set_state(world, State::Cleared);
        }
    }
}

fn spin_gems(world: &mut World, _: &Input) {
    let half = 0.02_f32;
    let turn = Quat::from_xyzw(0.0, libm::sinf(half), 0.0, libm::cosf(half));
    for entity in all::<Gem>(world) {
        if let Some(transform) = world.transform_mut(entity) {
            transform.rotation = (turn * transform.rotation).normalize();
        }
    }
}

fn light_goal(world: &mut World, _: &Input) {
    let ready = gems_left(world) == 0;
    let goals: Vec<(Entity, Goal)> = world.query::<Goal>().map(|(e, g)| (e, g.clone())).collect();
    for (entity, goal) in goals {
        if let Some(mesh) = world.get_mut::<Mesh>(entity) {
            mesh.color = if ready { goal.ready } else { goal.waiting };
        }
    }
}

fn follow_ball(world: &mut World, _: &Input) {
    // Do not follow a fallen marble; keep showing where it fell.
    let bottom = world.query::<Stage>().next().map_or(0.0, |(_, stage)| stage.bottom);
    let Some(ball) =
        all::<Ball>(world).first().and_then(|e| world.transform(*e)).map(|t| t.position)
    else {
        return;
    };
    let cameras: Vec<(Entity, Vec3)> =
        world.query::<Follow>().map(|(e, f)| (e, Vec3::from(f.offset))).collect();
    for (entity, offset) in cameras {
        if let Some(transform) = world.transform_mut(entity)
            && ball.y > bottom
        {
            let target = Vec3::new(ball.x * 0.6, ball.y.max(-1.0), ball.z) + offset;
            transform.position += (target - transform.position) * 0.12;
        }
    }
}

fn update_labels(world: &mut World, _: &Input) {
    let left = gems_left(world);
    let state = state(world);
    let labels: Vec<(Entity, Label)> = world.query::<Label>().map(|(e, l)| (e, *l)).collect();
    for (entity, label) in labels {
        let Some(text) = world.get_mut::<Text>(entity) else { continue };
        text.text = match (label, state) {
            (Label::Gems, _) => format!("残りの宝石 {left} 個"),
            (Label::Hint, State::Playing) if left == 0 => "光る円盤に乗ろう".into(),
            (Label::Hint, State::Playing) => "引いた向きに玉が転がる".into(),
            (Label::Hint, State::Cleared) => "宝石をすべて集めた".into(),
            (Label::Hint, State::Failed) => "床の端に気をつけよう".into(),
            (Label::Result, State::Failed) => "落ちてしまった".into(),
            (Label::Result, _) => "クリア！".into(),
        };
    }
}

fn update_panel(world: &mut World, _: &Input) {
    let shown = state(world) != State::Playing;
    for entity in all::<Panel>(world) {
        if shown {
            world.remove::<Hidden>(entity);
        } else {
            world.insert(entity, Hidden {});
        }
    }
}
