use std::fmt::Debug;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::assets::Assets;
use crate::check;
use crate::diagnostic::Diagnostic;
use crate::input::Frame;
use crate::registry::Registry;
use crate::world::{StateHash, World};

/// 1 秒間に状態を進める回数。
pub const TICKS_PER_SECOND: u32 = 60;

/// 状態を進める処理 1 つ。関数ポインタなので、処理の側に状態を隠し持てない。
pub struct System<I> {
    pub name: &'static str,
    pub run: fn(&mut World, &I),
}

/// ゲームの定義。
///
/// 次の状態は今の `World` と入力だけで決まるようにする。時刻、乱数、ファイルは、
/// 入力か `World` を通して使う。
pub trait Game {
    const NAME: &'static str;
    /// 最初に開くシーン。
    const START_SCENE: &'static str;
    /// 1 回分の入力。`Default` は何も操作していないことを表す。
    type Input: Clone + Debug + Default + Serialize + DeserializeOwned;

    fn register(registry: &mut Registry);
    /// 書いた順に 1 スレッドで動く。
    fn systems() -> Vec<System<Self::Input>>;

    /// 画面と機器の状態を、ゲームの入力に変える。画面つきで動かすときだけ、1 回進めるごとに呼ばれる。
    fn input(_frame: &Frame) -> Self::Input {
        Self::Input::default()
    }

    /// `explore` に調べさせるルール。書かなければ `explore` は使えない。
    fn rules() -> Option<Rules<Self::Input>> {
        None
    }

    fn registry() -> Registry {
        let mut registry = Registry::default();
        Self::register(&mut registry);
        registry
    }
}

/// どの操作の列でも守られるべきルール。
pub struct Rules<I> {
    /// 1 回に選べる操作のすべて。ここにない操作は調べない。
    pub inputs: Vec<I>,
    /// すべての状態で成り立つべき条件。
    pub invariants: Vec<Invariant>,
    /// クリアした状態か。書くと、そこへたどり着けなくなる状態（詰み）も探す。
    pub cleared: Option<fn(&World) -> bool>,
}

pub struct Invariant {
    pub name: &'static str,
    pub holds: fn(&World) -> bool,
}

/// 実行中のゲーム。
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

/// 記録した実行。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replay<I> {
    format: u32,
    game: String,
    pub scene: String,
    pub seed: u64,
    pub inputs: Vec<I>,
    /// 開始時と、1 回進めるごとの状態のハッシュ。`inputs` より 1 つ多い。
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
    /// `tick` 回進めた時点で、記録と違う状態になった。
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

    /// 再生し、すべての時点で記録と同じ状態になることを確かめる。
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
