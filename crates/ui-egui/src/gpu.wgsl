// The 3D view on the graphics card: the passes that make the picture the processor's rasterizer makes (core `view3d.rs`).
//   1. vs_scene / fs_scene: the opaque surfaces into a colour target (shaded and textured) and an id target (the plane a pixel
//      shows and its element), with their depth; then vs_instanced / fs_scene, each shape's copies, placed. Under a section box,
//      fs_scene_cut, which keeps only what lies in it. Then vs_dot / fs_dot, a scan's points, in the same targets and depth.
//   2. vs_scene and vs_instanced_clear / fs_clear: the surfaces seen through, the nearest of them where it is nearer than anything opaque, into a
//      colour target and an element target of their own (only when the view sees through something).
//   3. vs_full / fs_post: an edge wherever the opaque plane changes between a pixel and the one to its right or below it, and
//      across a surface only two pixels across (`sliver`) (where
//      the view shows its edges) and a silhouette as wide as the view says, else the shaded colour (in ambient shadow where the
//      view shows them, read off the opaque depth round the pixel; tinted halfway where selected), else the ground; and over it
//      what is seen through, blended.
//   4. vs_line / fs_line: each level's plane and name as lines, where nothing opaque nearer hides them.
//   5. vs_full / fs_marks: the work plane and its patch (core `PlaneMark`), each pixel's ray met with the plane, blended over
//      the picture where nothing opaque is nearer, as the processor's `Image::draw_marks` lays them.
//   A scan's index's nodes are drawn in pass 1 too, by vs_node / fs_dot: each node's points as 16-bit places in its box.
//   On a card with 64-bit atomics, both kinds of points are drawn instead by a compute pass after pass 1 (gpu/points.wgsl, compiled
//   after this file), into the same targets.
//   Eye-dome lighting darkens a point's pixel in pass 3 by how far it lies behind its neighbours (`dome`); in a parallel view
//   cs_near first finds the nearest depth in the picture, which the distances are taken from.
//   In wireframe, passes 1 and 2 have nothing to draw and pass 3 only paper, and vs_wire / fs_wire draw every edge over it; then
//   vs_wire_tinted / fs_wire, those tinted, over the rest.
// Lengths are mm. A colour is 0 to 255 in each channel, as the processor keeps it, and is divided down only on its way out.

struct Globals {
    // xyz: the picture's right, up and toward the camera (unit). w: how far a mm goes in clip space across and up (at a mm in
    // front of the eye, in perspective), and how far in depth (0.5 over the depth the mesh reaches, which is half the clip
    // volume, so depths are 0 to 1).
    right: vec4<f32>,
    up: vec4<f32>,
    back: vec4<f32>,
    // xyz: the model point in the middle of the picture, from the mesh's origin. w: pixels a mm.
    aim: vec4<f32>,
    // xyz: the mesh's origin in the model, which a texture is laid by. w: 1 where paper and ink swap, on a dark canvas.
    origin: vec4<f32>,
    // rgb: the ground the surfaces stand on. w: 1 in hidden line, where surfaces and ground are paper.
    ground: vec4<f32>,
    // xy: the picture's size, px. z: how much nearer a surface may be than a line and still leave it showing, in depth (in
    // perspective, that over the depth a line is past the far end, 1.5 px over the focal length). w: 1 where the view sees
    // through something.
    size: vec4<f32>,
    // In perspective (x above 0), as the core's `Camera` projects: x the lens's focal length, px; y how far the eye is from
    // the aim, mm; and the depth (larger nearer, 1 at the near plane and 0 at the far one) z + w / ahead, for a point ahead mm
    // in front of the eye.
    lens: vec4<f32>,
    // The view's Graphic Display Options: x 1 where it shows its edges, y a silhouette's width (px, 0 for none), z 1 where it
    // shows ambient shadows, w 1 where it has a background of its own (which shows where nothing is drawn, left clear), 2
    // where it lights the scans' points by eye-dome lighting, 3 both.
    display: vec4<f32>,
    // The section box from the mesh's origin: its least corner (w: 1 where there is one) and its greatest (w: the nearest
    // opaque depth in the picture, which cs_near finds for eye-dome lighting in a parallel view).
    cut_lo: vec4<f32>,
    cut_hi: vec4<f32>,
    sunlight: vec4<f32>,
    // Half the map width in mm, mm per texel, shadow strength and contours.
    solar: vec4<f32>,
    ambient_rgb: vec4<f32>,
    direct_rgb: vec4<f32>,
    // The work plane and its patch, drawn over the picture (pass 5).
    marks: array<Mark, 2>,
}

// A rectangle of a plane drawn over the picture, as the core's `PlaneMark`.
struct Mark {
    // xyz: a point of it, from the mesh's origin. w: 1 where it is drawn.
    origin: vec4<f32>,
    // xyz: across it (unit). w: its grid's step, mm (0 for none).
    across: vec4<f32>,
    // xyz: up it (unit, square to across). w: how many pixels wide its outline is.
    up: vec4<f32>,
    // Its least corner across and up from the origin (xy), and its greatest (zw).
    span: vec4<f32>,
    // Premultiplied, 0 to 1.
    fill: vec4<f32>,
    grid: vec4<f32>,
    edge: vec4<f32>,
}

// A point `d` from the aim in clip space: parallel, or seen from the eye.
fn to_clip(d: vec3<f32>) -> vec4<f32> {
    let x = dot(d, g.right.xyz);
    let y = dot(d, g.up.xyz);
    let z = dot(d, g.back.xyz);
    if g.lens.x > 0.0 {
        let ahead = g.lens.y - z;
        return vec4<f32>(x * g.right.w, y * g.up.w, g.lens.z * ahead + g.lens.w, ahead);
    }
    return vec4<f32>(x * g.right.w, y * g.up.w, 0.5 + z * g.back.w, 1.0);
}

struct Owner {
    // rgb: the edge colour; w: how much of the element shows over what is behind it, 1 for opaque; under 0 for one left out.
    edge: vec4<f32>,
    // rgb: the tint; w: 1 where the element is tinted.
    tint: vec4<f32>,
    // The element's pattern frame: where its surface pattern starts (x, y, absolute mm) and its turn's sine and cosine.
    frame: vec4<f32>,
    // x: pane within a glazed door. Each pane has a separate owner slot.
    pane: f32,
    // Two of the three padding words. Only live during an interactive move.
    dx: f32,
    dy: f32,
}

struct Skin {
    size: vec2<f32>,
    turn: vec2<f32>,
    offset: vec2<f32>,
    texel: f32,
    reflectance: u32,
    // The level looked up: where it starts in `texels`, its width and height (0 for no texture).
    level: vec4<u32>,
}

