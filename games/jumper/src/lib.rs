//! A portrait-mode action game about crossing platforms to collect coins.

use engine::glam::Vec3;
use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::serde_json::{Value, json};
use engine::view::{Hidden, Sprite, Text};
use engine::{Component, Entity, Frame, Game, Key, NativeMessage, Registry, System, World};
use physics::d2::{Body, BodyKind, grounded, touches};

pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

pub struct Main;

app::mobile!(Main);

impl Game for Main {
    const NAME: &'static str = "jumper";
    const START_SCENE: &'static str = "main.scene.json";
    type Input = Input;

    fn register(registry: &mut Registry) {
        physics::d2::register(registry);
        registry
            .component::<Stage>()
            .component::<Player>()
            .component::<Coin>()
            .component::<Enemy>()
            .component::<Goal>()
            .component::<Home>()
            .component::<Control>()
            .component::<Restart>()
            .component::<WatchAd>()
            .component::<StatusText>()
            .component::<ResultPanel>()
            .component::<ResultText>();
    }

    fn systems() -> Vec<System<Input>> {
        vec![
            System { name: "remember_home", run: remember_home },
            System { name: "restart", run: restart },
            System { name: "revive", run: revive },
            System { name: "move_player", run: move_player },
            System { name: "move_enemies", run: move_enemies },
            physics::d2::system(),
            System { name: "collect_coins", run: collect_coins },
            System { name: "judge", run: judge },
            System { name: "show_state", run: show_state },
        ]
    }

    fn input(frame: &Frame) -> Input {
        let on = |control, keys: &[Key]| {
            frame.holding::<Control>().any(|held| *held == control)
                || keys.iter().any(|key| frame.held(*key) || frame.pressed(*key))
        };
        let left = on(Control::Left, &[Key::Left, Key::Char('A')]);
        let right = on(Control::Right, &[Key::Right, Key::Char('D')]);
        Input {
            x: i8::from(right) - i8::from(left),
            jump: on(Control::Jump, &[Key::Space, Key::Up, Key::Char('W')]),
            restart: frame.clicked::<Restart>().is_some()
                || frame.pressed(Key::Enter)
                || frame.pressed(Key::Char('R')),
            watch_ad: frame.clicked::<WatchAd>().is_some(),
            rewarded: frame
                .devices
                .native
                .iter()
                .any(|message| message.plugin == "ads" && message.payload["rewarded"] == true),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "engine::serde", default)]
pub struct Input {
    /// -1 is left, 1 is right.
    pub x: i8,
    /// True while jump is held down.
    pub jump: bool,
    pub restart: bool,
    /// Watch an ad to continue.
    pub watch_ad: bool,
    /// Finished watching the ad.
    pub rewarded: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde", rename_all = "snake_case")]
pub enum Outcome {
    #[default]
    Playing,
    Cleared,
    Failed,
}

/// The progress of play.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Stage {
    /// Falling below this is a failure.
    pub bottom: f32,
    #[serde(default)]
    pub score: u32,
    #[serde(default)]
    pub outcome: Outcome,
}

impl Component for Stage {
    const NAME: &'static str = "Stage";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Player {
    /// The distance run per second.
    pub speed: f32,
    /// The upward speed at the moment of jumping.
    pub jump: f32,
    #[serde(default)]
    pub jump_was_held: bool,
}

impl Component for Player {
    const NAME: &'static str = "Player";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Coin {
    pub score: u32,
    #[serde(default)]
    pub taken: bool,
}

impl Component for Coin {
    const NAME: &'static str = "Coin";
}

/// Moves back and forth horizontally around where it was placed.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Enemy {
    /// The distance moved to either side of the center.
    pub range: f32,
    pub speed: f32,
    #[serde(default)]
    pub leftward: bool,
}

impl Component for Enemy {
    const NAME: &'static str = "Enemy";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Goal {
    pub closed_color: [f32; 4],
    pub open_color: [f32; 4],
    #[serde(default)]
    pub open: bool,
}

impl Component for Goal {
    const NAME: &'static str = "Goal";
}

