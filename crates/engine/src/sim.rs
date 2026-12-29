use std::fmt::Debug;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::assets::Assets;
use crate::check;
use crate::diagnostic::Diagnostic;
use crate::input::Frame;
use crate::registry::Registry;
use crate::world::{StateHash, World};

/// How many times per second the state advances.
pub const TICKS_PER_SECOND: u32 = 60;

/// A single process that advances the state. It is a function pointer, so it cannot hide any state
/// of its own.
pub struct System<I> {
    pub name: &'static str,
    pub run: fn(&mut World, &I),
}

/// The definition of a game.
///
/// The next state must be determined solely by the current `World` and the input. Use time, random
/// numbers and files only through the input or the `World`.
pub trait Game {
    const NAME: &'static str;
    /// The scene to open first.
    const START_SCENE: &'static str;
    /// The input for one tick. `Default` means no input at all.
    type Input: Clone + Debug + Default + Serialize + DeserializeOwned;

    fn register(registry: &mut Registry);
    /// Run on a single thread in the order written.
    fn systems() -> Vec<System<Self::Input>>;

    /// Turns the state of the screen and devices into the game's input. Called once per tick, only
    /// when running with a screen.
    fn input(_frame: &Frame) -> Self::Input {
        Self::Input::default()
    }

    /// The rules for `explore` to check. Without them, `explore` cannot be used.
    fn rules() -> Option<Rules<Self::Input>> {
        None
    }

    fn registry() -> Registry {
        let mut registry = Registry::default();
        Self::register(&mut registry);
        registry
    }
}

/// Rules that must hold for any sequence of actions.
pub struct Rules<I> {
    /// All the actions that can be chosen on a tick. Actions not listed here are not explored.
    pub inputs: Vec<I>,
    /// Conditions that must hold in every state.
    pub invariants: Vec<Invariant>,
    /// Whether the state is cleared. If given, states from which that can no longer be reached
    /// (dead ends) are also searched for.
    pub cleared: Option<fn(&World) -> bool>,
}

pub struct Invariant {
    pub name: &'static str,
    pub holds: fn(&World) -> bool,
}

/// A running game.
pub struct Simulation<G: Game> {
    world: World,
    systems: Vec<System<G::Input>>,
}

impl<G: Game> Clone for Simulation<G> {
    fn clone(&self) -> Self {
        Self { world: self.world.clone(), systems: G::systems() }
    }
}

impl<G: Game> Simulation<G> {
    pub fn start(assets: &Assets, scene: &str, seed: u64) -> Result<Self, Vec<Diagnostic>> {
        let world = check::load(assets, G::registry(), scene, seed)?;
        Ok(Self { world, systems: G::systems() })
    }

    pub fn step(&mut self, input: &G::Input) {
        self.world.clear_requests();
        for system in &self.systems {
            (system.run)(&mut self.world, input);
        }
        self.world.finish_scene_change();
        self.world.advance();
    }

    pub fn world(&self) -> &World {
        &self.world
    }
}

const REPLAY_FORMAT: u32 = 2;

/// A recorded run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replay<I> {
    format: u32,
    game: String,
    pub scene: String,
    pub seed: u64,
    pub inputs: Vec<I>,
    /// The state hashes at the start and after each tick. One more than `inputs`.
    pub hashes: Vec<StateHash>,
}

#[derive(Debug, PartialEq)]
pub enum ReplayError {
    Scene(Vec<Diagnostic>),
    Format(u32),
    Game(String),
    HashCount {
        expected: usize,
        actual: usize,
    },
    /// After advancing `tick` ticks, the state differed from the recording.
    Diverged {
        tick: usize,
        expected: StateHash,
        actual: StateHash,
    },
}

impl<I> Replay<I> {
    pub fn record<G: Game<Input = I>>(
        assets: &Assets,
        scene: &str,
        seed: u64,
        inputs: Vec<I>,
    ) -> Result<Self, Vec<Diagnostic>> {
        let mut simulation = Simulation::<G>::start(assets, scene, seed)?;
        let mut hashes = vec![simulation.world.hash()];
        for input in &inputs {
            simulation.step(input);
            hashes.push(simulation.world.hash());
        }
        Ok(Self {
            format: REPLAY_FORMAT,
            game: G::NAME.into(),
            scene: scene.into(),
            seed,
            inputs,
            hashes,
        })
    }

    /// Replays and confirms that the state matches the recording at every point.
    pub fn verify<G: Game<Input = I>>(
        &self,
        assets: &Assets,
    ) -> Result<Simulation<G>, ReplayError> {
        if self.format != REPLAY_FORMAT {
            return Err(ReplayError::Format(self.format));
        }
        if self.game != G::NAME {
            return Err(ReplayError::Game(self.game.clone()));
        }
        let expected = self.inputs.len() + 1;
        if self.hashes.len() != expected {
            return Err(ReplayError::HashCount { expected, actual: self.hashes.len() });
        }
        let mut simulation =
            Simulation::<G>::start(assets, &self.scene, self.seed).map_err(ReplayError::Scene)?;
        for (tick, expected) in self.hashes.iter().enumerate() {
            if let Some(input) = tick.checked_sub(1).map(|index| &self.inputs[index]) {
                simulation.step(input);
            }
            let actual = simulation.world.hash();
            if actual != *expected {
                return Err(ReplayError::Diverged { tick, expected: *expected, actual });
            }
        }
        Ok(simulation)
    }
}