struct Seg {
    // xyz: an end; w: how many px wide.
    a: vec4<f32>,
    b: vec4<f32>,
    color: vec4<f32>,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> owners: array<Owner>;
@group(0) @binding(2) var<storage, read> segs: array<Seg>;
@group(0) @binding(3) var<storage, read> skins: array<Skin>;
@group(0) @binding(4) var<storage, read> texels: array<u32>;
// Each copy's triangles' plane numbers, then the material slot and UV of each mapped corner.
@group(0) @binding(5) var<storage, read> planes: array<u32>;
@group(0) @binding(6) var solar_depth: texture_depth_2d;
const MAPPED: u32 = 0x40000000u;
const CYLINDER: u32 = 0x10000000u;
const SPHERE: u32 = 0x20000000u;
const ROUND_MAP: u32 = CYLINDER | SPHERE;
const MATERIAL: u32 = ~(MAPPED | ROUND_MAP);

@group(1) @binding(0) var scene_color: texture_2d<f32>;
@group(1) @binding(1) var scene_ids: texture_2d<u32>;
@group(1) @binding(2) var scene_depth: texture_depth_2d;

@group(2) @binding(0) var clear_color: texture_2d<f32>;
@group(2) @binding(1) var clear_ids: texture_2d<u32>;

// The light stays fixed in the model as the camera moves.
fn lit(n: vec3<f32>) -> f32 {
    return max(dot(n, g.sunlight.xyz), 0.0);
}

fn texel(s: Skin, x: i32, y: i32) -> vec4<f32> {
    let w = i32(s.level.y);
    let h = i32(s.level.z);
    let t = texels[s.level.x + u32(((y % h) + h) % h * w + ((x % w) + w) % w)];
    let a = f32(t >> 24u);
    let rgb = vec3<f32>(f32(t & 255u), f32((t >> 8u) & 255u), f32((t >> 16u) & 255u));
    return vec4<f32>(rgb * (a / 255.0), a);
}

// What `Sampler::at` gives: the texture laid over the face's plane at the point `world` (from the mesh's origin), across
// the plane's level direction and up it, wrapping and blended between the four pixels round it.
// A face as high up as this is a ground's: its texture lies in plan, as the processor's `basis` has it.
const PAVED: f32 = 0.5;

fn skin_color(id: u32, world: vec3<f32>, n: vec3<f32>, frame: vec4<f32>, uv: vec3<f32>, inverse_distance: f32) -> vec4<f32> {
    var s = skins[id & MATERIAL];
    if s.level.y == 0u || s.level.z == 0u {
        let rgb = s.level.x;
        return vec4<f32>(f32(rgb & 255u), f32((rgb >> 8u) & 255u), f32((rgb >> 16u) & 255u), 255.0);
    }
    // Fragment position.w is 1 / distance to the eye along the view axis.
    // Match level_for and the tightly packed, floor-halved texture chain.
    if s.level.w > 0u {
        let px = max(s.texel * g.lens.x * inverse_distance, 1e-12);
        let level = min(s.level.w, u32(max(0.0, floor(0.5 - log2(px)))));
        for (var k = 0u; k < level; k++) {
            s.level.x += s.level.y * s.level.z;
            s.level.y = max(1u, s.level.y / 2u);
            s.level.z = max(1u, s.level.z / 2u);
        }
    }
    if (id & ROUND_MAP) != 0u {
        // Interpolate positions, never angles. This also handles the seam on
        // a triangle crossing the negative X axis and the sides of capped forms.
        let r = length(uv.xy);
        var longitude = 0.0;
        if r > 0.0 {
            longitude = atan2(uv.y, uv.x);
        }
        var point = vec2<f32>(r * longitude, uv.z);
        if (id & SPHERE) != 0u && (r > 0.0 || uv.z != 0.0) {
            point = length(uv) * vec2<f32>(longitude, atan2(uv.z, r));
        }
        return material_tile(s, point);
    }
    if (id & MAPPED) != 0u {
        return tile_color(s, uv.x, uv.y);
    }
    // A ground's top takes the plan's axes, turned by the element's pattern angle, so one paving runs over its folds;
    // anything steeper takes the level across its own face. The processor's `basis` and `textured` ask it the same way.
    var across = vec3<f32>(1.0, 0.0, 0.0);
    var up = vec3<f32>(0.0, 1.0, 0.0);
    var p = world + g.origin.xyz;
    if n.z > PAVED {
        across = vec3<f32>(frame.w, frame.z, 0.0);
        up = vec3<f32>(-frame.z, frame.w, 0.0);
        p = vec3<f32>(p.x - frame.x, p.y - frame.y, p.z);
    } else {
        let level = vec3<f32>(-n.y, n.x, 0.0);
        if dot(level, level) >= 0.0001 {
            across = normalize(level);
        }
        up = normalize(cross(n, across));
    }
    return material_tile(s, vec2<f32>(dot(p, across), dot(p, up)));
}

fn material_tile(s: Skin, point: vec2<f32>) -> vec4<f32> {
    let ox = point.x - s.offset.x;
    let oy = point.y - s.offset.y;
    let x = ox * s.turn.y + oy * s.turn.x;
    let y = oy * s.turn.y - ox * s.turn.x;
    return tile_color(s, x / s.size.x, -y / s.size.y);
}

fn tile_color(s: Skin, fu: f32, fv: f32) -> vec4<f32> {
    let px = (fu - floor(fu)) * f32(s.level.y) - 0.5;
    let py = (fv - floor(fv)) * f32(s.level.z) - 0.5;
    let x0 = floor(px);
    let y0 = floor(py);
    let tx = px - x0;
    let ty = py - y0;
    let ix = i32(x0);
    let iy = i32(y0);
    let a = texel(s, ix, iy);
    let b = texel(s, ix + 1, iy);
    let c = texel(s, ix, iy + 1);
    let d = texel(s, ix + 1, iy + 1);
    let mixed = (a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty;
    // Mix in premultiplied space, then light the straight colour.
    let alpha = floor(mixed.a + 0.5);
    var rgb = floor(mixed.rgb);
    if min(min(a.a, b.a), min(c.a, d.a)) < 255.0 {
        rgb = floor(mixed.rgb * (255.0 / max(mixed.a, 1e-8)) + vec3<f32>(0.5));
    }
    return clamp(vec4<f32>(rgb, alpha), vec4<f32>(0.0), vec4<f32>(255.0));
}

// The normals come as 16-bit signed fractions. The look is the texture's number with the top bit set where the face is textured
// (which shows its texture, never its colour), else the colour.
struct SceneIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) face: vec4<f32>,
    @location(3) look: u32,
    @location(4) owner: u32,
    @location(5) plane: u32,
}

const TEXTURED: u32 = 0x80000000u;

// A look's texture, 0 for none.
fn tex_of(look: u32) -> u32 {
    return select(0u, look & ~TEXTURED, (look & TEXTURED) != 0u);
}

// Whether an element is left out, as an edit's patch draws it in its place (or nothing does).
fn left_out(owner: u32) -> bool {
    return owner != 0u && owners[owner - 1u].edge.w < 0.0;
}

