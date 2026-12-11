// Straight-alpha "over": layer composited on top of base, in place (test helper for `compare --over`).
@group(0) @binding(0) var<storage,read_write> base:array<u32>;
@group(0) @binding(1) var<storage,read> layer:array<u32>;

fn unpack(p:u32)->vec4<f32> {
    return vec4<f32>(vec4<u32>(p,p>>8u,p>>16u,p>>24u)&vec4<u32>(255u))/255.0;
}

@compute @workgroup_size(64)
fn over(@builtin(global_invocation_id) id:vec3<u32>) {
    let i=id.x+id.y*65535u*64u;
    if i>=arrayLength(&base) {return;}
    let d=unpack(base[i]);
    let s=unpack(layer[i]);
    let a=s.a+d.a*(1.0-s.a);
    var rgb=vec3<f32>(0.0);
    if a>0.0 {rgb=(s.rgb*s.a+d.rgb*d.a*(1.0-s.a))/a;}
    let o=vec4<u32>(round(clamp(vec4<f32>(rgb,a),vec4<f32>(0.0),vec4<f32>(1.0))*255.0));
    base[i]=o.x|(o.y<<8u)|(o.z<<16u)|(o.w<<24u);
}