/// The initial position. Attached during execution.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Home {
    pub position: [f32; 3],
}

impl Component for Home {
    const NAME: &'static str = "Home";
}

/// A button that works only while held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde", rename_all = "snake_case")]
pub enum Control {
    Left,
    Right,
    Jump,
}

impl Component for Control {
    const NAME: &'static str = "Control";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Restart {}

impl Component for Restart {
    const NAME: &'static str = "Restart";
}

/// The button that watches an ad to continue with the collected coins kept. Shown only after
/// failing.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct WatchAd {}

impl Component for WatchAd {
    const NAME: &'static str = "WatchAd";
}

/// Attached to the `Text` that shows the score and the number of coins.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct StatusText {}

impl Component for StatusText {
    const NAME: &'static str = "StatusText";
}

/// Shown only when the game is over.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct ResultPanel {}

impl Component for ResultPanel {
    const NAME: &'static str = "ResultPanel";
}

/// Attached to a `Text` whose wording changes with the result.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct ResultText {
    pub cleared: String,
    pub failed: String,
}

impl Component for ResultText {
    const NAME: &'static str = "ResultText";
}

fn entities<T: Component>(world: &World) -> Vec<Entity> {
    world.query::<T>().map(|(entity, _)| entity).collect()
}

fn stage(world: &World) -> Stage {
    world.query::<Stage>().next().map(|(_, stage)| stage.clone()).unwrap_or_default()
}

fn update_stage(world: &mut World, update: impl Fn(&mut Stage)) {
    for entity in entities::<Stage>(world) {
        if let Some(stage) = world.get_mut::<Stage>(entity) {
            update(stage);
        }
    }
}

fn touches_player(world: &World, entity: Entity) -> bool {
    touches(world, entity).iter().any(|touch| world.get::<Player>(touch.other).is_some())
}

fn remember_home(world: &mut World, _: &Input) {
    for entity in entities::<Player>(world).into_iter().chain(entities::<Enemy>(world)) {
        if world.get::<Home>(entity).is_some() {
            continue;
        }
        if let Some(position) = world.transform(entity).map(|t| t.position.to_array()) {
            world.insert(entity, Home { position });
        }
    }
}

fn restart(world: &mut World, input: &Input) {
    if input.restart && stage(world).outcome != Outcome::Playing {
        world.change_scene(Main::START_SCENE, json!({}));
    }
}

fn revive(world: &mut World, input: &Input) {
    if stage(world).outcome != Outcome::Failed {
        return;
    }
    if input.watch_ad {
        world.call_native("ads", json!({ "show": "rewarded" }));
    }
    if input.rewarded {
        update_stage(world, |stage| stage.outcome = Outcome::Playing);
        for entity in entities::<Player>(world) {
            let home = world.get::<Home>(entity).map(|home| Vec3::from(home.position));
            if let (Some(home), Some(transform)) = (home, world.transform_mut(entity)) {
                transform.position = home;
            }
            if let Some(body) = world.get_mut::<Body>(entity) {
                body.kind = BodyKind::Dynamic;
                body.velocity = [0.0; 2];
            }
        }
    }
}

/// Stands in for ads when playing on a computer. Shows nothing and pretends the ad was watched to
/// the end.
pub fn fake_ads(request: &NativeMessage) -> Option<Value> {
    (request.plugin == "ads" && request.payload["show"] == "rewarded")
        .then(|| json!({ "rewarded": true }))
}

fn move_player(world: &mut World, input: &Input) {
    let playing = stage(world).outcome == Outcome::Playing;
    for entity in entities::<Player>(world) {
        let on_ground = grounded(world, entity);
        let Some(player) = world.get_mut::<Player>(entity) else { continue };
        let jumps = input.jump && !player.jump_was_held && on_ground;
        player.jump_was_held = input.jump;
        let (speed, jump) = (player.speed, player.jump);
        let Some(body) = world.get_mut::<Body>(entity) else { continue };
        if !playing {
            // Stop on the spot.
            body.kind = BodyKind::Kinematic;
            body.velocity = [0.0; 2];
            continue;
        }
        body.velocity[0] = f32::from(input.x) * speed;
        if jumps {
            body.velocity[1] = jump;
        }
    }
}

