use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use engine::glam::{Mat4, Vec2, Vec3, Vec4, camera};
use engine::view::{
    Area, Camera, Mesh, MeshShape, Model, Sprite, Sun, Text, UiRect, layout, visible,
};
use engine::{AssetPath, Assets, Entity, World};
use wgpu::util::DeviceExt;

use crate::model::{self, Part, Vertex};
use crate::text::Fonts;

const SAMPLES: u32 = 4;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SHADOW_SIZE: u32 = 2048;
/// Maximum radius of the area that gets shadows, in meters.
const SHADOW_RANGE: f32 = 60.0;
/// Number of draws before an unused text image is discarded.
const TEXT_LIFETIME: u64 = 120;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_projection: Mat4,
    light_projection: Mat4,
    sun: Vec4,
    light: Vec4,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    matrix: Mat4,
    color: [f32; 4],
}

/// Things overlaid on the world. Positions are in UI units.
pub(crate) enum Overlay {
    Box { area: Area, color: [f32; 4] },
    Label { area: Area, text: String, size: f32 },
}

/// What is needed to draw one frame.
pub(crate) struct Scene<'a> {
    pub world: &'a World,
    pub assets: &'a Assets,
    /// The screen size and the unobstructed area, in UI units.
    pub size: Vec2,
    pub safe: Area,
    /// The buttons being pressed.
    pub pressed: &'a [Entity],
    pub overlays: &'a [Overlay],
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum MeshKey {
    Box,
    Sphere,
    Cylinder,
    File(String),
}

struct GpuPart {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    color: [f32; 4],
    image: wgpu::BindGroup,
}

