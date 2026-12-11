@group(0) @binding(0) var<storage,read> ours:array<u32>;
@group(0) @binding(1) var<storage,read> reference:array<u32>;
@group(0) @binding(2) var<storage,read_write> sums:array<vec4<u32>>;

@compute @workgroup_size(64)
fn difference(@builtin(global_invocation_id) id:vec3<u32>) {
    if id.x>=arrayLength(&sums) {return;}
    let shifts=vec4<u32>(0,8,16,24);
    var total=vec4<u32>(0);
    let start=id.x*128u;
    for (var i=start;i<min(start+128u,arrayLength(&ours));i++) {
        let a=(vec4<u32>(ours[i])>>shifts)&vec4<u32>(255);
        let b=(vec4<u32>(reference[i])>>shifts)&vec4<u32>(255);
        total+=max(a,b)-min(a,b);
    }
    sums[id.x]=total;
}
