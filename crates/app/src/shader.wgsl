struct Globals {
    view_projection: mat4x4f,
    light_projection: mat4x4f,
    // xyz is the direction the light comes from, and w is 1 if shadows are cast.
    sun: vec4f,
    // xyz is the color of the light, and w is the brightness of unlit faces.
    light: vec4f,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;
@group(2) @binding(0) var shadow_map: texture_depth_2d;
@group(2) @binding(1) var shadow_sampler: sampler_comparison;

// When the surface does not convert to sRGB (such as OpenGL ES on Android), convert here.
override ENCODE: bool = false;

fn output(color: vec4f) -> vec4f {
    let curve = 1.055 * pow(max(color.rgb, vec3f(0.0)), vec3f(1.0 / 2.4)) - 0.055;
    let encoded = select(curve, color.rgb * 12.92, color.rgb <= vec3f(0.0031308));
    return vec4f(select(color.rgb, encoded, ENCODE), color.a);
}

struct MeshIn {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) model0: vec4f,
    @location(4) model1: vec4f,
    @location(5) model2: vec4f,
    @location(6) model3: vec4f,
    @location(7) color: vec4f,
}

struct MeshOut {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) uv: vec2f,
    @location(2) color: vec4f,
    @location(3) light_position: vec3f,
}

fn model(in: MeshIn) -> mat4x4f {
    return mat4x4f(in.model0, in.model1, in.model2, in.model3);
}

@vertex
fn mesh_vertex(in: MeshIn) -> MeshOut {
    let matrix = model(in);
    let world = matrix * vec4f(in.position, 1.0);
    let a = matrix[0].xyz;
    let b = matrix[1].xyz;
    let c = matrix[2].xyz;
    // Keep normals perpendicular to the surface even when the scale differs per axis.
    let normals = mat3x3f(cross(b, c), cross(c, a), cross(a, b));
    let handed = sign(dot(a, cross(b, c)));
    var out: MeshOut;
    out.clip = globals.view_projection * world;
    out.normal = normals * in.normal * handed;
    out.uv = in.uv;
    out.color = in.color;
    // To avoid striping from self-shadowing, sample two shadow map texels away from the surface.
    let across = vec3f(globals.light_projection[0].x, globals.light_projection[1].x, globals.light_projection[2].x);
    let texel = 2.0 / (f32(textureDimensions(shadow_map).x) * length(across));
    let light = globals.light_projection * vec4f(world.xyz + normalize(out.normal) * texel * 2.0, 1.0);
    out.light_position = vec3f(light.xy * vec2f(0.5, -0.5) + 0.5, light.z);
    return out;
}

@fragment
fn mesh_fragment(in: MeshOut) -> @location(0) vec4f {
    let normal = normalize(in.normal);
    let facing = max(dot(normal, globals.sun.xyz), 0.0);
    var lit = 0.0;
    let texel = 1.0 / vec2f(textureDimensions(shadow_map));
    for (var x = -1; x <= 1; x++) {
        for (var y = -1; y <= 1; y++) {
            let at = in.light_position.xy + vec2f(f32(x), f32(y)) * texel;
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, at, in.light_position.z);
        }
    }
    let outside = any(in.light_position < vec3f(0.0)) || any(in.light_position > vec3f(1.0));
    let visible = select(mix(1.0, lit / 9.0, globals.sun.w), 1.0, outside);
    let base = textureSample(image, image_sampler, in.uv) * in.color;
    let ambient = globals.light.w;
    return output(vec4f(base.rgb * (ambient + globals.light.rgb * (1.0 - ambient) * facing * visible), base.a));
}

@vertex
fn shadow_vertex(in: MeshIn) -> @builtin(position) vec4f {
    return globals.light_projection * model(in) * vec4f(in.position, 1.0);
}

struct QuadIn {
    @builtin(vertex_index) index: u32,
    @location(0) clip0: vec4f,
    @location(1) clip1: vec4f,
    @location(2) clip2: vec4f,
    @location(3) clip3: vec4f,
    @location(4) color: vec4f,
}

struct QuadOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn quad_vertex(in: QuadIn) -> QuadOut {
    let corner = vec2f(f32(in.index & 1u), f32(in.index >> 1u));
    var out: QuadOut;
    out.clip = mat4x4f(in.clip0, in.clip1, in.clip2, in.clip3) * vec4f(corner - 0.5, 0.0, 1.0);
    out.uv = vec2f(corner.x, 1.0 - corner.y);
    out.color = in.color;
    return out;
}

@fragment
fn quad_fragment(in: QuadOut) -> @location(0) vec4f {
    return output(textureSample(image, image_sampler, in.uv) * in.color);
}
