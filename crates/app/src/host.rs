use engine::cli::{Failure, Session, describe};
use engine::glam::Vec2;
use engine::view::{Area, Mesh, MeshShape, Model, Sprite, layout, visible};
use engine::{
    Assets, Devices, Entity, Frame, Game, Key, Phase, Pointer, Simulation, TICKS_PER_SECOND, World,
    pointer_ray,
};

use crate::audio::Audio;
use crate::native;
use crate::render::Overlay;

const STEP: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// Interval between the states kept for rewinding.
const SNAPSHOT_INTERVAL: usize = 60;
/// Maximum number of ticks to advance before drawing a frame when running behind.
const MAX_STEPS: u32 = 5;
const BAR_HEIGHT: f32 = 44.0;

/// A game running in a window. It never touches the window itself.
pub(crate) struct Host<G: Game> {
    assets: Assets,
    simulation: Simulation<G>,
    pub inputs: Vec<G::Input>,
    pub devices: Devices,
    audio: Option<Audio>,
    behind: f32,
    viewer: Option<Viewer<G>>,
}

struct Viewer<G: Game> {
    /// The state at every `SNAPSHOT_INTERVAL` ticks.
    snapshots: Vec<Simulation<G>>,
    paused: bool,
    seeking: bool,
    selected: Option<Entity>,
}

impl<G: Game> Host<G> {
    pub fn new(session: Session<G>, viewer: bool, audio: Option<Audio>) -> Result<Self, Failure> {
        let simulation = session.start()?;
        Ok(Self {
            viewer: viewer.then(|| Viewer {
                snapshots: vec![simulation.clone()],
                paused: false,
                seeking: false,
                selected: None,
            }),
            simulation,
            assets: session.assets,
            inputs: session.inputs,
            devices: Devices::idle(Vec2::new(9.0, 16.0)),
            audio,
            behind: 0.0,
        })
    }

    pub fn world(&self) -> &World {
        self.simulation.world()
    }

    pub fn assets(&self) -> &Assets {
        &self.assets
    }

    pub fn resize(&mut self, size: Vec2, safe: Area) {
        self.devices.size = size;
        self.devices.safe = safe;
    }

    /// Advances by `seconds`.
    pub fn advance(&mut self, seconds: f32) {
        let playing = self.viewer.as_ref().is_none_or(|viewer| !viewer.paused);
        if playing {
            self.behind = (self.behind + seconds).min(STEP * MAX_STEPS as f32);
            while self.behind >= STEP {
                self.behind -= STEP;
                self.step();
            }
        }
        if let Some(audio) = &mut self.audio {
            audio.follow_music(self.simulation.world(), &self.assets, playing);
        }
    }

    /// Pauses the music while in the background.
    pub fn suspend(&mut self) {
        if let Some(audio) = &mut self.audio {
            audio.follow_music(self.simulation.world(), &self.assets, false);
        }
    }

    fn step(&mut self) {
        let tick = self.simulation.world().tick() as usize;
        let live = tick == self.inputs.len();
        if live {
            self.devices.native = native::receive();
            let frame = Frame { world: self.simulation.world(), devices: &self.devices };
            self.inputs.push(G::input(&frame));
        }
        self.simulation.step(&self.inputs[tick]);
        let world = self.simulation.world();
        if let Some(audio) = &mut self.audio {
            audio.play_requests(world, &self.assets);
        }
        // Do not show ads and the like again when merely looking back.
        if live {
            world.requests().1.iter().for_each(native::send);
        }
        self.devices.pressed.clear();
        self.devices.native.clear();
        self.devices.pointers.retain(|pointer| pointer.phase != Phase::Released);
        self.devices.pointers.iter_mut().for_each(|pointer| pointer.phase = Phase::Held);
        if let Some(viewer) = &mut self.viewer
            && (tick + 1) == viewer.snapshots.len() * SNAPSHOT_INTERVAL
        {
            viewer.snapshots.push(self.simulation.clone());
        }
    }

    pub fn key(&mut self, key: Key, down: bool) {
        if down {
            if self.devices.held.insert(key) {
                self.devices.pressed.insert(key);
            }
        } else {
            self.devices.held.remove(&key);
        }
    }

