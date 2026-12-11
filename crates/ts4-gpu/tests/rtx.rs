//! The context opens the NVIDIA RTX and a compute shader runs on it.
#[test]
fn opens_rtx_and_runs_compute() {
    let gpu = ts4_gpu::Gpu::new().expect("RTX");
    assert!(gpu.adapter_name.contains("NVIDIA"), "{}", gpu.adapter_name);
    let buf = gpu.storage_buffer("x", &[1.0f32, 2.0, 3.0, 4.0]);
    let m = gpu.shader("double", "@group(0) @binding(0) var<storage, read_write> x: array<f32>;
@compute @workgroup_size(4) fn main(@builtin(global_invocation_id) i: vec3<u32>) { x[i.x] = x[i.x] * 2.0; }");
    gpu.dispatch(&m, "main", &[buf.as_entire_binding()], (1, 1, 1));
    let out: Vec<f32> = gpu.read_buffer(&buf).unwrap();
    assert_eq!(out, vec![2.0, 4.0, 6.0, 8.0]);
}
