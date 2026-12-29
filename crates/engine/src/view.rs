//! 見た目と音のコンポーネント。中核は値を持つだけで、描画と再生は `app` が行う。

use glam::{Mat4, Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::assets::AssetPath;
use crate::registry::{Component, Registry};
use crate::world::World;

macro_rules! component {
    ($($name:ident),*) => {$(
        impl Component for $name {
            const NAME: &'static str = stringify!($name);
        }
    )*};
}

component!(Camera, Sprite, Mesh, Model, Sun, Text, UiRect, Button, Hidden, Music);

pub(crate) fn register(registry: &mut Registry) {
    registry
        .component::<Camera>()
        .component::<Sprite>()
        .component::<Mesh>()
        .component::<Model>()
        .component::<Sun>()
        .component::<Text>()
        .component::<UiRect>()
        .component::<Button>()
        .component::<Hidden>()
        .component::<Music>();
}

/// 赤、緑、青、不透明度。0 から 1 の sRGB の値。
pub type Color = [f32; 4];

fn white() -> Color {
    [1.0; 4]
}

fn one() -> f32 {
    1.0
}

fn dim() -> f32 {
    0.4
}

fn unit2() -> [f32; 2] {
    [1.0; 2]
}

fn unit3() -> [f32; 3] {
    [1.0; 3]
}

fn yes() -> bool {
    true
}

/// 映す場所と範囲。エンティティの -Z の向きを映す。複数あれば最初の 1 つを使う。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Camera {
    pub projection: Projection,
    /// 何もない場所の色。
    pub background: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    /// 遠近をつけない。画面の縦横比が違っても、この幅と高さの範囲は必ず映る。
    Orthographic { width: f32, height: f32 },
    /// 遠近をつける。`fov` は縦の視野角の度数。
    Perspective { fov: f32 },
}

/// 画像か、色を付けた長方形。`UiRect` と一緒に付けると、その範囲いっぱいに描く。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sprite {
    #[serde(default)]
    pub image: Option<AssetPath>,
    /// メートル単位の幅と高さ。`UiRect` があれば使わない。
    #[serde(default = "unit2")]
    pub size: [f32; 2],
    #[serde(default = "white")]
    pub color: Color,
}

/// 基本の立体。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mesh {
    pub shape: MeshShape,
    #[serde(default = "unit3")]
    pub size: [f32; 3],
    #[serde(default = "white")]
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MeshShape {
    /// `size` は各辺の長さ。
    Box,
    /// `size` は各方向の直径。
    Sphere,
    /// Y 方向に立てた円柱。`size` は X と Z が直径、Y が高さ。
    Cylinder,
}

/// glTF のモデル（`.glb`）。アニメーションには対応していない。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    pub file: AssetPath,
    /// モデルの色に掛ける色。
    #[serde(default = "white")]
    pub color: Color,
}

/// 平行光線。エンティティの -Z の向きに照らす。複数あれば最初の 1 つを使う。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sun {
    #[serde(default = "unit3")]
    pub color: [f32; 3],
    /// 光の当たらない面の明るさ。0 から 1。
    #[serde(default = "dim")]
    pub ambient: f32,
    #[serde(default = "yes")]
    pub shadow: bool,
}

/// 文字。`UiRect` と一緒に付けると、その範囲に UI の単位で描く。なければ世界にメートル単位で描く。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Text {
    pub text: String,
    pub size: f32,
    #[serde(default = "white")]
    pub color: Color,
    /// フォントのファイル。書かなければ、端末にあるフォントを使う。
    #[serde(default)]
    pub font: Option<AssetPath>,
}

/// UI の範囲。単位は画面の短い辺を 360 とする長さ。Y は上が正。
///
/// 中心は「親の左下 + 親の大きさ × anchor + offset」、大きさは「size + 親の大きさ × fill」。
/// 親は `UiRect` を持つ一番近い祖先で、なければ画面のうちノッチなどに隠れない範囲になる。
/// `transform` は使わない。後に書いたものほど手前に描く。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UiRect {
    pub anchor: [f32; 2],
    #[serde(default)]
    pub offset: [f32; 2],
    #[serde(default)]
    pub size: [f32; 2],
    #[serde(default)]
    pub fill: [f32; 2],
}

/// 押せる `UiRect`。押されたかどうかは `Game::input` で `Frame::clicked` を使って調べる。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Button {
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// 付いている間、自分と子を描かない。中のボタンも押せない。物理には影響しない。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hidden {}

/// 繰り返し流す音楽。コンポーネントがある間だけ流れる。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Music {
    pub file: AssetPath,
    #[serde(default = "one")]
    pub volume: f32,
}

/// 画面上の長方形。左下が `min`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub min: Vec2,
    pub max: Vec2,
}

impl Area {
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    pub fn center(&self) -> Vec2 {
        (self.min + self.max) / 2.0
    }

    pub fn contains(&self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmplt(self.max).all()
    }
}

/// UI の範囲を、奥から手前の順に返す。
pub fn layout(world: &World, screen: Area) -> Vec<(crate::Entity, Area)> {
    fn visit(
        world: &World,
        entity: crate::Entity,
        parent: Area,
        out: &mut Vec<(crate::Entity, Area)>,
    ) {
        if world.get::<Hidden>(entity).is_some() {
            return;
        }
        let mut area = parent;
        if let Some(rect) = world.get::<UiRect>(entity) {
            let center =
                parent.min + parent.size() * Vec2::from(rect.anchor) + Vec2::from(rect.offset);
            let half = (Vec2::from(rect.size) + parent.size() * Vec2::from(rect.fill)) / 2.0;
            area = Area { min: center - half, max: center + half };
            out.push((entity, area));
        }
        for &child in world.children(entity) {
            visit(world, child, area, out);
        }
    }
    let mut out = Vec::new();
    for entity in world.entities().filter(|entity| world.parent(*entity).is_none()) {
        visit(world, entity, screen, &mut out);
    }
    out
}

/// 描くエンティティを、親から子の順に返す。
pub fn visible(world: &World) -> Vec<crate::Entity> {
    let mut stack: Vec<_> =
        world.entities().filter(|entity| world.parent(*entity).is_none()).collect();
    stack.reverse();
    let mut out = Vec::new();
    while let Some(entity) = stack.pop() {
        if world.get::<Hidden>(entity).is_none() {
            out.push(entity);
            stack.extend(world.children(entity).iter().rev());
        }
    }
    out
}

/// 使うカメラの位置と、世界の座標から画面の座標（中央が 0、右上が 1）への変換。
pub fn camera(world: &World, size: Vec2) -> Option<(Vec3, Mat4)> {
    let (entity, camera) = world.query::<Camera>().next()?;
    let matrix = world.world_matrix(entity)?;
    let aspect = size.x / size.y;
    let projection = match camera.projection {
        Projection::Orthographic { width, height } => {
            let height = height.max(width / aspect);
            let half = Vec2::new(height * aspect, height) / 2.0;
            glam::camera::rh::proj::directx::orthographic(
                -half.x, half.x, -half.y, half.y, -1000.0, 1000.0,
            )
        }
        Projection::Perspective { fov } => {
            glam::camera::rh::proj::directx::perspective(fov.to_radians(), aspect, 0.1, 1000.0)
        }
    };
    // 拡大率は映り方に影響させない。
    let (_, rotation, position) = matrix.to_scale_rotation_translation();
    let view = Mat4::from_rotation_translation(rotation, position).inverse();
    Some((position, projection * view))
}
