//! Sokoban. Push the crates onto all the goals.

use engine::glam::Vec3;
use engine::schemars::{self, JsonSchema};
use engine::serde::{Deserialize, Serialize};
use engine::view::Sprite;
use engine::{
    Component, Direction, Entity, Frame, Game, Invariant, Key, Registry, Rules, System, Transform,
    World,
};

pub const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

pub struct Sokoban;

app::mobile!(Sokoban);

impl Game for Sokoban {
    const NAME: &'static str = "sokoban";
    const START_SCENE: &'static str = "levels/first.scene.json";
    type Input = Input;

    fn register(registry: &mut Registry) {
        registry
            .component::<Grid>()
            .component::<Player>()
            .component::<Crate>()
            .component::<Goal>()
            .component::<Wall>()
            .component::<Progress>()
            .component::<Moves>();
    }

    fn systems() -> Vec<System<Input>> {
        vec![
            System { name: "move_player", run: move_player },
            System { name: "update_progress", run: update_progress },
            System { name: "place_on_grid", run: place_on_grid },
            System { name: "build_walls", run: build_walls },
        ]
    }

    fn input(frame: &Frame) -> Input {
        let swiped = frame.swiped();
        let moved = |key, direction| frame.pressed(key) || swiped == Some(direction);
        if moved(Key::Up, Direction::Up) {
            Input::Up
        } else if moved(Key::Down, Direction::Down) {
            Input::Down
        } else if moved(Key::Left, Direction::Left) {
            Input::Left
        } else if moved(Key::Right, Direction::Right) {
            Input::Right
        } else {
            Input::Wait
        }
    }

    fn rules() -> Option<Rules<Input>> {
        Some(Rules {
            inputs: vec![Input::Up, Input::Down, Input::Left, Input::Right],
            invariants: vec![Invariant {
                name: "crates_do_not_overlap",
                holds: crates_do_not_overlap,
            }],
            cleared: Some(|world| world.query::<Progress>().any(|(_, progress)| progress.solved)),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "engine::serde", rename_all = "snake_case")]
pub enum Input {
    #[default]
    Wait,
    Up,
    Down,
    Left,
    Right,
}

/// A position on the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Grid {
    pub x: i32,
    pub y: i32,
}

impl Component for Grid {
    const NAME: &'static str = "Grid";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Player {}

impl Component for Player {
    const NAME: &'static str = "Player";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Crate {}

impl Component for Crate {
    const NAME: &'static str = "Crate";
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Goal {}

impl Component for Goal {
    const NAME: &'static str = "Goal";
}

/// A rectangular wall with its bottom left at the `Grid` position.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Wall {
    pub width: i32,
    pub height: i32,
}

impl Component for Wall {
    const NAME: &'static str = "Wall";
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Progress {
    pub solved: bool,
}

impl Component for Progress {
    const NAME: &'static str = "Progress";
}

/// The number of moves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(crate = "engine::serde")]
pub struct Moves {
    pub count: u32,
}

impl Component for Moves {
    const NAME: &'static str = "Moves";
    const RECORD_ONLY: bool = true;
}

fn move_player(world: &mut World, input: &Input) {
    let (dx, dy) = match input {
        Input::Wait => return,
        Input::Up => (0, 1),
        Input::Down => (0, -1),
        Input::Left => (-1, 0),
        Input::Right => (1, 0),
    };
    let solved = world.query::<Progress>().any(|(_, progress)| progress.solved);
    if solved {
        return;
    }
    let Some((player, from)) = located::<Player>(world).next() else { return };
    let to = Grid { x: from.x + dx, y: from.y + dy };
    if is_wall(world, to) {
        return;
    }
    if let Some(pushed) = crate_at(world, to) {
        let beyond = Grid { x: to.x + dx, y: to.y + dy };
        if is_wall(world, beyond) || crate_at(world, beyond).is_some() {
            return;
        }
        world.insert(pushed, beyond);
    }
    world.insert(player, to);
    let levels: Vec<Entity> = world.query::<Moves>().map(|(entity, _)| entity).collect();
    for level in levels {
        if let Some(moves) = world.get_mut::<Moves>(level) {
            moves.count += 1;
        }
    }
}

fn update_progress(world: &mut World, _: &Input) {
    let solved = located::<Goal>(world).all(|(_, goal)| crate_at(world, goal).is_some());
    let levels: Vec<Entity> = world.query::<Progress>().map(|(entity, _)| entity).collect();
    for level in levels {
        if let Some(progress) = world.get_mut::<Progress>(level) {
            progress.solved = solved;
        }
    }
}

/// Reflects grid positions in the display positions.
fn place_on_grid(world: &mut World, _: &Input) {
    let grids: Vec<(Entity, Grid)> = world.query::<Grid>().map(|(e, grid)| (e, *grid)).collect();
    for (entity, grid) in grids {
        if let Some(transform) = world.transform_mut(entity) {
            transform.position = Vec3::new(grid.x as f32, grid.y as f32, transform.position.z);
        }
    }
}

/// Shows the wall area as tiles, one per cell.
fn build_walls(world: &mut World, _: &Input) {
    let walls: Vec<(Entity, Wall)> = world
        .query::<Wall>()
        .filter(|(entity, _)| world.children(*entity).is_empty())
        .map(|(entity, wall)| (entity, wall.clone()))
        .collect();
    for (entity, wall) in walls {
        for (x, y) in (0..wall.width).flat_map(|x| (0..wall.height).map(move |y| (x, y))) {
            let position = Vec3::new(x as f32, y as f32, 0.0);
            let transform = Transform { position, ..Default::default() };
            if let Some(block) = world.spawn(format!("Block {x} {y}"), Some(entity), transform) {
                let color = [0.36, 0.4, 0.5, 1.0];
                world.insert(block, Sprite { image: None, size: [0.96, 0.96], color });
            }
        }
    }
}

fn crates_do_not_overlap(world: &World) -> bool {
    located::<Crate>(world)
        .all(|(entity, at)| !is_wall(world, at) && crate_at(world, at) == Some(entity))
}

fn located<T: Component>(world: &World) -> impl Iterator<Item = (Entity, Grid)> {
    world.query::<T>().filter_map(|(entity, _)| Some((entity, *world.get::<Grid>(entity)?)))
}

fn crate_at(world: &World, at: Grid) -> Option<Entity> {
    located::<Crate>(world).find(|(_, grid)| *grid == at).map(|(entity, _)| entity)
}

fn is_wall(world: &World, at: Grid) -> bool {
    world.query::<Wall>().any(|(entity, wall)| {
        world.get::<Grid>(entity).is_some_and(|corner| {
            (corner.x..corner.x + wall.width).contains(&at.x)
                && (corner.y..corner.y + wall.height).contains(&at.y)
        })
    })
}
