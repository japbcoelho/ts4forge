// Uniform cubic grid of reference vertices in Y-up metres.
@group(0) @binding(0) var<storage, read> queries: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> points: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> offsets: array<u32>;
@group(0) @binding(3) var<uniform> grid: array<vec4<f32>,2>;
@group(0) @binding(4) var<storage, read_write> distances: array<f32>;

@compute @workgroup_size(64)
fn nearest(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&queries) { return; }
    let q = queries[id.x].xyz;
    let origin = grid[0].xyz;
    let width = grid[0].w;
    let n = i32(grid[1].x);
    let last = vec3<i32>(n-1);
    let zero = vec3<i32>(0);
    let start = vec3<i32>(clamp(floor((q-origin)/width), vec3<f32>(0), vec3<f32>(last)));
    var best = 3.4e38;
    for (var ring=0; ring<n; ring++) {
        let lo = max(zero,start-vec3<i32>(ring));
        let hi = min(last,start+vec3<i32>(ring));
        for (var z=lo.z; z<=hi.z; z++) {
            for (var y=lo.y; y<=hi.y; y++) {
                for (var x=lo.x; x<=hi.x; x++) {
                    let delta = abs(vec3<i32>(x,y,z)-start);
                    if max(delta.x,max(delta.y,delta.z)) != ring {continue;}
                    let cell=u32(x+n*(y+n*z));
                    for (var j=offsets[cell]; j<offsets[cell+1u]; j++) {
                        let diff=points[j].xyz-q;
                        best=min(best,dot(diff,diff));
                    }
                }
            }
        }
        // Each unvisited point lies beyond at least one open face of this box.
        let far = vec3<f32>(3.4e38);
        let a = select(far, q-(origin+vec3<f32>(lo)*width),lo>zero);
        let b = select(far, origin+vec3<f32>(hi+vec3<i32>(1))*width-q,hi<last);
        let d = min(a,b);
        let bound = max(0.0,min(d.x,min(d.y,d.z)));
        if best==0.0 || sqrt(best)<bound {break;}
    }
    distances[id.x]=sqrt(best);
}
