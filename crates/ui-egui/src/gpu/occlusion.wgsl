// The first twelve fields of the surface pass's Globals, from the very same buffer.
struct Camera {
    right: vec4<f32>,
    up: vec4<f32>,
    back: vec4<f32>,
    aim: vec4<f32>,
    origin: vec4<f32>,
    ground: vec4<f32>,
    size: vec4<f32>,
    lens: vec4<f32>,
    display: vec4<f32>,
    low: vec4<f32>,
    high: vec4<f32>,
    sunlight: vec4<f32>,
}

struct Batch {
    middle: vec4<f32>,
    extent: vec4<f32>,
    // First copy, number of copies, opaque command slot, transparent command slot.
    copies: vec4<u32>,
    // First vertex, first transparent vertex, end.
    corners: vec4<u32>,
}

@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> tiles: array<f32>;
@group(0) @binding(2) var<uniform> camera: Camera;
@group(0) @binding(3) var<storage, read> batches: array<Batch>;
@group(0) @binding(4) var<storage, read> source: array<u32>;
@group(0) @binding(5) var<storage, read_write> kept: array<u32>;
@group(0) @binding(6) var<storage, read_write> commands: array<vec4<u32>>;
@group(0) @binding(7) var<storage, read_write> triangles: atomic<u32>;

// Reversed depth. Every pixel, including holes, must hide the copy. A partial
// edge tile repeats the last real pixel. No sampling from a previous camera.
@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(depth);
    let grid = (size + 7u) / 8u;
    if any(id.xy >= grid) { return; }
    var far = 1.0;
    for (var y = 0u; y < 8u; y++) {
        for (var x = 0u; x < 8u; x++) {
            let p = min(id.xy * 8u + vec2<u32>(x, y), size - 1u);
            far = min(far, textureLoad(depth, vec2<i32>(p), 0));
        }
    }
    tiles[id.y * grid.x + id.x] = far;
}

fn read3(i: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(vec3<u32>(source[i], source[i+1u], source[i+2u]));
}

// Project the local box, including nonuniform scales and
// reflections. Pad all axes for rounding both in placement and in projection.
fn visible(batch: Batch, i: u32, distant: ptr<function,bool>) -> bool {
    let at = read3(i);
    let x = read3(i + 3u);
    let y = read3(i + 6u);
    let z = read3(i + 9u);
    let c = batch.middle.xyz;
    let h = batch.extent.xyz;
    let d = at + x*c.x + y*c.y + z*c.z - camera.aim.xyz;
    let bounds = abs(at) + abs(camera.aim.xyz) + abs(x)*(abs(c.x)+h.x)
        + abs(y)*(abs(c.y)+h.y) + abs(z)*(abs(c.z)+h.z);
    let pad = 1.0 + 1e-4 * (bounds.x + bounds.y + bounds.z + abs(camera.lens.y));
    let basis = transpose(mat3x3<f32>(camera.right.xyz, camera.up.xyz, camera.back.xyz));
    let center = basis * d;
    let radius = abs(basis*x)*h.x + abs(basis*y)*h.y + abs(basis*z)*h.z + pad;
    let scale = vec2<f32>(camera.right.w, camera.up.w);
    let v = center.xy * vec2<f32>(1., -1.) * scale;
    let r = radius.xy * abs(scale);
    let size = camera.size.xy;
    var low = v - r;
    var high = v + r;
    var near = .5 + (center.z + radius.z) * camera.back.w;
    if camera.lens.x > 0. {
        // The extrema of x/w and y/w are at one of the two ends of the
        // depth interval. Never try to cull a box crossing the eye plane.
        let front = camera.lens.y - center.z - radius.z;
        if !(front > 0.) { return true; }
        let back = camera.lens.y - center.z + radius.z;
        low = min(low / front, low / back);
        high = max(high / front, high / back);
        near = camera.lens.z + camera.lens.w / front;
    }
    let lo = (low + 1.) * .5 * size - 1.;
    let hi = (high + 1.) * .5 * size + 1.;
    if any(hi < vec2<f32>(0.)) || any(lo >= size) { return false; }
    *distant = batch.middle.w > 0. && all(hi-lo <= vec2<f32>(camera.sunlight.w));
    near += 1e-5;
    if !(near >= 0. && near < 1.) { return true; }
    let a = vec2<u32>(clamp(lo, vec2<f32>(0.), size - 1.)) / 8u;
    let b = vec2<u32>(clamp(hi, vec2<f32>(0.), size - 1.)) / 8u;
    let n = b - a + 1u;
    if n.x * n.y > 512u { return true; }
    let stride = (u32(size.x) + 7u) / 8u;
    for (var row = a.y; row <= b.y; row++) {
        for (var col = a.x; col <= b.x; col++) {
            if tiles[row * stride + col] <= near { return true; }
        }
    }
    return false;
}

// A workgroup covers up to 32 copies of the same shape. A prefix popcount
// preserves input order, including coplanar owners and transparency ties.
var<workgroup> mask: atomic<u32>;
var<workgroup> close: atomic<u32>;
@compute @workgroup_size(32)
fn compact(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let batch = batches[group.x];
    let span = batch.copies;
    let input_offset = (span.x + lane) * 15u;
    let bit = 1u << lane;
    var distant = false;
    if lane < span.y && visible(batch, input_offset, &distant) {
        atomicOr(&mask, bit);
        if !distant { atomicOr(&close, bit); }
    }
    workgroupBarrier();
    let live = atomicLoad(&mask);
    if (live & bit) != 0u {
        let to = (span.x + countOneBits(live & (bit-1u))) * 15u;
        for (var k = 0u; k < 15u; k++) { kept[to+k] = source[input_offset+k]; }
    }
    if lane == 0u {
        let v = batch.corners;
        let count = countOneBits(live);
        if count > 0u && atomicLoad(&close) == 0u {
            let corners = u32(batch.middle.w);
            commands[span.z] = vec4<u32>(corners, count, v.w, span.x);
            atomicAdd(&triangles, (corners / 3u) * count);
            return;
        }
        if v.x < v.y { commands[span.z] = vec4<u32>(v.y-v.x, count, v.x, span.x); }
        if v.y < v.z { commands[span.w] = vec4<u32>(v.z-v.y, count, v.y, span.x); }
        atomicAdd(&triangles, ((v.z-v.x) / 3u) * count);
    }
}