    /// `position` is in UI units. For movement while pressed, set `phase` to `Held`.
    pub fn pointer(&mut self, id: u64, phase: Phase, position: Vec2) {
        if self.viewer_pointer(phase, position) {
            return;
        }
        let pointers = &mut self.devices.pointers;
        if phase == Phase::Pressed {
            pointers.retain(|pointer| pointer.id != id);
            pointers.push(Pointer { id, phase, position, start: position });
        } else if let Some(pointer) =
            pointers.iter_mut().find(|pointer| pointer.id == id && pointer.phase != Phase::Released)
        {
            pointer.position = position;
            if phase == Phase::Released {
                pointer.phase = phase;
            }
        }
    }

    /// If this is a viewer control, handles it and returns `true`.
    fn viewer_pointer(&mut self, phase: Phase, position: Vec2) -> bool {
        let bar = self.bar();
        let Some(viewer) = &mut self.viewer else { return false };
        if viewer.seeking {
            viewer.seeking = phase != Phase::Released;
            self.seek_to(position.x);
            return true;
        }
        if phase == Phase::Pressed && bar.button.contains(position) {
            viewer.paused = !viewer.paused;
            viewer.selected = viewer.selected.filter(|_| viewer.paused);
            return true;
        }
        if phase == Phase::Pressed && bar.timeline.contains(position) {
            viewer.paused = true;
            viewer.seeking = true;
            self.seek_to(position.x);
            return true;
        }
        if !viewer.paused {
            return bar.whole.contains(position) && phase == Phase::Pressed;
        }
        if phase == Phase::Pressed && !bar.whole.contains(position) {
            viewer.selected = pick(self.simulation.world(), &self.devices, position);
        }
        true
    }

    fn seek_to(&mut self, x: f32) {
        let timeline = self.bar().timeline;
        let ratio = ((x - timeline.min.x) / timeline.size().x).clamp(0.0, 1.0);
        self.seek((ratio * self.inputs.len() as f32).round() as usize);
    }

    /// Moves to the point where the recorded input has been advanced by `tick` ticks.
    pub fn seek(&mut self, tick: usize) {
        let tick = tick.min(self.inputs.len());
        let Some(viewer) = &mut self.viewer else { return };
        let nearest = (tick / SNAPSHOT_INTERVAL).min(viewer.snapshots.len() - 1);
        self.simulation = viewer.snapshots[nearest].clone();
        for at in nearest * SNAPSHOT_INTERVAL..tick {
            self.simulation.step(&self.inputs[at]);
            if at + 1 == viewer.snapshots.len() * SNAPSHOT_INTERVAL {
                viewer.snapshots.push(self.simulation.clone());
            }
        }
        viewer.selected =
            viewer.selected.filter(|&entity| self.simulation.world().contains(entity));
        self.behind = 0.0;
    }

    /// Moves by a single tick, backwards if negative.
    pub fn nudge(&mut self, by: isize) {
        let Some(viewer) = &mut self.viewer else { return };
        viewer.paused = true;
        let tick = self.simulation.world().tick() as usize;
        self.seek(tick.saturating_add_signed(by));
    }

    pub fn is_viewer(&self) -> bool {
        self.viewer.is_some()
    }

    pub fn pressed_buttons(&self) -> Vec<Entity> {
        let frame = Frame { world: self.world(), devices: &self.devices };
        let pointers = self.devices.pointers.iter();
        pointers.filter_map(|pointer| frame.button_at(pointer.position)).collect()
    }

    fn bar(&self) -> Bar {
        let safe = self.devices.safe;
        let whole = Area { min: safe.min, max: Vec2::new(safe.max.x, safe.min.y + BAR_HEIGHT) };
        let button = Area { min: whole.min, max: Vec2::new(whole.min.x + 64.0, whole.max.y) };
        let label = Area { min: Vec2::new(whole.max.x - 96.0, whole.min.y), max: whole.max };
        let timeline = Area {
            min: Vec2::new(button.max.x + 8.0, whole.min.y),
            max: Vec2::new(label.min.x - 8.0, whole.max.y),
        };
        Bar { whole, button, label, timeline }
    }