struct SceneOut {
    @builtin(position) clip: vec4<f32>,
    // How lit the corner is as the face shows its front, and as it shows its back.
    @location(0) light: vec2<f32>,
    @location(1) @interpolate(flat) base: vec3<f32>,
    @location(2) @interpolate(flat) ids: vec2<u32>,
    @location(3) world: vec3<f32>,
    @location(4) @interpolate(flat) face: vec3<f32>,
    @location(5) @interpolate(flat) tex: u32,
    @location(6) uv: vec3<f32>,
    @location(7) @interpolate(flat) no_shadow: f32,
}

// A surface's corner: where it is from the mesh's origin, its normal and its face's, and the rest as a vertex holds them.
fn scene_out(position: vec3<f32>, normal: vec3<f32>, face: vec3<f32>, color: u32, ids: vec2<u32>, tex: u32) -> SceneOut {
    var o: SceneOut;
    var world = position;
    if ids.y != 0u {
        let owner = owners[ids.y - 1u];
        world += vec3<f32>(owner.dx, owner.dy, 0.0);
    }
    o.clip = to_clip(world - g.aim.xyz);
    // One point for all three corners, out of the picture.
    if left_out(ids.y) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    let n = normalize(normal);
    o.light = vec2<f32>(lit(n), lit(-n));
    o.base = vec3<f32>(f32(color & 255u), f32((color >> 8u) & 255u), f32((color >> 16u) & 255u));
    o.ids = ids;
    o.world = world;
    o.face = normalize(face);
    o.no_shadow = 0.0;
    o.tex = tex;
    o.uv = vec3<f32>(0.0);
    if (tex & MAPPED) != 0u {
        let k = tex & ~MAPPED;
        o.tex = planes[k] | MAPPED;
        o.uv = vec3<f32>(bitcast<f32>(planes[k + 1u]), bitcast<f32>(planes[k + 2u]), 0.0);
        if (o.tex & ROUND_MAP) != 0u {
            o.uv.z = bitcast<f32>(planes[k + 3u]);
        }
    }
    return o;
}

@vertex
fn vs_scene(v: SceneIn) -> SceneOut {
    var out = scene_out(v.position, v.normal.xyz, v.face.xyz, v.look, vec2<u32>(v.plane, v.owner), tex_of(v.look));
    out.no_shadow = abs(v.face.w);
    // Break ties with flush end caps in reverse Z without changing the model,
    // texture coordinates or the camera's near plane. Keep hardware early Z.
    if v.face.w < 0.0 && g.lens.x > 0.0 && out.clip.w > 0.0 {
        out.clip.z += g.lens.w * min(0.00002, 0.12 / out.clip.w);
    }
    // A lining has the usual depth in perspective, behind the finish
    // above. Parallel views need a tie break of their own in the depth buffer.
    if v.face.w > 0.0 && v.face.w < 1.0 && g.lens.x <= 0.0 {
        out.clip.z -= max(0.001 * g.back.w, 0.00000012);
    }
    return out;
}

// A copy of a shape: where its shape's origin is from the mesh's origin, where its axes go (square to each other: turned, and a
// run's tube stretched), its element, and where its planes are (less a third of where its shape's vertices start, so that this
// and the vertex's index find its own).
struct InstanceIn {
    @location(7) at: vec3<f32>,
    @location(8) x: vec3<f32>,
    @location(9) y: vec3<f32>,
    @location(10) z: vec3<f32>,
    @location(11) owner: u32,
    @location(12) planes: u32,
    // Its element as the part of it seen through.
    @location(13) clear_owner: u32,
}

fn moved(v: vec3<f32>, c: InstanceIn) -> vec3<f32> {
    return v.x * c.x + v.y * c.y + v.z * c.z;
}

// A normal along each axis by its share over the axis's length squared: square to the surface however it is stretched.
fn normal_of(n: vec3<f32>, c: InstanceIn) -> vec3<f32> {
    let w = vec3<f32>(1.0 / dot(c.x, c.x), 1.0 / dot(c.y, c.y), 1.0 / dot(c.z, c.z));
    return normalize(moved(n * w, c));
}

fn placed(v: SceneIn, c: InstanceIn, k: u32, owner: u32) -> SceneOut {
    // Reduced triangles refer back to the original triangle of the shape.
    let plane = planes[c.planes + select(k / 3u, v.plane - 1u, v.plane != 0u)];
    let position = moved(v.position, c) + c.at;
    var out = scene_out(position, normal_of(v.normal.xyz, c), normal_of(v.face.xyz, c), v.look, vec2<u32>(plane, owner), tex_of(v.look));
    out.no_shadow = v.face.w;
    return out;
}

@vertex
fn vs_instanced(v: SceneIn, c: InstanceIn, @builtin(vertex_index) k: u32) -> SceneOut {
    return placed(v, c, k, c.owner);
}

// What is seen through of a copy, drawn with those seen through (fs_clear).
@vertex
fn vs_instanced_clear(v: SceneIn, c: InstanceIn, @builtin(vertex_index) k: u32) -> SceneOut {
    return placed(v, c, k, c.clear_owner);
}

// A projection fixed to the model. At the zenith choose a horizontal reference
// axis that cannot be parallel to the light.
fn sun_clip(world: vec3<f32>) -> vec4<f32> {
    let sun = g.sunlight.xyz;
    let axis = select(vec3<f32>(0,0,1), vec3<f32>(0,1,0), abs(sun.z) > 0.99);
    let right = normalize(cross(axis, sun));
    let up = cross(sun, right);
    let d = world / g.solar.x;
    return vec4<f32>(dot(d, right), dot(d, up), 0.5 + 0.5 * dot(d, sun), 1.0);
}

struct CastOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
}

fn cast_vertex(p: vec3<f32>, owner: u32, skip: f32) -> CastOut {
    if skip > 0.5 || left_out(owner) {
        return CastOut(vec4<f32>(2,2,2,1), p);
    }
    return CastOut(sun_clip(p), p);
}

@vertex
fn vs_cast(v: SceneIn) -> CastOut {
    return cast_vertex(v.position, v.owner, v.normal.w);
}

@vertex
fn vs_cast_copy(v: SceneIn, c: InstanceIn) -> CastOut {
    return cast_vertex(moved(v.position, c) + c.at, c.owner, v.normal.w);
}

// vs_full writes zero depth. The scissor limits the reset to the edited rectangle.
@fragment
fn fs_clear_shadow() {}

@fragment
fn fs_cast(in: CastOut) {
    if g.cut_lo.w > 0.5 && cut_away(in.world) { discard; }
}

