// The triangles of the 2D canvas, kept on the card. Adapted from egui-wgpu's egui.wgsl (MIT or Apache-2.0): the same sums, so
// the same pixels, without its texture, as what `canvas::paint` makes uses only egui's white pixel, which multiplies by one.

struct VertexOutput {
    @location(0) color: vec4<f32>, // gamma 0-1
    @builtin(position) position: vec4<f32>,
};

struct Locals {
    screen_size: vec2<f32>,
    dithering: u32,
    // How they are scaled and moved from where they were made, while a view moves: 1 and nothing once its drawing is the exact one.
    k: f32,
    moved: vec2<f32>,
    // Physical pixels to a point: the motion shader fades the last pixel on screen, whatever the zoom.
    pixels_per_point: f32,
};
@group(0) @binding(0) var<uniform> r_locals: Locals;

fn interleaved_gradient_noise(n: vec2<f32>) -> f32 {
    let f = 0.06711056 * n.x + 0.00583715 * n.y;
    return fract(52.9829189 * fract(f));
}

fn dither_interleaved(rgb: vec3<f32>, levels: f32, frag_coord: vec4<f32>) -> vec3<f32> {
    var noise = interleaved_gradient_noise(frag_coord.xy);
    // scale down the noise slightly to ensure flat colors aren't getting dithered
    noise = (noise - 0.5) * 0.95;
    return rgb + noise / (levels - 1.0);
}

// 0-1 linear  from  0-1 sRGB gamma
fn linear_from_gamma_rgb(srgb: vec3<f32>) -> vec3<f32> {
    let cutoff = srgb < vec3<f32>(0.04045);
    let lower = srgb / vec3<f32>(12.92);
    let higher = pow((srgb + vec3<f32>(0.055)) / vec3<f32>(1.055), vec3<f32>(2.4));
    return select(higher, lower, cutoff);
}

// [u8; 4] SRGB as u32 -> [r, g, b, a] in 0.-1
fn unpack_color(color: u32) -> vec4<f32> {
    return vec4<f32>(
        f32(color & 255u),
        f32((color >> 8u) & 255u),
        f32((color >> 16u) & 255u),
        f32((color >> 24u) & 255u),
    ) / 255.0;
}

@vertex
fn vs_main(@location(0) a_pos: vec2<f32>, @location(2) a_color: u32) -> VertexOutput {
    var out: VertexOutput;
    out.color = unpack_color(a_color);
    let at = a_pos * r_locals.k + r_locals.moved;
    out.position = vec4<f32>(
        2.0 * at.x / r_locals.screen_size.x - 1.0,
        1.0 - 2.0 * at.y / r_locals.screen_size.y,
        0.0,
        1.0,
    );
    return out;
}

@fragment
fn fs_main_linear_framebuffer(in: VertexOutput) -> @location(0) vec4<f32> {
    var out_color_gamma = in.color;
    if r_locals.dithering == 1 {
        let out_color_gamma_rgb = dither_interleaved(out_color_gamma.rgb, 256.0, in.position);
        out_color_gamma = vec4<f32>(out_color_gamma_rgb, out_color_gamma.a);
    }
    let out_color_linear = linear_from_gamma_rgb(out_color_gamma.rgb);
    return vec4<f32>(out_color_linear, out_color_gamma.a);
}

@fragment
fn fs_main_gamma_framebuffer(in: VertexOutput) -> @location(0) vec4<f32> {
    var out_color_gamma = in.color;
    if r_locals.dithering == 1 {
        let out_color_gamma_rgb = dither_interleaved(out_color_gamma.rgb, 256.0, in.position);
        out_color_gamma = vec4<f32>(out_color_gamma_rgb, out_color_gamma.a);
    }
    return out_color_gamma;
}

// While a view zooms (motion.rs): a line's strip placed by its centre line, as wide as its pen at that zoom and at least as wide as
// it says, its last pixel each side and past each end faded on screen, so it stays sharp at any scale. A fill's corners are only
// placed.
struct MotionOutput {
    @location(0) color: vec4<f32>,
    // How far across its line, and half how wide it is drawn, points; 0 and 0 for a fill.
    @location(1) across: f32,
    @location(2) half: f32,
    // 1 along the line, falling to 0 a pixel past its ends.
    @location(3) along: f32,
    @builtin(position) position: vec4<f32>,
};

// motion.rs's marks of a vertex.
const FADES: u32 = 1u;
const BEFORE: u32 = 2u;
const PAST: u32 = 4u;

@vertex
fn vs_motion(
    @location(0) a_pos: vec2<f32>,
    @location(1) a_out: vec2<f32>,
    @location(2) a_half: f32,
    @location(3) a_least: f32,
    @location(4) a_how: u32,
    @location(5) a_color: u32,
) -> MotionOutput {
    var out: MotionOutput;
    // A pattern's lines brought more than twice as near each other lose as much of their ink (premultiplied, so all of the
    // colour): the exact drawing leaves out those less than a pixel apart.
    out.color = unpack_color(a_color) * select(1.0, min(1.0, 2.0 * r_locals.k), (a_how & FADES) != 0u);
    let fade = 1.0 / r_locals.pixels_per_point;
    let half = max(a_half * r_locals.k, abs(a_least));
    let reach = select(half + fade, 0.0, a_least == 0.0);
    // Past an end: along the line, which is square to the way across it.
    let past = select(0.0, 1.0, (a_how & BEFORE) != 0u) - select(0.0, 1.0, (a_how & PAST) != 0u);
    let across = a_out * sign(a_least);
    let at = a_pos * r_locals.k + r_locals.moved + a_out * reach + vec2<f32>(across.y, -across.x) * past * fade;
    out.along = 1.0 - abs(past);
    out.across = reach * sign(a_least);
    out.half = select(half, -1.0, a_least == 0.0);
    out.position = vec4<f32>(2.0 * at.x / r_locals.screen_size.x - 1.0, 1.0 - 2.0 * at.y / r_locals.screen_size.y, 0.0, 1.0);
    return out;
}

// How much of the pixel the line covers: all within its half width, fading to none a pixel past it. One thinner than a pixel is a
// ridge a pixel each side, as faint as it is thin, as egui draws it. A fill covers all of it.
fn motion_cover(in: MotionOutput) -> f32 {
    if in.half < 0.0 {
        return 1.0;
    }
    let ppp = r_locals.pixels_per_point;
    let wide = in.half * 2.0 * ppp;
    let across = abs(in.across) * ppp;
    let cover = select(clamp(wide * 0.5 - across + 0.5, 0.0, 1.0), wide * max(0.0, 1.0 - across), wide < 1.0);
    return cover * in.along;
}

@fragment
fn fs_motion_linear_framebuffer(in: MotionOutput) -> @location(0) vec4<f32> {
    var c = in.color * motion_cover(in);
    if r_locals.dithering == 1 {
        c = vec4<f32>(dither_interleaved(c.rgb, 256.0, in.position), c.a);
    }
    return vec4<f32>(linear_from_gamma_rgb(c.rgb), c.a);
}

@fragment
fn fs_motion_gamma_framebuffer(in: MotionOutput) -> @location(0) vec4<f32> {
    var c = in.color * motion_cover(in);
    if r_locals.dithering == 1 {
        c = vec4<f32>(dither_interleaved(c.rgb, 256.0, in.position), c.a);
    }
    return c;
}