    pub fn overlays(&self) -> Vec<Overlay> {
        let Some(viewer) = &self.viewer else { return Vec::new() };
        let bar = self.bar();
        let tick = self.world().tick() as usize;
        let ratio = tick as f32 / self.inputs.len().max(1) as f32;
        let middle = bar.whole.center().y;
        let track = |from: f32, to: f32, half: f32| Area {
            min: Vec2::new(bar.timeline.min.x + bar.timeline.size().x * from, middle - half),
            max: Vec2::new(bar.timeline.min.x + bar.timeline.size().x * to, middle + half),
        };
        let label = |area, text: String| Overlay::Label { area, text, size: 14.0 };
        let mut overlays = vec![
            Overlay::Box { area: bar.whole, color: [0.08, 0.09, 0.11, 0.92] },
            Overlay::Box { area: bar.button, color: [0.2, 0.42, 0.75, 1.0] },
            label(bar.button, if viewer.paused { "Play" } else { "Pause" }.into()),
            Overlay::Box { area: track(0.0, 1.0, 3.0), color: [0.35, 0.37, 0.4, 1.0] },
            Overlay::Box { area: track(0.0, ratio, 3.0), color: [0.4, 0.68, 1.0, 1.0] },
            label(bar.label, format!("{tick} / {}", self.inputs.len())),
        ];
        if let Some(entity) = viewer.selected {
            let area = Area {
                min: Vec2::new(self.devices.safe.min.x, self.devices.safe.max.y - 210.0),
                max: self.devices.safe.max,
            };
            overlays.push(Overlay::Box { area, color: [0.08, 0.09, 0.11, 0.92] });
            overlays.push(Overlay::Label { area, text: self.summary(entity), size: 11.0 });
        }
        overlays
    }

    /// Where the selected entity is and what it contains.
    fn summary(&self, entity: Entity) -> String {
        let world = self.world();
        let path = world.path(entity).unwrap_or_default();
        let details = describe(world, &path, entity);
        let origin = world.origin(entity).unwrap_or("created at runtime");
        let mut lines =
            vec![path, origin.to_owned(), format!("position {}", details["transform"]["position"])];
        if let Some(components) = details["components"].as_object() {
            lines.extend(components.iter().map(|(name, value)| {
                let line = format!("{name} {value}");
                if line.chars().count() > 90 {
                    line.chars().take(90).chain("…".chars()).collect()
                } else {
                    line
                }
            }));
        }
        lines.truncate(12);
        lines.join("\n")
    }
}

struct Bar {
    whole: Area,
    button: Area,
    label: Area,
    timeline: Area,
}

/// The frontmost thing visible at this position. Models are tested as boxes of size 1.
fn pick(world: &World, devices: &Devices, position: Vec2) -> Option<Entity> {
    let ui = layout(world, devices.safe)
        .into_iter()
        .rev()
        .find(|(entity, area)| area.contains(position) && world.components(*entity).len() > 1);
    if let Some((entity, _)) = ui {
        return Some(entity);
    }
    let (origin, direction) = pointer_ray(world, devices.size, position)?;
    let mut nearest: Option<(f32, Entity)> = None;
    for entity in visible(world) {
        if world.get::<engine::view::UiRect>(entity).is_some() {
            continue;
        }
        let half = if let Some(sprite) = world.get::<Sprite>(entity) {
            Vec2::from(sprite.size).extend(0.001) / 2.0
        } else if let Some(mesh) = world.get::<Mesh>(entity) {
            let size = engine::glam::Vec3::from(mesh.size);
            size / if mesh.shape == MeshShape::Sphere { 2.2 } else { 2.0 }
        } else if world.get::<Model>(entity).is_some() {
            engine::glam::Vec3::splat(0.5)
        } else {
            continue;
        };
        let Some(matrix) = world.world_matrix(entity) else { continue };
        let inverse = matrix.inverse();
        let start = inverse.transform_point3(origin);
        let step = inverse.transform_vector3(direction);
        let (a, b) = ((-half - start) / step, (half - start) / step);
        let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
        if enter <= leave && leave >= 0.0 && nearest.is_none_or(|(distance, _)| enter <= distance) {
            nearest = Some((enter, entity));
        }
    }
    nearest.map(|(_, entity)| entity)
}