// BIMCraft 235662744: normal offset for grazing angles, and nine comparisons
// weighted by subtexel position. The local view controls the final strength.
fn solar_mask(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    let facing = dot(normal, g.sunlight.xyz);
    let n = select(-normal, normal, facing > 0.0);
    let bias = 0.4 + 1.9 * sqrt(max(1.0 - facing * facing, 0.0));
    let pos = sun_clip(world + n * (bias * g.solar.y));
    let size = vec2<i32>(textureDimensions(solar_depth));
    let xy = (vec2<f32>(0.5) + pos.xy * vec2<f32>(0.5, -0.5)) * vec2<f32>(size);
    let z = pos.z + 0.25 * g.solar.y / g.solar.x;
    let uv = fract(xy);
    let wx = vec3<f32>(1.0 - uv.x, 1.0, uv.x);
    let wy = vec3<f32>(1.0 - uv.y, 1.0, uv.y);
    var shade = 0.0;
    for (var j = 0; j < 3; j++) {
        for (var i = 0; i < 3; i++) {
            let p = vec2<i32>(floor(xy)) + vec2<i32>(i - 1, j - 1);
            if all(p >= vec2<i32>(0)) && all(p < size) && textureLoad(solar_depth, p, 0) > z {
                shade += wx[i] * wy[j];
            }
        }
    }
    return clamp(shade * 0.25, 0.0, 1.0);
}

struct SceneTargets {
    @location(0) color: vec4<f32>,
    @location(1) ids: vec2<u32>,
}

// A surface's colour, lit (0 to 255), untinted: the tint is the picture's (fs_post), so a selection changes no surface.
fn shaded(in: SceneOut, front: bool) -> vec4<f32> {
    var c = vec4<f32>(in.base, 255.0);
    var response = vec2<f32>(1.0);
    if in.tex != 0u {
        var frame = vec4<f32>(0.0);
        if in.ids.y != 0u {
            frame = owners[in.ids.y - 1u].frame;
        }
        c = skin_color(in.tex, in.world, in.face, frame, in.uv, in.clip.w);
        let packed = skins[in.tex & MATERIAL].reflectance;
        response = vec2<f32>(f32(packed & 255u), f32(packed >> 8u)) / 100.0;
    }
    let strength = g.ambient_rgb.xyz * response.x + g.direct_rgb.xyz * response.y * select(in.light.y, in.light.x, front);
    return vec4<f32>(min(floor(c.rgb * strength + vec3<f32>(0.5)), vec3<f32>(255.0)), c.a);
}

fn scene_targets(in: SceneOut, front: bool) -> SceneTargets {
    var out: SceneTargets;
    let pixel = shaded(in, front);
    if pixel.a < 255.0 { discard; }
    out.color = vec4<f32>(pixel.rgb / 255.0, 1.0);
    if g.solar.z > 0.0 && in.no_shadow < 0.5 {
        out.color.a = 1.0 - solar_mask(in.world, in.face);
    }
    out.ids = in.ids;
    return out;
}

@fragment
fn fs_scene(in: SceneOut, @builtin(front_facing) front: bool) -> SceneTargets {
    return scene_targets(in, front);
}

// Whether a surface's point lies outside the section box, as `Boxed::holds` asks it.
fn cut_away(world: vec3<f32>) -> bool {
    return any(world < g.cut_lo.xyz) || any(world > g.cut_hi.xyz);
}

// At a cut, opposite sides of a wall layer and the back of a flush
// cabinet can cover exactly the same plane. Fixed-point rasterization
// snaps different triangles to different subpixels. Evaluate their
// depths on the same pixel ray so a tie keeps the first visible face.
fn surface_depth(in: SceneOut) -> f32 {
    let xy = (in.clip.xy - 0.5 * g.size.xy) * vec2<f32>(1.0, -1.0);
    let offset = g.right.xyz * xy.x + g.up.xyz * xy.y;
    let n = in.face;
    let h = dot(n, in.world - g.aim.xyz);
    if g.lens.x > 0.0 {
        let ray = g.back.xyz - offset / g.lens.x;
        let ahead = (dot(n, g.back.xyz) * g.lens.y - h) / dot(n, ray);
        if ahead > 0.0 {
            return clamp(g.lens.z + g.lens.w / ahead, 0.0, 1.0);
        }
    } else {
        let back = dot(n, g.back.xyz);
        if abs(back) > 1e-6 {
            let z = (h - dot(n, offset) / g.aim.w) / back;
            return clamp(0.5 + z * g.back.w, 0.0, 1.0);
        }
    }
    return in.clip.z;
}

struct CutTargets {
    @location(0) color: vec4<f32>,
    @location(1) ids: vec2<u32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_scene_cut(in: SceneOut, @builtin(front_facing) front: bool) -> CutTargets {
    if cut_away(in.world) {
        discard;
    }
    let scene = scene_targets(in, front);
    return CutTargets(scene.color, scene.ids, surface_depth(in));
}

struct ClearTargets {
    @location(0) color: vec4<f32>,
    @location(1) owner: u32,
    @builtin(frag_depth) depth: f32,
}

// Only nearer than what is opaque there: as near is behind it. Two surfaces in one plane, a wall's face and a copy's back flush
// against it, come out apart here where the processor's depths are equal, as a card snaps each triangle's corners to 1/256 of a pixel:
// so as near is within a sixty-fourth of how far the depth runs across a pixel, and a few of f32's steps.
@fragment
fn fs_clear(in: SceneOut, @builtin(front_facing) front: bool) -> ClearTargets {
    let tie = max(fwidth(in.clip.z) / 64.0, 2.5e-7);
    let depth = select(in.clip.z, surface_depth(in), g.cut_lo.w > 0.5);
    if depth <= textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0) + tie || (g.cut_lo.w > 0.5 && cut_away(in.world)) {
        discard;
    }
    var out: ClearTargets;
    let pixel = shaded(in, front);
    if pixel.a == 0.0 { discard; }
    out.color = pixel / 255.0;
    out.owner = in.ids.y;
    out.depth = depth;
    return out;
}

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn ids_at(x: i32, y: i32) -> vec2<u32> {
    let size = vec2<i32>(g.size.xy);
    if x < 0 || y < 0 || x >= size.x || y >= size.y {
        return vec2<u32>(0u, 0u);
    }
    return textureLoad(scene_ids, vec2<i32>(x, y), 0).xy;
}

// A colour target's pixel as 0 to 255.
fn bytes(c: vec4<f32>) -> vec3<f32> {
    return floor(c.xyz * 255.0 + vec3<f32>(0.5));
}

// The opaque depth at a pixel: 0 where nothing is, and outside the picture.
fn depth_at(x: i32, y: i32) -> f32 {
    let size = vec2<i32>(g.size.xy);
    if x < 0 || y < 0 || x >= size.x || y >= size.y {
        return 0.0;
    }
    if textureLoad(scene_ids, vec2<i32>(x, y), 0).x == DOT_PLANE {
        return 0.0;
    }
    return textureLoad(scene_depth, vec2<i32>(x, y), 0);
}

// A pixel's worth of depth where the depth is `d`, as the core's `Camera::slack` gives it.
fn worth(d: f32) -> f32 {
    if g.lens.x > 0.0 {
        return (d - g.lens.z) / g.lens.x;
    }
    return g.back.w / g.aim.w;
}