fn move_enemies(world: &mut World, _: &Input) {
    let playing = stage(world).outcome == Outcome::Playing;
    for entity in entities::<Enemy>(world) {
        let Some(x) = world.transform(entity).map(|t| t.position.x) else { continue };
        let Some(home) = world.get::<Home>(entity).map(|home| home.position[0]) else { continue };
        let Some(enemy) = world.get_mut::<Enemy>(entity) else { continue };
        if x > home + enemy.range {
            enemy.leftward = true;
        } else if x < home - enemy.range {
            enemy.leftward = false;
        }
        let speed = if enemy.leftward { -enemy.speed } else { enemy.speed };
        if let Some(body) = world.get_mut::<Body>(entity) {
            body.velocity[0] = if playing { speed } else { 0.0 };
        }
    }
}

fn collect_coins(world: &mut World, _: &Input) {
    if stage(world).outcome != Outcome::Playing {
        return;
    }
    for entity in entities::<Coin>(world) {
        if !touches_player(world, entity) {
            continue;
        }
        let Some(coin) = world.get_mut::<Coin>(entity).filter(|coin| !coin.taken) else { continue };
        coin.taken = true;
        let score = coin.score;
        world.insert(entity, Hidden {});
        update_stage(world, |stage| stage.score += score);
    }
}

fn judge(world: &mut World, _: &Input) {
    let Stage { bottom, outcome, .. } = stage(world);
    let open = world.query::<Coin>().all(|(_, coin)| coin.taken);
    for entity in entities::<Goal>(world) {
        if let Some(goal) = world.get_mut::<Goal>(entity) {
            goal.open = open;
        }
    }
    if outcome != Outcome::Playing {
        return;
    }
    let fell = world
        .query::<Player>()
        .filter_map(|(entity, _)| world.transform(entity))
        .any(|transform| transform.position.y < bottom);
    let hit = world.query::<Enemy>().any(|(entity, _)| touches_player(world, entity));
    let arrived = world.query::<Goal>().any(|(entity, _)| touches_player(world, entity));
    if fell || hit {
        update_stage(world, |stage| stage.outcome = Outcome::Failed);
    } else if open && arrived {
        update_stage(world, |stage| stage.outcome = Outcome::Cleared);
    }
}

fn show(world: &mut World, entity: Entity, shown: bool) {
    if shown {
        world.remove::<Hidden>(entity);
    } else {
        world.insert(entity, Hidden {});
    }
}

/// Reflects the state in the visuals.
fn show_state(world: &mut World, _: &Input) {
    let Stage { score, outcome, .. } = stage(world);
    let total = world.query::<Coin>().count();
    let taken = world.query::<Coin>().filter(|(_, coin)| coin.taken).count();

    for entity in entities::<Goal>(world) {
        let Some(goal) = world.get::<Goal>(entity) else { continue };
        let color = if goal.open { goal.open_color } else { goal.closed_color };
        if let Some(sprite) = world.get_mut::<Sprite>(entity) {
            sprite.color = color;
        }
    }
    for entity in entities::<StatusText>(world) {
        if let Some(text) = world.get_mut::<Text>(entity) {
            text.text = format!("得点 {score}　コイン {taken}/{total}");
        }
    }
    for entity in entities::<ResultPanel>(world) {
        show(world, entity, outcome != Outcome::Playing);
    }
    for entity in entities::<WatchAd>(world) {
        show(world, entity, outcome == Outcome::Failed);
    }
    for entity in entities::<ResultText>(world) {
        let Some(result) = world.get::<ResultText>(entity) else { continue };
        let message = match outcome {
            Outcome::Playing => String::new(),
            Outcome::Cleared => result.cleared.clone(),
            Outcome::Failed => result.failed.clone(),
        };
        if let Some(text) = world.get_mut::<Text>(entity) {
            text.text = message;
        }
    }
}
