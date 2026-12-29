use std::collections::BTreeSet;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entity::Entity;
use crate::registry::Component;
use crate::view::{Area, Button, camera, layout};
use crate::world::World;

/// The length of the shorter side of the screen, in UI units.
pub const UI_SHORT_SIDE: f32 = 360.0;

/// The keys available to games.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Space,
    Enter,
    Escape,
    /// `'A'` to `'Z'` and `'0'` to `'9'`.
    Char(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Pressed on this tick.
    Pressed,
    /// Being held down.
    Held,
    /// Released on this tick.
    Released,
}

/// A finger or the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// A number that does not change while touching.
    pub id: u64,
    pub phase: Phase,
    /// The position from the bottom left of the screen, in UI units.
    pub position: Vec2,
    /// The position where the press started.
    pub start: Vec2,
}

/// A single message exchanged with a native plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeMessage {
    pub plugin: String,
    pub payload: Value,
}

/// The state of the devices for one tick.
#[derive(Clone, Debug)]
pub struct Devices {
    /// The screen size in UI units.
    pub size: Vec2,
    /// The area not hidden by the notch and the like.
    pub safe: Area,
    pub held: BTreeSet<Key>,
    /// The keys pressed on this tick.
    pub pressed: BTreeSet<Key>,
    /// In the order they touched.
    pub pointers: Vec<Pointer>,
    /// What arrived from native plugins.
    pub native: Vec<NativeMessage>,
}

impl Devices {
    /// The state with no input at all. Only the aspect ratio of `size` is used.
    pub fn idle(size: Vec2) -> Self {
        let size = size * (UI_SHORT_SIDE / size.min_element());
        Self {
            size,
            safe: Area { min: Vec2::ZERO, max: size },
            held: BTreeSet::new(),
            pressed: BTreeSet::new(),
            pointers: Vec::new(),
            native: Vec::new(),
        }
    }

    /// The state in which the center of the button at `path` was pressed and released. Used in
    /// tests.
    pub fn click(world: &World, path: &str) -> Option<Self> {
        let mut devices = Self::idle(Vec2::new(9.0, 16.0));
        let (_, area) = layout(world, devices.safe)
            .into_iter()
            .find(|(entity, _)| world.path(*entity).as_deref() == Some(path))?;
        let position = area.center();
        let phase = Phase::Released;
        devices.pointers = vec![Pointer { id: 0, phase, position, start: position }];
        Some(devices)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// The state of the screen and devices passed to `Game::input`.
pub struct Frame<'a> {
    pub world: &'a World,
    pub devices: &'a Devices,
}

impl<'a> Frame<'a> {
    pub fn pressed(&self, key: Key) -> bool {
        self.devices.pressed.contains(&key)
    }

    pub fn held(&self, key: Key) -> bool {
        self.devices.held.contains(&key)
    }

    /// The first finger to touch, or the mouse.
    pub fn pointer(&self) -> Option<Pointer> {
        self.devices.pointers.first().copied()
    }

    /// If the button that was pressed and released has a `T`, returns it. `T` serves as the message
    /// that says which button it is.
    pub fn clicked<T: Component>(&self) -> Option<&'a T> {
        self.released().find_map(|pointer| {
            let button = self.button_at(pointer.position)?;
            let same = self.button_at(pointer.start) == Some(button);
            self.world.get::<T>(button).filter(|_| same)
        })
    }

    /// The `T` attached to each button a finger is on. Use it for buttons that act while held down.
    pub fn holding<T: Component>(&self) -> impl Iterator<Item = &'a T> {
        self.devices
            .pointers
            .iter()
            .filter(|pointer| pointer.phase != Phase::Released)
            .filter_map(|pointer| self.world.get::<T>(self.button_at(pointer.position)?))
    }

    fn released(&self) -> impl Iterator<Item = &'a Pointer> {
        self.devices.pointers.iter().filter(|pointer| pointer.phase == Phase::Released)
    }

    /// The frontmost button at this position. Disabled buttons are not returned.
    pub fn button_at(&self, position: Vec2) -> Option<Entity> {
        layout(self.world, self.devices.safe)
            .into_iter()
            .rev()
            .filter(|(_, area)| area.contains(position))
            .find_map(|(entity, _)| Some((entity, self.world.get::<Button>(entity)?)))
            .filter(|(_, button)| button.enabled)
            .map(|(entity, _)| entity)
    }

    /// The direction of a finger swipe made outside buttons.
    pub fn swiped(&self) -> Option<Direction> {
        let moved = self
            .released()
            .filter(|pointer| self.button_at(pointer.start).is_none())
            .map(|pointer| pointer.position - pointer.start)
            .find(|moved| moved.length() >= 24.0)?;
        Some(match (moved.x.abs() > moved.y.abs(), moved.x > 0.0, moved.y > 0.0) {
            (true, true, _) => Direction::Right,
            (true, false, _) => Direction::Left,
            (false, _, true) => Direction::Up,
            (false, _, false) => Direction::Down,
        })
    }

    /// The point on the XY plane (Z = 0) under the finger or mouse. Fingers that started on a
    /// button are excluded.
    pub fn pointer_on_plane(&self) -> Option<Vec2> {
        let mut pointers = self.devices.pointers.iter();
        let pointer = pointers.find(|pointer| self.button_at(pointer.start).is_none())?;
        let (origin, direction) = pointer_ray(self.world, self.devices.size, pointer.position)?;
        let distance = -origin.z / direction.z;
        distance.is_finite().then(|| (origin + direction * distance).truncate())
    }
}

/// The origin and direction of a line extended into the world from a point on the screen.
pub fn pointer_ray(world: &World, size: Vec2, position: Vec2) -> Option<(Vec3, Vec3)> {
    let (_, matrix) = camera(world, size)?;
    let inverse = matrix.inverse();
    let point = position / size * 2.0 - 1.0;
    let near = inverse.project_point3(point.extend(0.0));
    let far = inverse.project_point3(point.extend(1.0));
    Some((near, (far - near).normalize_or_zero()))
}
