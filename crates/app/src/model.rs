use bytemuck::{Pod, Zeroable};
use engine::glam::{Mat3, Mat4, Vec3};
use engine::view::MeshShape;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// A group of triangles that share an image.
pub(crate) struct Part {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub color: [f32; 4],
    /// Width, height and RGBA.
    pub image: Option<(u32, u32, Vec<u8>)>,
}

/// Solids of size 1.
pub(crate) fn shape(shape: MeshShape) -> Part {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    match shape {
        MeshShape::Box => {
            for axis in 0..3 {
                for sign in [-1.0, 1.0] {
                    let mut normal = Vec3::ZERO;
                    normal[axis] = sign;
                    let mut side = Vec3::ZERO;
                    side[(axis + 1) % 3] = 1.0;
                    let up = normal.cross(side);
                    let first = vertices.len() as u32;
                    for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                        let position =
                            (normal + side * (u * 2.0 - 1.0) + up * (v * 2.0 - 1.0)) / 2.0;
                        vertices.push(Vertex {
                            position: position.into(),
                            normal: normal.into(),
                            uv: [u, 1.0 - v],
                        });
                    }
                    indices.extend([0, 1, 2, 2, 1, 3].map(|index| first + index));
                }
            }
        }
        MeshShape::Cylinder => {
            let sides = 32u32;
            let around = |side: u32| {
                let turn = side as f32 / sides as f32;
                let (sin, cos) = engine::libm::sincosf(turn * std::f32::consts::TAU);
                (turn, Vec3::new(cos, 0.0, sin))
            };
            for side in 0..=sides {
                let (turn, normal) = around(side);
                for (y, v) in [(0.5, 0.0), (-0.5, 1.0)] {
                    let position = (normal / 2.0 + Vec3::Y * y).into();
                    vertices.push(Vertex { position, normal: normal.into(), uv: [turn, v] });
                }
            }
            for side in 0..sides {
                let a = side * 2;
                indices.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
            }
            for normal in [Vec3::Y, Vec3::NEG_Y] {
                let first = vertices.len() as u32;
                for side in 0..sides {
                    let (_, out) = around(side);
                    vertices.push(Vertex {
                        position: ((out + normal) / 2.0).into(),
                        normal: normal.into(),
                        uv: [out.x / 2.0 + 0.5, out.z / 2.0 + 0.5],
                    });
                }
                indices.extend((2..sides).flat_map(|side| [first, first + side - 1, first + side]));
            }
        }
        MeshShape::Sphere => {
            let (rings, sides) = (16u32, 32u32);
            for ring in 0..=rings {
                for side in 0..=sides {
                    let (u, v) = (side as f32 / sides as f32, ring as f32 / rings as f32);
                    let (sin, cos) = engine::libm::sincosf(u * std::f32::consts::TAU);
                    let (radius, height) = engine::libm::sincosf(v * std::f32::consts::PI);
                    let normal = Vec3::new(cos * radius, height, sin * radius);
                    vertices.push(Vertex {
                        position: (normal / 2.0).into(),
                        normal: normal.into(),
                        uv: [u, v],
                    });
                }
            }
            for ring in 0..rings {
                for side in 0..sides {
                    let a = ring * (sides + 1) + side;
                    let b = a + sides + 1;
                    indices.extend([a, a + 1, b, b, a + 1, b + 1]);
                }
            }
        }
    }
    Part { vertices, indices, color: [1.0; 4], image: None }
}

/// Reads the default scene of a glTF file, merged into a single coordinate system.
pub(crate) fn load(bytes: &[u8]) -> Result<Vec<Part>, String> {
    let (document, buffers, images) = gltf::import_slice(bytes).map_err(|e| e.to_string())?;
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .ok_or("the model has no scene")?;
    let mut parts = Vec::new();
    let mut stack: Vec<_> = scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    while let Some((node, parent)) = stack.pop() {
        let matrix = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|child| (child, matrix)));
        for primitive in node.mesh().iter().flat_map(|mesh| mesh.primitives()) {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                return Err("only triangle meshes are supported".into());
            }
            parts.push(read_part(&primitive, &matrix, &buffers, &images)?);
        }
    }
    if parts.is_empty() { Err("the model has no mesh".into()) } else { Ok(parts) }
}

fn read_part(
    primitive: &gltf::Primitive,
    matrix: &Mat4,
    buffers: &[gltf::buffer::Data],
    images: &[gltf::image::Data],
) -> Result<Part, String> {
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(|data| &data.0[..]));
    let positions: Vec<Vec3> = reader
        .read_positions()
        .ok_or("the mesh has no vertex positions")?
        .map(Vec3::from)
        .collect();
    let indices: Vec<u32> = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None => (0..positions.len() as u32).collect(),
    };
    if !indices.len().is_multiple_of(3)
        || indices.iter().any(|&index| index as usize >= positions.len())
    {
        return Err("the triangle indices are invalid".into());
    }
    let normals: Vec<Vec3> = match reader.read_normals() {
        Some(normals) => normals.map(Vec3::from).collect(),
        None => computed_normals(&positions, &indices),
    };
    let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
        Some(uvs) => uvs.into_f32().collect(),
        None => vec![[0.0; 2]; positions.len()],
    };
    let normal_matrix = Mat3::from_mat4(*matrix).inverse().transpose();
    let vertices = positions
        .iter()
        .zip(normals)
        .zip(uvs)
        .map(|((position, normal), uv)| Vertex {
            position: matrix.transform_point3(*position).into(),
            normal: (normal_matrix * normal).normalize_or_zero().into(),
            uv,
        })
        .collect();
    let material = primitive.material().pbr_metallic_roughness();
    let image = match material.base_color_texture() {
        Some(texture) => {
            let image =
                images.get(texture.texture().source().index()).ok_or("the image does not exist")?;
            Some((image.width, image.height, to_rgba(image)?))
        }
        None => None,
    };
    Ok(Part { vertices, indices, color: material.base_color_factor(), image })
}

fn computed_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for triangle in indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|corner| positions[triangle[corner] as usize]);
        let normal = (b - a).cross(c - a);
        triangle.iter().for_each(|&index| normals[index as usize] += normal);
    }
    normals.into_iter().map(Vec3::normalize_or_zero).collect()
}

fn to_rgba(image: &gltf::image::Data) -> Result<Vec<u8>, String> {
    match image.format {
        gltf::image::Format::R8G8B8A8 => Ok(image.pixels.clone()),
        gltf::image::Format::R8G8B8 => {
            Ok(image.pixels.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect())
        }
        gltf::image::Format::R8 => Ok(image.pixels.iter().flat_map(|&p| [p, p, p, 255]).collect()),
        other => Err(format!("images in {other:?} format are not supported")),
    }
}