// How lit the surface at a pixel of depth `z` is under ambient shadows, as the core's `ambient` works it out: as dark as the
// surfaces round it rise toward the eye on both sides of it.
fn ambient(x: i32, y: i32, z: f32) -> f32 {
    var offsets = array<vec2<i32>, 8>(
        vec2<i32>(12, 0), vec2<i32>(0, 12), vec2<i32>(8, 8), vec2<i32>(8, -8),
        vec2<i32>(6, 0), vec2<i32>(0, 6), vec2<i32>(4, 4), vec2<i32>(4, -4),
    );
    let px = worth(z);
    var sum = 0.0;
    var n = 0.0;
    for (var i = 0; i < 8; i++) {
        let o = offsets[i];
        let a = depth_at(x + o.x, y + o.y);
        let b = depth_at(x - o.x, y - o.y);
        let unit = px * length(vec2<f32>(o));
        if a <= 0.0 || b <= 0.0 || !(unit > 0.0) || abs(a - z) > 4.0 * unit || abs(b - z) > 4.0 * unit {
            continue;
        }
        sum += ((a + b) * 0.5 - z) / unit;
        n += 1.0;
    }
    if n == 0.0 {
        return 1.0;
    }
    return 1.0 - 0.6 * clamp(sum / n, 0.0, 1.0);
}

// Whether two neighbouring pixels, each its depth and plane, have a silhouette between them: one on a surface and one on
// nothing, or on two surfaces four pixels' worth apart in depth.
fn gap(d0: f32, p0: u32, d1: f32, p1: u32) -> bool {
    if (d0 > 0.0) != (d1 > 0.0) {
        return true;
    }
    return d0 > 0.0 && p0 != p1 && abs(d0 - d1) > 4.0 * worth(max(d0, d1));
}

// Whether a pixel is in a silhouette as wide as the view says: whether the square one wider than it, from half its width before
// the pixel, holds two neighbours with a silhouette between them, as the core's `outlines` finds.
fn outlined(x: i32, y: i32) -> bool {
    let width = min(i32(g.display.y), 10);
    if width <= 0 {
        return false;
    }
    let size = vec2<i32>(g.size.xy);
    let corner = vec2<i32>(x - width / 2, y - width / 2);
    // Clip once and fetch the upper neighbour directly. This avoids
    // dynamically indexed per-fragment arrays on Metal. Each pair in
    // the square is visited once, with scan points excluded on both ends.
    let lo = max(corner, vec2<i32>(0));
    let hi = min(corner + vec2<i32>(width), size - vec2<i32>(1));
    for (var row = lo.y; row <= hi.y; row++) {
        var left_d = 0.0;
        var left_p = DOT_PLANE;
        for (var col = lo.x; col <= hi.x; col++) {
            let at = vec2<i32>(col, row);
            let p = textureLoad(scene_ids, at, 0).x;
            let d = textureLoad(scene_depth, at, 0);
            if p != DOT_PLANE {
                if left_p != DOT_PLANE && gap(left_d, left_p, d, p) {
                    return true;
                }
                if row > lo.y {
                    let above = at - vec2<i32>(0, 1);
                    let top = textureLoad(scene_ids, above, 0).x;
                    if top != DOT_PLANE && gap(textureLoad(scene_depth, above, 0), top, d, p) {
                        return true;
                    }
                }
            }
            left_d = d;
            left_p = p;
        }
    }
    return false;
}

// A colour on a dark canvas, where paper and ink swap, as `canvas::color` has it.
fn inked(c: vec3<f32>) -> vec3<f32> {
    if g.origin.w < 0.5 {
        return c;
    }
    let shift = 255.0 - max(c.x, max(c.y, c.z)) - min(c.x, min(c.y, c.z));
    return floor(vec3<f32>(26.0) + floor(clamp(c + vec3<f32>(shift), vec3<f32>(0.0), vec3<f32>(255.0)) * 206.0 / 255.0));
}

// Whether the pixel at (x, y), on plane `here`, is the first of a surface two pixels across between others (a face seen nearly
// edge on, a door leaf's top under its head), which is edge throughout rather than its colour showing between its two lines a
// pixel here and there: the processor's `view3d::edge_at`.
fn sliver(x: i32, y: i32, here: u32) -> bool {
    if here == 0u || here == DOT_PLANE {
        return false;
    }
    let size = vec2<i32>(g.size.xy);
    let across = x >= 1 && x + 2 < size.x && plane_differs(x - 1, y, here) && plane_same(x + 1, y, here) && plane_differs(x + 2, y, here);
    let down = y >= 1 && y + 2 < size.y && plane_differs(x, y - 1, here) && plane_same(x, y + 1, here) && plane_differs(x, y + 2, here);
    return across || down;
}

// Whether the pixel at (x, y) shows a surface on another plane than `here`, or nothing (a point is neither).
fn plane_differs(x: i32, y: i32, here: u32) -> bool {
    let p = ids_at(x, y).x;
    return p != DOT_PLANE && p != here;
}

// Whether the pixel at (x, y) shows plane `here` (not a point).
fn plane_same(x: i32, y: i32, here: u32) -> bool {
    let p = ids_at(x, y).x;
    return p != DOT_PLANE && p == here;
}

// Match view3d's pane_edge. A different pane or a background pixel
// bounds the glass. All faces of one pane use the same owner slot.
fn pane_edge(x: i32, y: i32, current: u32) -> u32 {
    let other = textureLoad(clear_ids, vec2<i32>(x, y), 0).x;
    if current != other {
        if current != 0u && owners[current - 1u].pane > 0.0 {
            return current;
        }
        if other != 0u && owners[other - 1u].pane > 0.0 {
            return other;
        }
    }
    return 0u;
}

fn pane_at_edge(x: i32, y: i32, clear: u32) -> u32 {
    if x + 1 < i32(g.size.x) {
        let pane = pane_edge(x + 1, y, clear);
        if pane != 0u {
            return pane;
        }
    }
    if y + 1 < i32(g.size.y) {
        return pane_edge(x, y + 1, clear);
    }
    return 0u;
}

