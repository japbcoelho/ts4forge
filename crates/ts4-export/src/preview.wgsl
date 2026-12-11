// The RGBA8 material image is top-row first. Its UV convention matches GEOM.
@group(0) @binding(0) var<uniform> view_projection: mat4x4<f32>;
@group(1) @binding(0) var diffuse: texture_2d<f32>;
@group(1) @binding(1) var material_sampler: sampler;
@group(1) @binding(2) var<uniform> alpha_cutoff: f32;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>,
           @location(2) uv: vec2<f32>) -> VertexOutput {
    return VertexOutput(view_projection * vec4<f32>(position, 1.0), normal, uv);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(diffuse, material_sampler, input.uv);
    if color.a < alpha_cutoff { discard; }
    let light = normalize(vec3<f32>(-0.35, 0.55, 1.0));
    let normal = input.normal * inverseSqrt(max(dot(input.normal, input.normal), 1e-8));
    let lighting = 0.4 + 0.6 * max(dot(normal, light), 0.0);
    return vec4<f32>(color.rgb * lighting, 1.0);
}
