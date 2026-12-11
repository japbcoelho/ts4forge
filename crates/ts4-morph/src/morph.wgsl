// TS4SimRipper PreviewControl.cs: LoadDMapMorph, LoadBGEOMorph, LoadBONDMorph.
// The first five lanes match ts4_mesh::GpuVertex; tags are vertex attributes.
struct Vertex {
    position: vec4<f32>,
    normal: vec4<f32>,
    uv: vec4<f32>,
    weights: vec4<f32>,
    bones: vec4<u32>,
    // GEOM tag, DMAP eligibility, ID source (0 absent, 1 native, 2 copied), ID.
    tags: vec4<u32>,
}

struct Params {
    grid: vec4<u32>,     // Full-map width and height, cropped origin x and y.
    extents: vec4<u32>,  // Cropped width and height of shape and normal maps.
    factors: vec4<f32>,
}

struct Pixel {
    skin: vec4<f32>,
    robe: vec4<f32>,
}

struct Blend {
    key: vec4<u32>,
    position: vec4<f32>,
    normal: vec4<f32>,
}

struct Bone {
    position: mat4x4<f32>,
    normal: mat4x4<f32>,
}

@group(0) @binding(0) var<storage, read_write> vertices: array<Vertex>;
@group(0) @binding(1) var<uniform> params: Params;
@group(0) @binding(2) var<storage, read> shape_pixels: array<Pixel>;
@group(0) @binding(3) var<storage, read> normal_pixels: array<Pixel>;
@group(0) @binding(4) var<storage, read> blends: array<Blend>;
@group(0) @binding(5) var<storage, read> palette: array<Bone>;

fn unit(v: vec3<f32>) -> vec3<f32> {
    let len2 = dot(v, v);
    if len2 > 0.0 { return v * inverseSqrt(len2); }
    return v;
}

fn sample_delta(pixel: Pixel, robe: f32, mirror: f32) -> vec3<f32> {
    return mix(pixel.skin.xyz, pixel.robe.xyz, robe) * vec3<f32>(mirror, 1., 1.);
}

@compute @workgroup_size(64)
fn dmap(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = id.x + id.y * groups.x * 64u;
    if i >= arrayLength(&vertices) { return; }
    let v = vertices[i];
    if v.tags.y == 0u { return; }
    let tag = v.tags.x;
    let weight = params.factors.x * min(f32((tag >> 8u) & 255u) / 64., 1.);
    if weight == 0. { return; }

    let x = i32(abs(f32(params.grid.x) * v.uv.z) - f32(params.grid.z) - 0.5);
    var y = i32(f32(params.grid.y) * v.uv.w - f32(params.grid.w) - 0.5);
    // Preserve PreviewControl's bottom-edge overlap and truncation toward zero.
    if y >= i32(params.extents.y) { y = i32(f32(params.extents.y - 1u) - 0.5); }
    if x < 0 || y < 0 || u32(x) >= params.extents.x { return; }

    let robe = f32(tag & 63u) / 63.;
    // position.w stores the side at batch entry and survives earlier morphs.
    let shape = sample_delta(shape_pixels[u32(y) * params.extents.x + u32(x)], robe, v.position.w);
    if all(shape == vec3<f32>(0.)) { return; }
    vertices[i].position = vec4<f32>(v.position.xyz - weight * shape, v.position.w);
    if u32(x) < params.extents.z && u32(y) < params.extents.w {
        // Both maps use the shape's crop-relative lookup in LoadDMapMorph.
        let n = sample_delta(normal_pixels[u32(y) * params.extents.z + u32(x)], robe, v.position.w);
        vertices[i].normal = vec4<f32>(unit(v.normal.xyz - weight * n), v.normal.w);
    }
}

@compute @workgroup_size(64)
fn bgeo(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = id.x + id.y * groups.x * 64u;
    if i >= arrayLength(&vertices) { return; }
    let v = vertices[i];
    if v.tags.z == 0u { return; }
    var low = 0u;
    var high = arrayLength(&blends);
    loop {
        if low >= high { break; }
        let mid = low + (high - low) / 2u;
        if blends[mid].key.x < v.tags.w { low = mid + 1u; }
        else { high = mid; }
    }
    if low == arrayLength(&blends) { return; }
    let delta = blends[low];
    if delta.key.x != v.tags.w { return; }
    var weight = params.factors.x;
    if v.tags.z == 2u { weight *= f32((v.tags.x >> 16u) & 63u) / 63.; }
    vertices[i].position = vec4<f32>(v.position.xyz + weight * delta.position.xyz, v.position.w);
    vertices[i].normal = vec4<f32>(v.normal.xyz + weight * delta.normal.xyz, v.normal.w);
}

@compute @workgroup_size(64)
fn bond(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = id.x + id.y * groups.x * 64u;
    if i >= arrayLength(&vertices) { return; }
    let v = vertices[i];
    var p = v.position.xyz;
    var n = v.normal.xyz;
    var affected = false;
    for (var j = 0u; j < 4u; j++) {
        let index = v.bones[j];
        if index == 0u || v.weights[j] == 0. { continue; }
        let bone = palette[index];
        // The otherwise-unused homogeneous normal component flags active bones.
        if bone.normal[3].w == 0. { continue; }
        p += v.weights[j] * ((bone.position * vec4<f32>(v.position.xyz, 1.)).xyz - v.position.xyz);
        n += v.weights[j] * ((bone.normal * vec4<f32>(v.normal.xyz, 0.)).xyz - v.normal.xyz);
        affected = true;
    }
    if affected {
        vertices[i].position = vec4<f32>(p, v.position.w);
        vertices[i].normal = vec4<f32>(unit(n), v.normal.w);
    }
}
