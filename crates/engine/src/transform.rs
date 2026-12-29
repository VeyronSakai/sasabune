use glam::{EulerRot, Mat4, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Position, rotation and scale relative to the parent. Right-handed, with Y up and -Z forward; 1
/// unit is 1 meter. 2D is laid out on the XY plane, with larger Z drawn in front.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform {
    pub const IDENTITY: Self =
        Self { position: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE };

    pub fn to_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.position)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// The notation used in scene files. Rotation is in degrees, applied in the order Y, X, Z.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct TransformSource {
    position: [f32; 3],
    rotation: [f32; 3],
    scale: [f32; 3],
}

impl Default for TransformSource {
    fn default() -> Self {
        Self { position: [0.0; 3], rotation: [0.0; 3], scale: [1.0; 3] }
    }
}

impl TransformSource {
    /// Values that do not fit in an f32 are read as infinity, so reject them here.
    pub fn build(&self) -> Result<Transform, &'static str> {
        let values = [self.position, self.rotation, self.scale];
        if !values.iter().flatten().all(|value| value.is_finite()) {
            return Err("out of range for f32");
        }
        let [x, y, z] = self.rotation.map(f32::to_radians);
        Ok(Transform {
            position: self.position.into(),
            rotation: Quat::from_euler(EulerRot::YXZ, y, x, z),
            scale: self.scale.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn y_に_90_度回すと前が_x_の負の向きになる() {
        let source = TransformSource { rotation: [0.0, 90.0, 0.0], ..Default::default() };
        let front = source.build().unwrap().rotation * Vec3::NEG_Z;
        assert!(front.abs_diff_eq(Vec3::NEG_X, 1e-6), "{front}");
    }
}
