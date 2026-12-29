//! An escape game about opening doors with keys. A key is used up after one use.

use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::{Component, Entity, Game, Registry, Rules, System, World};

pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

pub struct Escape;

impl Game for Escape {
    const NAME: &'static str = "escape";
    const START_SCENE: &'static str = "levels/house.scene.json";
    type Input = Input;

    fn register(registry: &mut Registry) {
        registry.component::<Bag>().component::<Door>();
    }

    fn systems() -> Vec<System<Input>> {
        vec![System { name: "open_door", run: open_door }]
    }

    fn rules() -> Option<Rules<Input>> {
        Some(Rules {
            inputs: (1..=3).map(Input::Open).collect(),
            invariants: Vec::new(),
            cleared: Some(|world| world.query::<Door>().any(|(_, door)| door.exit && door.opened)),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "engine::serde", rename_all = "snake_case")]
pub enum Input {
    #[default]
    Wait,
    /// Opens the door with this number.
    Open(u32),
}

/// The player's belongings.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Bag {
    pub keys: u32,
}

impl Component for Bag {
    const NAME: &'static str = "Bag";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Door {
    pub number: u32,
    /// The number of keys behind the door.
    pub keys: u32,
    pub exit: bool,
    pub opened: bool,
}

impl Component for Door {
    const NAME: &'static str = "Door";
}

fn open_door(world: &mut World, input: &Input) {
    let Input::Open(number) = *input else { return };
    let closed: Option<(Entity, u32)> = world
        .query::<Door>()
        .find(|(_, door)| door.number == number && !door.opened)
        .map(|(entity, door)| (entity, door.keys));
    let bag = world.query::<Bag>().next().map(|(entity, _)| entity);
    let (Some((door, found)), Some(bag)) = (closed, bag) else { return };
    let Some(bag) = world.get_mut::<Bag>(bag).filter(|bag| bag.keys > 0) else { return };
    bag.keys = bag.keys - 1 + found;
    if let Some(door) = world.get_mut::<Door>(door) {
        door.opened = true;
    }
}
