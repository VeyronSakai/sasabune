use std::collections::BTreeSet;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entity::Entity;
use crate::registry::Component;
use crate::view::{Area, Button, camera, layout};
use crate::world::World;

/// UI の単位で表した、画面の短い辺の長さ。
pub const UI_SHORT_SIDE: f32 = 360.0;

/// ゲームで使えるキー。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Space,
    Enter,
    Escape,
    /// `'A'` から `'Z'` と、`'0'` から `'9'`。
    Char(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// この回に押した。
    Pressed,
    /// 押し続けている。
    Held,
    /// この回に離した。
    Released,
}

/// 指 1 本かマウス。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// 触れている間は変わらない番号。
    pub id: u64,
    pub phase: Phase,
    /// UI の単位で、画面の左下からの位置。
    pub position: Vec2,
    /// 押し始めた位置。
    pub start: Vec2,
}

/// ネイティブのプラグインとやり取りする 1 件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NativeMessage {
    pub plugin: String,
    pub payload: Value,
}

/// 1 回分の、機器の状態。
#[derive(Clone, Debug)]
pub struct Devices {
    /// UI の単位で表した画面の大きさ。
    pub size: Vec2,
    /// ノッチなどに隠れない範囲。
    pub safe: Area,
    pub held: BTreeSet<Key>,
    /// この回に押したキー。
    pub pressed: BTreeSet<Key>,
    /// 触れた順に並ぶ。
    pub pointers: Vec<Pointer>,
    /// ネイティブのプラグインから届いたもの。
    pub native: Vec<NativeMessage>,
}

impl Devices {
    /// 何も操作していない状態。`size` は縦横の比だけを使う。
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

    /// `path` のボタンの中央を押して離した状態。テストで使う。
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

/// `Game::input` に渡す、画面と機器の状態。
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

    /// 最初に触れた指かマウス。
    pub fn pointer(&self) -> Option<Pointer> {
        self.devices.pointers.first().copied()
    }

    /// 押して離したボタンに `T` が付いていれば返す。`T` が、何のボタンかを表すメッセージになる。
    pub fn clicked<T: Component>(&self) -> Option<&'a T> {
        self.released().find_map(|pointer| {
            let button = self.button_at(pointer.position)?;
            let same = self.button_at(pointer.start) == Some(button);
            self.world.get::<T>(button).filter(|_| same)
        })
    }

    /// 指が乗っているボタンのうち、`T` が付いたもの。押し続けて使うボタンに使う。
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

    /// この位置にある一番手前のボタン。使えないボタンは返さない。
    pub fn button_at(&self, position: Vec2) -> Option<Entity> {
        layout(self.world, self.devices.safe)
            .into_iter()
            .rev()
            .filter(|(_, area)| area.contains(position))
            .find_map(|(entity, _)| Some((entity, self.world.get::<Button>(entity)?)))
            .filter(|(_, button)| button.enabled)
            .map(|(entity, _)| entity)
    }

    /// ボタンの外で指を払った向き。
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

    /// 指かマウスの下にある、XY 平面（Z = 0）の上の点。ボタンから触れ始めた指は除く。
    pub fn pointer_on_plane(&self) -> Option<Vec2> {
        let mut pointers = self.devices.pointers.iter();
        let pointer = pointers.find(|pointer| self.button_at(pointer.start).is_none())?;
        let (origin, direction) = pointer_ray(self.world, self.devices.size, pointer.position)?;
        let distance = -origin.z / direction.z;
        distance.is_finite().then(|| (origin + direction * distance).truncate())
    }
}

/// 画面の点から世界に伸ばした線の、始まりと向き。
pub fn pointer_ray(world: &World, size: Vec2, position: Vec2) -> Option<(Vec3, Vec3)> {
    let (_, matrix) = camera(world, size)?;
    let inverse = matrix.inverse();
    let point = position / size * 2.0 - 1.0;
    let near = inverse.project_point3(point.extend(0.0));
    let far = inverse.project_point3(point.extend(1.0));
    Some((near, (far - near).normalize_or_zero()))
}