struct GpuMesh {
    parts: Vec<GpuPart>,
    /// Center and radius.
    bounds: (Vec3, f32),
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TextKey {
    text: String,
    font: Option<String>,
    size: u32,
    wrap: Option<u32>,
}

struct GpuText {
    image: wgpu::BindGroup,
    size: Vec2,
    used: u64,
}

struct Quad {
    image: ImageKey,
    instance: Instance,
}

#[derive(Clone)]
enum ImageKey {
    White,
    File(String),
    Text(TextKey),
}

struct Targets {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

pub(crate) struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    mesh_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    quad_pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    shadow_group: wgpu::BindGroup,
    image_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::BindGroup,
    targets: Option<Targets>,
    images: BTreeMap<String, Option<wgpu::BindGroup>>,
    meshes: BTreeMap<MeshKey, Option<GpuMesh>>,
    fonts: Fonts,
    texts: BTreeMap<TextKey, GpuText>,
    frame: u64,
    warnings: BTreeSet<String>,
}

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding, kind| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(kind),
            count: None,
        };
        let bind_layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let globals_layout = bind_layout(
            "globals",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        );
        let image_layout = bind_layout(
            "image",
            &[
                texture(0, wgpu::TextureSampleType::Float { filterable: true }),
                sampler_entry(1, wgpu::SamplerBindingType::Filtering),
            ],
        );
        let shadow_layout = bind_layout(
            "shadow",
            &[
                texture(0, wgpu::TextureSampleType::Depth),
                sampler_entry(1, wgpu::SamplerBindingType::Comparison),
            ],
        );
        let vertex_attributes =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
        let mesh_instance = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
        ];
        let quad_instance = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
        ];
        let instance_layout = |attributes| wgpu::VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes,
        };
        let mesh_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertex_attributes,
            }),
            Some(instance_layout(&mesh_instance)),
        ];
        let encode = [("ENCODE", f64::from(u8::from(!format.is_srgb())))];
        let pipeline = |label: &str,
                        layouts: &[Option<&wgpu::BindGroupLayout>],
                        vertex: &str,
                        fragment: Option<&str>,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        strip: bool,
                        write_depth: bool| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            let shadow = fragment.is_none();
            let color_targets = [Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write_depth),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: if shadow {
                        wgpu::DepthBiasState { constant: 2, slope_scale: 2.5, clamp: 0.0 }
                    } else {
                        Default::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: if shadow { 1 } else { SAMPLES },
                    ..Default::default()
                },
                fragment: fragment.map(|entry| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &encode,
                        ..Default::default()
                    },
                    targets: &color_targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let mesh_pipeline = pipeline(
            "mesh",
            &[Some(&globals_layout), Some(&image_layout), Some(&shadow_layout)],
            "mesh_vertex",
            Some("mesh_fragment"),
            &mesh_buffers,
            false,
            true,
        );
        let shadow_pipeline = pipeline(
            "shadow",
            &[Some(&globals_layout)],
            "shadow_vertex",
            None,
            &mesh_buffers,
            false,
            true,
        );
        let quad_pipeline = pipeline(
            "quad",
            &[Some(&globals_layout), Some(&image_layout)],
            "quad_vertex",
            Some("quad_fragment"),
            &[Some(instance_layout(&quad_instance))],
            true,
            false,
        );

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        let shadow_view = target(
            &device,
            [SHADOW_SIZE; 2],
            DEPTH,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow"),
            layout: &shadow_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let white = upload(&device, &queue, &image_layout, &sampler, 1, 1, &[255; 4]);
        Self {
            mesh_pipeline,
            shadow_pipeline,
            quad_pipeline,
            format,
            globals,
            globals_group,
            shadow_view,
            shadow_group,
            image_layout,
            sampler,
            white,
            targets: None,
            images: BTreeMap::new(),
            meshes: BTreeMap::new(),
            fonts: Fonts::new(),
            texts: BTreeMap::new(),
            frame: 0,
            warnings: BTreeSet::new(),
            device,
            queue,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Problems found so far.
    pub fn warnings(&self) -> &BTreeSet<String> {
        &self.warnings
    }

    /// `pixels` is the size in pixels.
    pub fn draw(&mut self, scene: &Scene, view: &wgpu::TextureView, pixels: [u32; 2]) {
        self.frame += 1;
        let camera = engine::view::camera(scene.world, scene.size);
        if camera.is_none() {
            self.warnings.insert("there is no Camera, so only the UI was drawn".into());
        }
        let background =
            scene.world.query::<Camera>().next().map_or([0.0; 3], |(_, camera)| camera.background);
        let (eye, projection) = camera.unwrap_or((Vec3::ZERO, Mat4::IDENTITY));

        let mut meshes: BTreeMap<MeshKey, Vec<Instance>> = BTreeMap::new();
        let mut quads = Vec::new();
        if camera.is_some() {
            self.collect_meshes(scene, &mut meshes);
            quads = self.collect_world_quads(scene, &projection, pixels);
        }
        self.collect_ui(scene, pixels, &mut quads);

        let globals = self.globals(scene.world, eye, projection, &meshes);
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        let mut mesh_instances = Vec::new();
        let mut mesh_draws: Vec<(&GpuPart, Range<u32>)> = Vec::new();
        for (key, instances) in &meshes {
            let Some(Some(mesh)) = self.meshes.get(key) else { continue };
            for part in &mesh.parts {
                let start = mesh_instances.len() as u32;
                mesh_instances.extend(instances.iter().map(|instance| Instance {
                    matrix: instance.matrix,
                    color: std::array::from_fn(|i| instance.color[i] * part.color[i]),
                }));
                mesh_draws.push((part, start..mesh_instances.len() as u32));
            }
        }
        let quad_instances: Vec<Instance> = quads.iter().map(|quad| quad.instance).collect();
        let mesh_buffer = self.instance_buffer(&mesh_instances);
        let quad_buffer = self.instance_buffer(&quad_instances);

        if self.targets.as_ref().is_none_or(|targets| targets.size != pixels) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
            self.targets = Some(Targets {
                size: pixels,
                color: target(&self.device, pixels, self.format, SAMPLES, usage),
                depth: target(&self.device, pixels, DEPTH, SAMPLES, usage),
            });
        }
        let Some(targets) = &self.targets else { return };
        let depth = |view| {
            Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            })
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                depth_stencil_attachment: depth(&self.shadow_view),
                ..Default::default()
            });
            if globals.sun.w > 0.0 {
                pass.set_pipeline(&self.shadow_pipeline);
                pass.set_bind_group(0, &self.globals_group, &[]);
                draw_meshes(&mut pass, &mesh_draws, &mesh_buffer, false);
            }
        }
        {
            let srgb = self.format.is_srgb();
            let [r, g, b] =
                background.map(|value| f64::from(if srgb { to_linear(value) } else { value }));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.color,
                    depth_slice: None,
                    resolve_target: Some(view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: depth(&targets.depth),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_pipeline(&self.mesh_pipeline);
            pass.set_bind_group(2, &self.shadow_group, &[]);
            draw_meshes(&mut pass, &mesh_draws, &mesh_buffer, true);

            pass.set_pipeline(&self.quad_pipeline);
            pass.set_vertex_buffer(0, quad_buffer.slice(..));
            for (index, quad) in quads.iter().enumerate() {
                let image = match &quad.image {
                    ImageKey::White => Some(&self.white),
                    ImageKey::File(path) => self.images.get(path).and_then(Option::as_ref),
                    ImageKey::Text(key) => self.texts.get(key).map(|text| &text.image),
                };
                pass.set_bind_group(1, image.unwrap_or(&self.white), &[]);
                pass.draw(0..4, index as u32..index as u32 + 1);
            }
        }
        self.queue.submit([encoder.finish()]);
        let frame = self.frame;
        self.texts.retain(|_, text| frame - text.used < TEXT_LIFETIME);
    }

    fn collect_meshes(&mut self, scene: &Scene, out: &mut BTreeMap<MeshKey, Vec<Instance>>) {
        let world = scene.world;
        let shapes = world.query::<Mesh>().map(|(entity, mesh)| {
            let key = match mesh.shape {
                MeshShape::Box => MeshKey::Box,
                MeshShape::Sphere => MeshKey::Sphere,
                MeshShape::Cylinder => MeshKey::Cylinder,
            };
            (entity, key, Vec3::from(mesh.size), mesh.color)
        });
        let models = world.query::<Model>().map(|(entity, model)| {
            (entity, MeshKey::File(model.file.as_str().into()), Vec3::ONE, model.color)
        });
        let visible: BTreeSet<Entity> = visible(world).into_iter().collect();
        let all = shapes.chain(models).filter(|(entity, ..)| visible.contains(entity));
        for (entity, key, size, color) in all {
            self.load_mesh(scene.assets, &key);
            let matrix = world.world_matrix(entity).unwrap_or_default() * Mat4::from_scale(size);
            out.entry(key).or_default().push(Instance { matrix, color: linear(color) });
        }
    }

    /// Sorts from back to front. At equal depth, whatever is written later comes in front.
    fn collect_world_quads(
        &mut self,
        scene: &Scene,
        projection: &Mat4,
        pixels: [u32; 2],
    ) -> Vec<Quad> {
        let world = scene.world;
        let mut quads = Vec::new();
        for entity in visible(world) {
            if in_ui(world, entity) {
                continue;
            }
            let matrix = world.world_matrix(entity).unwrap_or_default();
            let clip = *projection * matrix;
            let depth = (clip.w_axis.z / clip.w_axis.w).clamp(-1.0, 2.0);
            if let Some(sprite) = world.get::<Sprite>(entity) {
                let matrix = clip * Mat4::from_scale(Vec2::from(sprite.size).extend(1.0));
                quads.push((depth, self.sprite(scene.assets, sprite, matrix)));
            }
            if let Some(text) = world.get::<Text>(entity) {
                let top = clip.project_point3(Vec3::Y * text.size);
                let bottom = clip.project_point3(Vec3::ZERO);
                let height =
                    (top - bottom).truncate() * Vec2::new(pixels[0] as f32, pixels[1] as f32);
                if text.size > 0.0 && height.is_finite() && clip.w_axis.w > 0.0 {
                    let size = (height.length() / 2.0).clamp(8.0, 256.0);
                    let quad = self.text(scene.assets, text, size, None, |size_in_pixels| {
                        clip * Mat4::from_scale(
                            (size_in_pixels * text.size / size.ceil()).extend(1.0),
                        )
                    });
                    quads.extend(quad.map(|quad| (depth, quad)));
                }
            }
        }
        quads.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        quads.into_iter().map(|(_, quad)| quad).collect()
    }

    fn collect_ui(&mut self, scene: &Scene, pixels: [u32; 2], quads: &mut Vec<Quad>) {
        let world = scene.world;
        let density = pixels[0] as f32 / scene.size.x;
        let place = |center: Vec2, size: Vec2| {
            let center = center / scene.size * 2.0 - 1.0;
            Mat4::from_translation(center.extend(0.0))
                * Mat4::from_scale((size / scene.size * 2.0).extend(1.0))
        };
        for (entity, area) in layout(world, scene.safe) {
            let button = world.get::<engine::view::Button>(entity);
            let shade = match button {
                Some(button) if !button.enabled => [0.6, 0.6, 0.6, 0.5],
                Some(_) if scene.pressed.contains(&entity) => [0.7, 0.7, 0.7, 1.0],
                _ => [1.0; 4],
            };
            if let Some(sprite) = world.get::<Sprite>(entity) {
                let mut quad = self.sprite(scene.assets, sprite, place(area.center(), area.size()));
                quad.instance.color = std::array::from_fn(|i| quad.instance.color[i] * shade[i]);
                quads.push(quad);
            }
            if let Some(text) = world.get::<Text>(entity).filter(|text| text.size > 0.0) {
                let wrap = Some(area.size().x * density).filter(|width| *width >= 1.0);
                let size = (text.size * density).clamp(1.0, 512.0);
                quads.extend(self.text(scene.assets, text, size, wrap, |size| {
                    place(area.center(), size / density)
                }));
            }
        }
        for overlay in scene.overlays {
            match overlay {
                Overlay::Box { area, color } => quads.push(Quad {
                    image: ImageKey::White,
                    instance: Instance {
                        matrix: place(area.center(), area.size()),
                        color: linear(*color),
                    },
                }),
                Overlay::Label { area, text, size } => {
                    let text =
                        Text { text: text.clone(), size: *size, color: [1.0; 4], font: None };
                    let wrap = Some(area.size().x * density);
                    quads.extend(self.text(scene.assets, &text, size * density, wrap, |size| {
                        place(area.center(), size / density)
                    }));
                }
            }
        }
    }

    fn sprite(&mut self, assets: &Assets, sprite: &Sprite, matrix: Mat4) -> Quad {
        let image = match &sprite.image {
            Some(path) => {
                self.load_image(assets, path);
                ImageKey::File(path.as_str().into())
            }
            None => ImageKey::White,
        };
        Quad { image, instance: Instance { matrix, color: linear(sprite.color) } }
    }

    /// `size` is the text size and `wrap` is the width to wrap at, both in pixels.
    fn text(
        &mut self,
        assets: &Assets,
        text: &Text,
        size: f32,
        wrap: Option<f32>,
        matrix: impl Fn(Vec2) -> Mat4,
    ) -> Option<Quad> {
        if text.text.trim().is_empty() {
            return None;
        }
        let font = text.font.as_ref().map(AssetPath::as_str);
        if let Some(path) = font
            && let Err(error) = self.fonts.load(assets, path)
        {
            self.warnings.insert(format!("{path}: {error}"));
        }
        let key = TextKey {
            text: text.text.clone(),
            font: font.map(Into::into),
            size: size.ceil() as u32,
            wrap: wrap.map(|width| width.ceil() as u32),
        };
        if !self.texts.contains_key(&key) {
            let wrap = key.wrap.map(|width| width as f32);
            let picture = self.fonts.draw(&key.text, font, key.size as f32, wrap);
            let image = upload(
                &self.device,
                &self.queue,
                &self.image_layout,
                &self.sampler,
                picture.width,
                picture.height,
                &picture.pixels,
            );
            let size = Vec2::new(picture.width as f32, picture.height as f32);
            self.texts.insert(key.clone(), GpuText { image, size, used: 0 });
        }
        let cached = self.texts.get_mut(&key)?;
        cached.used = self.frame;
        let instance = Instance { matrix: matrix(cached.size), color: linear(text.color) };
        Some(Quad { image: ImageKey::Text(key), instance })
    }

    fn load_image(&mut self, assets: &Assets, path: &AssetPath) {
        if self.images.contains_key(path.as_str()) {
            return;
        }
        let image = assets
            .read(path.as_str())
            .map_err(|error| error.to_string())
            .and_then(|bytes| image::load_from_memory(&bytes).map_err(|error| error.to_string()));
        let group = match image {
            Ok(image) => {
                let image = image.into_rgba8();
                let (width, height) = image.dimensions();
                Some(self.upload_checked(path.as_str(), width, height, image.as_raw()))
            }
            Err(error) => {
                self.warnings.insert(format!("{}: {error}", path.as_str()));
                None
            }
        };
        self.images.insert(path.as_str().into(), group);
    }

    fn upload_checked(
        &mut self,
        path: &str,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> wgpu::BindGroup {
        let limit = self.device.limits().max_texture_dimension_2d;
        if width.max(height) > limit {
            self.warnings
                .insert(format!("{path}: a side of the image is longer than {limit} pixels"));
            return self.white.clone();
        }
        upload(&self.device, &self.queue, &self.image_layout, &self.sampler, width, height, pixels)
    }

    fn load_mesh(&mut self, assets: &Assets, key: &MeshKey) {
        if self.meshes.contains_key(key) {
            return;
        }
        let parts = match key {
            MeshKey::Box => Ok(vec![model::shape(MeshShape::Box)]),
            MeshKey::Sphere => Ok(vec![model::shape(MeshShape::Sphere)]),
            MeshKey::Cylinder => Ok(vec![model::shape(MeshShape::Cylinder)]),
            MeshKey::File(path) => assets
                .read(path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| model::load(&bytes))
                .map_err(|error| format!("{path}: {error}")),
        };
        let mesh = match parts {
            Ok(parts) => {
                let bounds = bounds(&parts);
                let parts = parts.into_iter().map(|part| self.upload_part(part)).collect();
                Some(GpuMesh { parts, bounds })
            }
            Err(error) => {
                self.warnings.insert(error);
                None
            }
        };
        self.meshes.insert(key.clone(), mesh);
    }

    fn upload_part(&mut self, part: Part) -> GpuPart {
        let image = match &part.image {
            Some((width, height, pixels)) => self.upload_checked("glTF", *width, *height, pixels),
            None => self.white.clone(),
        };
        let buffer = |contents: &[u8], usage| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh"),
                contents,
                usage,
            })
        };
        GpuPart {
            vertices: buffer(bytemuck::cast_slice(&part.vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer(bytemuck::cast_slice(&part.indices), wgpu::BufferUsages::INDEX),
            count: part.indices.len() as u32,
            color: part.color,
            image,
        }
    }

    fn instance_buffer(&self, instances: &[Instance]) -> wgpu::Buffer {
        let empty = [Instance::zeroed()];
        let instances = if instances.is_empty() { &empty } else { instances };
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("instances"),
            contents: bytemuck::cast_slice(instances),
            usage: wgpu::BufferUsages::VERTEX,
        })
    }

    /// Chooses the area seen from the light so that it contains every solid.
    fn globals(
        &self,
        world: &World,
        eye: Vec3,
        view_projection: Mat4,
        meshes: &BTreeMap<MeshKey, Vec<Instance>>,
    ) -> Globals {
        let sun = world.query::<Sun>().next();
        let toward_sun = sun
            .and_then(|(entity, _)| world.world_matrix(entity))
            .map_or(Vec3::new(0.3, 1.0, 0.5), |matrix| matrix.transform_vector3(Vec3::Z))
            .normalize_or(Vec3::Y);
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for (key, instances) in meshes {
            let Some(Some(mesh)) = self.meshes.get(key) else { continue };
            for instance in instances {
                let (center, radius) = mesh.bounds;
                let scale = instance.matrix.to_scale_rotation_translation().0.abs().max_element();
                let center = instance.matrix.transform_point3(center);
                low = low.min(center - radius * scale);
                high = high.max(center + radius * scale);
            }
        }
        let (mut center, mut radius) = ((low + high) / 2.0, (high - low).length() / 2.0);
        if !center.is_finite() {
            (center, radius) = (Vec3::ZERO, 1.0);
        }
        if radius > SHADOW_RANGE {
            (center, radius) = (eye, SHADOW_RANGE);
        }
        let radius = radius.max(0.01);
        let up = if toward_sun.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let light_view =
            camera::rh::view::look_at_mat4(center + toward_sun * radius * 2.0, center, up);
        let light_projection = camera::rh::proj::directx::orthographic(
            -radius,
            radius,
            -radius,
            radius,
            0.0,
            radius * 4.0,
        ) * light_view;
        let (color, ambient, shadow) =
            sun.map_or(([1.0; 3], 0.4, false), |(_, sun)| (sun.color, sun.ambient, sun.shadow));
        let [r, g, b] = color.map(to_linear);
        Globals {
            view_projection,
            light_projection,
            sun: toward_sun.extend(if shadow { 1.0 } else { 0.0 }),
            light: Vec4::new(r, g, b, to_linear(ambient)),
        }
    }
}

