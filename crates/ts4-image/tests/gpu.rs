use ts4_gpu::Gpu;
use ts4_image::{
    Rgba8Image,
    gpu::{BLEND_WGSL, COLORSHIFT_WGSL},
    ops::{self, Blend},
};

#[test]
fn rtx_blends_and_color_shift_match_cpu() {
    let gpu = Gpu::new().unwrap();
    let harness = r#"
@group(0) @binding(0) var<storage, read> inputs: array<u32>;
@group(0) @binding(1) var<storage, read_write> outputs: array<u32>;
@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let base = unpack4x8unorm(inputs[3u*i]);
    let src = unpack4x8unorm(inputs[3u*i+1u]);
    let mode = inputs[3u*i+2u];
    if mode < 6u {
        outputs[i] = pack4x8unorm(ts4_composite(base, src, mode, 0.75));
    } else {
        outputs[i] = pack4x8unorm(ts4_color_shift(src, vec2<u32>(0xf9331800u, 0x40002333u)));
    }
}
"#;
    let module = gpu.shader(
        "image reference",
        &[BLEND_WGSL, COLORSHIFT_WGSL, harness].join("\n"),
    );
    let mut input = Vec::new();
    let mut expected = Vec::new();
    let modes = [
        Blend::Normal,
        Blend::Multiply,
        Blend::Overlay,
        Blend::SoftLight,
        Blend::HardLight,
        Blend::Screen,
    ];
    for (dst, src) in [
        ([18, 196, 97, 220], [211, 37, 156, 135]),
        ([250, 26, 144, 0], [60, 96, 139, 255]),
        ([19, 153, 229, 74], [255, 143, 17, 0]),
    ] {
        for mode in 0..=6 {
            input.extend([u32::from_le_bytes(dst), u32::from_le_bytes(src), mode]);
            let mut base = Rgba8Image::new(1, 1, dst);
            let source = Rgba8Image::new(1, 1, src);
            if mode == 6 {
                base = source;
                ops::color_shift(&mut base, 0x4000_2333_f933_1800);
            } else {
                ops::composite(&mut base, &source, 0, 0, modes[mode as usize], 0.75);
            }
            expected.push(base.pixel(0, 0));
        }
    }
    let source = gpu.storage_buffer("inputs", &input);
    let output = gpu.storage_buffer("results", &vec![0u32; expected.len()]);
    gpu.dispatch(
        &module,
        "main",
        &[source.as_entire_binding(), output.as_entire_binding()],
        (expected.len() as u32, 1, 1),
    );
    let result = gpu.read_buffer::<u32>(&output).unwrap();
    for (i, (word, p)) in result.into_iter().zip(expected).enumerate() {
        let gpu = word.to_le_bytes();
        assert!(
            gpu.into_iter().zip(p).all(|(a, b)| a.abs_diff(b) <= 1),
            "sample {i}: GPU {gpu:?}, CPU {p:?}"
        );
    }
}