@fragment
fn fs_post(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let x = i32(frag.x);
    let y = i32(frag.y);
    let size = vec2<i32>(g.size.xy);
    let here = ids_at(x, y);
    let right = ids_at(x + 1, y);
    let below = ids_at(x, y + 1);
    // A surface's edge is where it meets another surface or nothing; a point is not one. Hidden line draws its edges whatever
    // the view says, as the processor's does.
    let on_dot = here.x == DOT_PLANE;
    let lines = g.ground.w > 0.5;
    let differs = (x + 1 < size.x && right.x != DOT_PLANE && right.x != here.x) || (y + 1 < size.y && below.x != DOT_PLANE && below.x != here.x);
    let edge = !on_dot && (((g.display.x > 0.5 || lines) && (differs || sliver(x, y, here.x))) || outlined(x, y));
    var rgb = select(g.ground.xyz, vec3<f32>(255.0), lines);
    if edge {
        // In the tint where the pixel's own element is tinted, else in the edge colour of the first element of it, the pixel
        // to its right and the one below it that shows one.
        var color = vec3<f32>(48.0);
        if here.y != 0u && owners[here.y - 1u].tint.w > 0.5 {
            color = owners[here.y - 1u].tint.xyz;
        } else if here.y != 0u {
            color = owners[here.y - 1u].edge.xyz;
        } else if right.y != 0u && right.x != DOT_PLANE {
            color = owners[right.y - 1u].edge.xyz;
        } else if below.y != 0u && below.x != DOT_PLANE {
            color = owners[below.y - 1u].edge.xyz;
        }
        rgb = color;
    } else if here.y != 0u {
        if !lines || on_dot {
            rgb = bytes(textureLoad(scene_color, vec2<i32>(x, y), 0));
        }
        if on_dot && g.display.w > 1.5 {
            rgb = floor(rgb * dome(x, y));
        }
        if g.display.z > 0.5 && !on_dot {
            rgb = floor(rgb * ambient(x, y, textureLoad(scene_depth, vec2<i32>(x, y), 0)) + vec3<f32>(0.5));
        }
        if g.solar.z > 0.0 && !on_dot {
            let at = vec2<i32>(x, y);
            let shade = 1.0 - textureLoad(scene_color, at, 0).a;
            rgb = floor(rgb * (1.0 - g.solar.z * shade) + vec3<f32>(0.5));
            if g.solar.w > 0.5 && shade > 0.5 {
                for (var i = 0; i < 4; i++) {
                    let delta = array<vec2<i32>, 4>(vec2<i32>(1,0), vec2<i32>(-1,0), vec2<i32>(0,1), vec2<i32>(0,-1))[i];
                    let q = at + delta;
                    if all(q >= vec2<i32>(0)) && all(q < size) && textureLoad(scene_color, q, 0).a >= 0.5 {
                        rgb = vec3<f32>(48.0);
                    }
                }
            }
        }
        if owners[here.y - 1u].tint.w > 0.5 {
            rgb = floor((rgb + owners[here.y - 1u].tint.xyz) / 2.0);
        }
    }
    // Over it, the nearest surface seen through, as much of it as the view lets show (and a tinted one always a little, or
    // selecting it would show nothing).
    var glass = false;
    if g.size.w > 0.5 {
        let clear = textureLoad(clear_ids, vec2<i32>(x, y), 0).x;
        if clear != 0u {
            glass = true;
            let owner = owners[clear - 1u];
            let pixel = textureLoad(clear_color, vec2<i32>(x, y), 0);
            var s = bytes(pixel);
            var weight = owner.edge.w;
            if owner.tint.w > 0.5 {
                s = floor((s + owner.tint.xyz) / 2.0);
                weight = max(weight, 0.35);
            }
            rgb = floor(rgb + (s - rgb) * (weight * pixel.a) + vec3<f32>(0.5));
        }
        if g.display.x > 0.5 || lines {
            let pane = pane_at_edge(x, y, clear);
            if pane != 0u {
                let owner = owners[pane - 1u];
                glass = true;
                rgb = select(owner.edge.xyz, owner.tint.xyz, owner.tint.w > 0.5);
            }
        }
    }
    // Nothing here: the view's own background shows, painted under the picture.
    if g.display.w % 2.0 > 0.5 && !edge && here.y == 0u && !glass {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(inked(rgb) / 255.0, 1.0);
}

// How far from the eye, mm, what a pixel of opaque depth `d` shows lies, as the core's `eye_dome` takes it: in perspective
// how far ahead of the eye; in a parallel view how far behind the nearest thing in the picture, and ten widths of the view more.
fn dome_distance(d: f32) -> f32 {
    if g.lens.x > 0.0 {
        return g.lens.w / (d - g.lens.z);
    }
    return (g.cut_hi.w - d) / g.back.w + 20.0 / g.right.w;
}

// How lit by eye-dome lighting the point at a pixel is, 0 to 1, as the core's `eye_dome`: of the four pixels two off, how far
// (in the log of the distance from the eye) it lies behind those nearer, averaged, shaded by exp(-300 x). One with nothing
// there counts, as lying behind it.
fn dome(x: i32, y: i32) -> f32 {
    let me = textureLoad(scene_depth, vec2<i32>(x, y), 0);
    let a = dome_distance(me);
    if me <= 0.0 || !(a > 0.0) {
        return 1.0;
    }
    let size = vec2<i32>(g.size.xy);
    var offsets = array<vec2<i32>, 4>(vec2<i32>(2, 0), vec2<i32>(-2, 0), vec2<i32>(0, 2), vec2<i32>(0, -2));
    var sum = 0.0;
    var n = 0.0;
    for (var i = 0; i < 4; i++) {
        let q = vec2<i32>(x, y) + offsets[i];
        if q.x < 0 || q.y < 0 || q.x >= size.x || q.y >= size.y {
            continue;
        }
        n += 1.0;
        let d = textureLoad(scene_depth, q, 0);
        let b = dome_distance(d);
        if d > 0.0 && b > 0.0 {
            sum += max(0.0, log(a) - log(b));
        }
    }
    if n == 0.0 {
        return 1.0;
    }
    return exp(-(sum / n) * 300.0);
}

// The nearest opaque depth in the picture, as the bits of a float (which order as the floats do, all being positive).
@group(2) @binding(2) var<storage, read_write> nearest: atomic<u32>;

@compute @workgroup_size(8, 8)
fn cs_near(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(scene_depth);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let d = textureLoad(scene_depth, vec2<i32>(id.xy), 0);
    if d > 0.0 {
        atomicMax(&nearest, bitcast<u32>(d));
    }
}

// The plane a pixel showing a scan's point holds: past any surface's.
const DOT_PLANE: u32 = 0xffffffffu;

struct DotIn {
    @location(0) at: vec3<f32>,
    @location(1) color: u32,
    @location(2) owner: u32,
}

struct DotOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) color: vec3<f32>,
    @location(1) @interpolate(flat) ids: vec2<u32>,
}

// A point as the processor's `dots` draws it: two pixels each way from the one nearest, all at the point's own depth, kept whole
// or not at all by a section box. One with nothing to draw is a point of nothing.
@vertex
fn vs_dot(v: DotIn, @builtin(vertex_index) i: u32) -> DotOut {
    return dot_at(v.at, v.color, v.owner, i);
}

// A node of a scan's index (`gpu::NodeUp`): its points' least corner from the mesh's origin and the step of their 16-bit
// places, mm; and its owner, as the mesh numbers them.
struct Node {
    min: vec4<f32>,
    step: vec4<f32>,
    owner: vec4<u32>,
}

@group(1) @binding(3) var<uniform> node: Node;

// A node's point: x and y as 16-bit places in its box, z, and its colour.
struct NodeIn {
    @location(0) xy: u32,
    @location(1) z: u32,
    @location(2) color: u32,
}

