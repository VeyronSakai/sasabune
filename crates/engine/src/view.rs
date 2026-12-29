//! Visual and audio components. The core only holds the values; `app` does the rendering and
//! playback.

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

/// Red, green, blue and opacity. sRGB values from 0 to 1.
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

/// Where to view from and how much to show. Looks along the entity's -Z direction. If there are
/// several, the first one is used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Camera {
    pub projection: Projection,
    /// The color where there is nothing.
    pub background: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    /// No perspective. This width and height are always visible, whatever the aspect ratio of the
    /// screen.
    Orthographic { width: f32, height: f32 },
    /// With perspective. `fov` is the vertical field of view in degrees.
    Perspective { fov: f32 },
}

/// An image or a colored rectangle. When attached together with `UiRect`, it fills that area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sprite {
    #[serde(default)]
    pub image: Option<AssetPath>,
    /// Width and height in meters. Not used if there is a `UiRect`.
    #[serde(default = "unit2")]
    pub size: [f32; 2],
    #[serde(default = "white")]
    pub color: Color,
}

/// A basic solid.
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
    /// `size` is the length of each side.
    Box,
    /// `size` is the diameter along each axis.
    Sphere,
    /// A cylinder standing along Y. In `size`, X and Z are the diameters and Y is the height.
    Cylinder,
}

/// A glTF model (`.glb`). Animations are not supported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    pub file: AssetPath,
    /// The color multiplied with the model's color.
    #[serde(default = "white")]
    pub color: Color,
}

/// A directional light. Shines along the entity's -Z direction. If there are several, the first one
/// is used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sun {
    #[serde(default = "unit3")]
    pub color: [f32; 3],
    /// The brightness of unlit faces, from 0 to 1.
    #[serde(default = "dim")]
    pub ambient: f32,
    #[serde(default = "yes")]
    pub shadow: bool,
}

/// Text. When attached together with `UiRect`, it is drawn in that area in UI units. Otherwise it
/// is drawn in the world in meters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Text {
    pub text: String,
    pub size: f32,
    #[serde(default = "white")]
    pub color: Color,
    /// The font file. If omitted, a font on the device is used.
    #[serde(default)]
    pub font: Option<AssetPath>,
}

/// A UI area. Units are lengths where the shorter side of the screen is 360. Y is positive upwards.
///
/// The center is "parent's bottom left + parent's size × anchor + offset", and the size is "size +
/// parent's size × fill". The parent is the nearest ancestor with a `UiRect`, or if there is none,
/// the part of the screen not hidden by the notch and the like. `transform` is not used. Whatever
/// is written later is drawn in front.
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

/// A `UiRect` that can be pressed. Use `Frame::clicked` in `Game::input` to find out whether it was
/// pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Button {
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// While attached, the entity and its children are not drawn. Buttons inside cannot be pressed
/// either. Physics is not affected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hidden {}

/// Music that plays in a loop. It plays only while the component exists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Music {
    pub file: AssetPath,
    #[serde(default = "one")]
    pub volume: f32,
}

/// A rectangle on the screen. `min` is the bottom left.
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

/// Returns the UI areas in order from back to front.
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

/// Returns the entities to draw, parents before children.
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

/// The position of the camera to use, and the transform from world coordinates to screen
/// coordinates (0 at the center, 1 at the top right).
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
    // Do not let scale affect the view.
    let (_, rotation, position) = matrix.to_scale_rotation_translation();
    let view = Mat4::from_rotation_translation(rotation, position).inverse();
    Some((position, projection * view))
}
