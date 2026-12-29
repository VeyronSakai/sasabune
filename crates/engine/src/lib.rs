//! The core of a reproducible simulation, without rendering.

mod assets;
mod check;
pub mod cli;
mod diagnostic;
mod entity;
mod explore;
mod input;
mod json;
mod registry;
mod scene;
mod sim;
mod transform;
pub mod view;
mod world;

pub use assets::{AssetPath, Assets};
pub use check::check;
pub use diagnostic::Diagnostic;
pub use entity::Entity;
pub use explore::{Exploration, ExploreError, Finding, FindingKind, explore};
pub use glam;
pub use input::{
    Devices, Direction, Frame, Key, NativeMessage, Phase, Pointer, UI_SHORT_SIDE, pointer_ray,
};
pub use libm;
pub use registry::{Component, Registry, Resource};
pub use schemars;
pub use serde;
pub use serde_json;
pub use sim::{Game, Invariant, Replay, ReplayError, Rules, Simulation, System, TICKS_PER_SECOND};
pub use transform::Transform;
pub use world::{StateHash, World};