@vertex
fn vs_node(v: NodeIn, @builtin(vertex_index) i: u32) -> DotOut {
    let q = vec3<f32>(f32(v.xy & 0xffffu), f32(v.xy >> 16u), f32(v.z));
    return dot_at(node.min.xyz + q * node.step.xyz, v.color, node.owner.x, i);
}

// Corner `i` of the point at `at` (from the mesh's origin), of its colour and owner.
fn dot_at(at: vec3<f32>, color: u32, owner: u32, i: u32) -> DotOut {
    var o: DotOut;
    o.clip = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if g.cut_lo.w > 0.5 && (any(at < g.cut_lo.xyz) || any(at > g.cut_hi.xyz)) {
        return o;
    }
    if g.lens.x > 0.0 && g.lens.y - dot(at - g.aim.xyz, g.back.xyz) <= 0.0 {
        return o;
    }
    let seen = to_pixel(at);
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(2.0, 0.0), vec2<f32>(0.0, 2.0),
        vec2<f32>(0.0, 2.0), vec2<f32>(2.0, 0.0), vec2<f32>(2.0, 2.0),
    );
    let xy = floor(seen.xy - vec2<f32>(0.5)) + corners[i];
    // A point nearer than the near plane is drawn all the same, as near as depth goes.
    o.clip = vec4<f32>(xy.x / g.size.x * 2.0 - 1.0, 1.0 - xy.y / g.size.y * 2.0, min(seen.z, 1.0), 1.0);
    o.color = vec3<f32>(f32(color & 255u), f32((color >> 8u) & 255u), f32((color >> 16u) & 255u));
    o.ids = vec2<u32>(DOT_PLANE, owner);
    return o;
}

@fragment
fn fs_dot(in: DotOut) -> SceneTargets {
    var out: SceneTargets;
    out.color = vec4<f32>(in.color / 255.0, 1.0);
    out.ids = in.ids;
    return out;
}

// A point of a scan the view sees through, drawn with the surfaces seen through (fs_clear): only nearer than what is opaque there,
// as the processor's are, the nearest of them and of those surfaces holding the pixel.
@fragment
fn fs_dot_clear(in: DotOut) -> ClearTargets {
    if in.clip.z <= textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0) {
        discard;
    }
    var out: ClearTargets;
    out.color = vec4<f32>(in.color / 255.0, 1.0);
    out.owner = in.ids.y;
    out.depth = in.clip.z;
    return out;
}

// A node's numbers when it is drawn with what is seen through, whose pass binds the opaque targets second.
@group(2) @binding(3) var<uniform> node_seen_through: Node;

@vertex
fn vs_node_clear(v: NodeIn, @builtin(vertex_index) i: u32) -> DotOut {
    let q = vec3<f32>(f32(v.xy & 0xffffu), f32(v.xy >> 16u), f32(v.z));
    return dot_at(node_seen_through.min.xyz + q * node_seen_through.step.xyz, v.color, node_seen_through.owner.x, i);
}

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) depth: f32,
}

// Where a model point is in the picture: its pixel, and its depth (0 to 1; larger is nearer).
fn to_pixel(p: vec3<f32>) -> vec3<f32> {
    let d = p - g.aim.xyz;
    if g.lens.x > 0.0 {
        let ahead = g.lens.y - dot(d, g.back.xyz);
        let k = g.lens.x / ahead;
        return vec3<f32>(
            g.size.x * 0.5 + dot(d, g.right.xyz) * k,
            g.size.y * 0.5 - dot(d, g.up.xyz) * k,
            g.lens.z + g.lens.w / ahead,
        );
    }
    return vec3<f32>(
        g.size.x * 0.5 + dot(d, g.right.xyz) * g.aim.w,
        g.size.y * 0.5 - dot(d, g.up.xyz) * g.aim.w,
        0.5 + dot(d, g.back.xyz) * g.back.w,
    );
}

// Each segment is a quad of two triangles, as wide as it says and half a pixel longer at each end.
@vertex
fn vs_line(@builtin(vertex_index) i: u32, @builtin(instance_index) k: u32) -> LineOut {
    let s = segs[k];
    let a = to_pixel(s.a.xyz);
    let b = to_pixel(s.b.xyz);
    let d = b.xy - a.xy;
    var along = vec2<f32>(1.0, 0.0);
    if length(d) > 0.0001 {
        along = normalize(d);
    }
    var corners = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);
    let c = corners[i];
    let at_b = (c & 2u) != 0u;
    let end = select(a, b, at_b);
    let side = select(-1.0, 1.0, (c & 1u) == 0u);
    let xy = end.xy + select(-along, along, at_b) * 0.5 + vec2<f32>(-along.y, along.x) * (side * s.a.w * 0.5);
    var o: LineOut;
    o.clip = vec4<f32>(xy.x / g.size.x * 2.0 - 1.0, 1.0 - xy.y / g.size.y * 2.0, 0.5, 1.0);
    o.color = s.color;
    o.depth = end.z;
    return o;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    let behind = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0);
    var slack = g.size.z;
    if g.lens.x > 0.0 {
        slack = g.size.z * (in.depth - g.lens.z);
    }
    if behind > 0.0 && behind > in.depth + slack {
        discard;
    }
    if in.color.w > 0.5 && g.size.w > 0.5 && (g.display.x > 0.5 || g.ground.w > 0.5) {
        let xy = vec2<i32>(in.clip.xy);
        let clear = textureLoad(clear_ids, xy, 0).x;
        if pane_at_edge(xy.x, xy.y, clear) != 0u {
            discard;
        }
    }
    return vec4<f32>(inked(in.color.xyz) / 255.0, 1.0);
}

struct WireIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) owner: u32,
}

struct WireOut {
    @builtin(position) clip: vec4<f32>,
    // The line's ends in the picture, as the processor's `wire_line` has them.
    @location(0) @interpolate(flat) p: vec2<f32>,
    @location(1) @interpolate(flat) q: vec2<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
}

// The core's `NEAR`: how far in front of the eye a line must be, mm.
const NEAR: f32 = 10.0;

// A clipping range (Liang and Barsky's) less what lies past one side, as the processor's `within` and `clip` have it. Empty is
// a range that ends before it starts.
fn narrowed(t: vec2<f32>, p: f32, q: f32) -> vec2<f32> {
    if p == 0.0 {
        return select(t, vec2<f32>(1.0, 0.0), q < 0.0);
    }
    if p < 0.0 {
        return vec2<f32>(max(t.x, q / p), t.y);
    }
    return vec2<f32>(t.x, min(t.y, q / p));
}

