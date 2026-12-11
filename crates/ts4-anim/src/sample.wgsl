struct Key {
    value: vec4<f32>,
    clock: vec4<f32>,
}
struct Tile {
    first_key: u32,
    keys: u32,
    frame: u32,
    output: u32,
    frames: u32,
    rotation: u32,
    fps: f32,
    pad: u32,
}
@group(0) @binding(0) var<storage, read> keys: array<Key>;
@group(0) @binding(1) var<storage, read> tiles: array<Tile>;
@group(0) @binding(2) var<storage, read_write> samples: array<vec4<f32>>;

fn unit(q: vec4<f32>) -> vec4<f32> {
    let norm = dot(q,q);
    if norm < 1e-20 { return vec4<f32>(0,0,0,1); }
    return q * inverseSqrt(norm);
}

@compute @workgroup_size(64)
fn sample_tile(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let job = tiles[group.x];
    let frame = job.frame + lane;
    if frame >= job.frames { return; }
    let t = f32(frame) / job.fps;
    var lo = job.first_key;
    var hi = lo + job.keys - 1u;
    // Clamp outside the key range and find the two keys bracketing t.
    loop {
        if hi <= lo + 1u { break; }
        let mid = lo + (hi-lo)/2u;
        if keys[mid].clock.x <= t { lo = mid; } else { hi = mid; }
    }
    let a = keys[lo];
    let b = keys[hi];
    var weight = 0.0;
    if b.clock.x > a.clock.x {
        weight = clamp((t-a.clock.x)/(b.clock.x-a.clock.x),0.0,1.0);
    }
    var value = mix(a.value,b.value,weight);
    if job.rotation != 0u {
        let left = unit(a.value);
        let right = unit(b.value);
        let aligned = select(right,-right,dot(left,right)<0.0);
        let cosine = clamp(dot(left,aligned),0.0,1.0);
        if cosine < 0.9995 {
            let angle = acos(cosine);
            value = unit((sin((1.0-weight)*angle)*left + sin(weight*angle)*aligned)/sin(angle));
        } else {
            value = unit(mix(left,aligned,weight));
        }
    }
    samples[job.output + frame] = value;
}