fn draw_meshes(
    pass: &mut wgpu::RenderPass,
    draws: &[(&GpuPart, Range<u32>)],
    instances: &wgpu::Buffer,
    images: bool,
) {
    pass.set_vertex_buffer(1, instances.slice(..));
    for (part, range) in draws {
        if images {
            pass.set_bind_group(1, &part.image, &[]);
        }
        pass.set_vertex_buffer(0, part.vertices.slice(..));
        pass.set_index_buffer(part.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..part.count, 0, range.clone());
    }
}

fn bounds(parts: &[Part]) -> (Vec3, f32) {
    let positions = || parts.iter().flat_map(|part| &part.vertices).map(|v| Vec3::from(v.position));
    let low = positions().fold(Vec3::INFINITY, Vec3::min);
    let high = positions().fold(Vec3::NEG_INFINITY, Vec3::max);
    ((low + high) / 2.0, (high - low).length() / 2.0)
}

pub(crate) fn in_ui(world: &World, entity: Entity) -> bool {
    world.get::<UiRect>(entity).is_some()
}

fn target(
    device: &wgpu::Device,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    sample_count: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> wgpu::BindGroup {
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("image"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        pixels,
    );
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

fn to_linear(value: f32) -> f32 {
    if value <= 0.04045 { value / 12.92 } else { engine::libm::powf((value + 0.055) / 1.055, 2.4) }
}

fn linear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [to_linear(r), to_linear(g), to_linear(b), a]
}