// Two triangles a little wider and longer than the line, each pixel of which `fs_wire` asks of the line's steps: every pixel a
// step lands in has its centre within a pixel of the line. One with nothing to draw is a point.
fn wire_quad(w: WireIn, i: u32) -> WireOut {
    var o: WireOut;
    o.clip = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    var a = w.a;
    var b = w.b;
    if g.cut_lo.w > 0.5 {
        let d = b - a;
        var t = vec2<f32>(0.0, 1.0);
        for (var k = 0; k < 3; k += 1) {
            t = narrowed(t, -d[k], a[k] - g.cut_lo[k]);
            t = narrowed(t, d[k], g.cut_hi[k] - a[k]);
        }
        if t.x > t.y {
            return o;
        }
        let start = a;
        a = start + d * t.x;
        b = start + d * t.y;
    }
    if g.lens.x > 0.0 {
        let da = g.lens.y - dot(a - g.aim.xyz, g.back.xyz) - NEAR;
        let db = g.lens.y - dot(b - g.aim.xyz, g.back.xyz) - NEAR;
        if da < 0.0 && db < 0.0 {
            return o;
        }
        if da < 0.0 || db < 0.0 {
            let cut = a + (b - a) * (da / (da - db));
            if da >= 0.0 {
                b = cut;
            } else {
                a = cut;
            }
        }
    }
    let pa = to_pixel(a).xy;
    let d = to_pixel(b).xy - pa;
    var t = vec2<f32>(0.0, 1.0);
    t = narrowed(t, -d.x, pa.x);
    t = narrowed(t, d.x, g.size.x - pa.x);
    t = narrowed(t, -d.y, pa.y);
    t = narrowed(t, d.y, g.size.y - pa.y);
    if t.x > t.y {
        return o;
    }
    let p = pa + d * t.x;
    let q = pa + d * t.y;
    var along = vec2<f32>(1.0, 0.0);
    if length(q - p) > 0.0001 {
        along = normalize(q - p);
    }
    var corners = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);
    let c = corners[i];
    let at_q = (c & 2u) != 0u;
    let side = select(-1.0, 1.0, (c & 1u) == 0u);
    let xy = select(p, q, at_q) + select(-along, along, at_q) + vec2<f32>(-along.y, along.x) * side;
    o.clip = vec4<f32>(xy.x / g.size.x * 2.0 - 1.0, 1.0 - xy.y / g.size.y * 2.0, 0.5, 1.0);
    o.p = p;
    o.q = q;
    let owner = owners[w.owner - 1u];
    o.color = select(owner.edge.xyz, owner.tint.xyz, owner.tint.w > 0.5);
    return o;
}

@vertex
fn vs_wire(w: WireIn, @builtin(vertex_index) i: u32) -> WireOut {
    return wire_quad(w, i);
}

// Only what is tinted, which is drawn over the rest. A point for the others.
@vertex
fn vs_wire_tinted(w: WireIn, @builtin(vertex_index) i: u32) -> WireOut {
    if owners[w.owner - 1u].tint.w < 0.5 {
        var o: WireOut;
        o.clip = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return o;
    }
    return wire_quad(w, i);
}

// A pixel the line's steps land in, as the processor's `wire_pixels` takes them: a step no longer than a pixel, each point
// floored. Only the few steps along its longer way that can land in this pixel are asked.
@fragment
fn fs_wire(in: WireOut) -> @location(0) vec4<f32> {
    let at = floor(in.clip.xy);
    let d = in.q - in.p;
    let steps = max(ceil(length(d)), 1.0);
    let way = select(0, 1, abs(d.y) > abs(d.x));
    var first = 0.0;
    var last = steps;
    if abs(d[way]) > 0.000001 {
        let i = (at[way] - in.p[way]) / d[way] * steps;
        let j = (at[way] + 1.0 - in.p[way]) / d[way] * steps;
        first = max(floor(min(i, j)), 0.0);
        last = min(ceil(max(i, j)), steps);
    }
    var landed = false;
    for (var k = first; k <= last; k += 1.0) {
        if all(floor(in.p + d * (k / steps)) == at) {
            landed = true;
            break;
        }
    }
    if !landed {
        discard;
    }
    return vec4<f32>(inked(in.color) / 255.0, 1.0);
}

// How much nearer than a mark, in pixels' worth of depth, a surface must be to hide it: the core's `MARK_SLACK`.
const MARK_SLACK: f32 = 0.5;

// `c` laid over `under`, both premultiplied.
fn laid(c: vec4<f32>, under: vec4<f32>) -> vec4<f32> {
    return c + under * (1.0 - c.a);
}

// Mark `m` at the pixel whose middle is `xy`, premultiplied (nothing where it is not seen); `behind`, the opaque depth there.
fn mark_at(m: Mark, xy: vec2<f32>, behind: f32) -> vec4<f32> {
    let n = cross(m.across.xyz, m.up.xyz);
    let right = g.right.xyz;
    let up = g.up.xyz;
    let back = g.back.xyz;
    let off = vec2<f32>(xy.x - g.size.x * 0.5, g.size.y * 0.5 - xy.y);
    // The pixel's ray: from the eye in perspective, else straight in from the plane through the aim.
    var start = g.aim.xyz + right * (off.x / g.aim.w) + up * (off.y / g.aim.w);
    var ray = -back;
    if g.lens.x > 0.0 {
        start = g.aim.xyz + back * g.lens.y;
        ray = normalize(right * (off.x / g.lens.x) + up * (off.y / g.lens.x) - back);
    }
    let facing = dot(ray, n);
    let t = dot(m.origin.xyz - start, n) / select(facing, 1.0, abs(facing) < 1e-9);
    let p = start + ray * t;
    let d = p - m.origin.xyz;
    let u = dot(d, m.across.xyz);
    let v = dot(d, m.up.xyz);
    // How far the plane runs across a pixel here: half that either side of a line is that line's pixel. Taken before any
    // pixel leaves, as a derivative must be.
    let r = max(max(abs(dpdx(u)), abs(dpdy(u))), max(abs(dpdx(v)), abs(dpdy(v)))) * 0.5;
    let z = to_pixel(p).z;
    var slack = g.size.z / 1.5 * MARK_SLACK;
    if g.lens.x > 0.0 {
        slack = MARK_SLACK / g.lens.x * (z - g.lens.z);
    }
    let hidden = behind > 0.0 && behind > z + slack;
    let away = abs(facing) < 1e-9 || (g.lens.x > 0.0 && t <= 0.0);
    let outside = u < m.span.x || u > m.span.z || v < m.span.y || v > m.span.w;
    if m.origin.w < 0.5 || hidden || away || outside {
        return vec4<f32>(0.0);
    }
    let e = 2.0 * r * m.up.w;
    let pitch = m.across.w;
    var c = m.fill;
    if abs(u - m.span.x) <= e || abs(u - m.span.z) <= e || abs(v - m.span.y) <= e || abs(v - m.span.w) <= e {
        c = laid(m.edge, c);
    } else if pitch > 0.0 && (abs(u - round(u / pitch) * pitch) <= r || abs(v - round(v / pitch) * pitch) <= r) {
        c = laid(m.grid, c);
    }
    return c;
}

@fragment
fn fs_marks(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let behind = textureLoad(scene_depth, vec2<i32>(frag.xy), 0);
    let first = mark_at(g.marks[0], frag.xy, behind);
    let second = mark_at(g.marks[1], frag.xy, behind);
    return laid(second, first);
}
