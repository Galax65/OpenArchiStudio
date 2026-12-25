//! Pictures of the app's own windows, for agents and for whoever develops the interface: the main window whole, a dialog, a
//! palette, a view or a bar of it by name, a part of any of them, or every window at once (`bridge::Request::Screenshot`).
//!
//! What can be asked for by name is what the last frame drew: each place that draws a part says so ([`note`]), so the list
//! ([`Request::Windows`](bridge::Request::Windows)) and the picture never disagree with the screen. The names are the parts'
//! own (`toolbars`, `Properties`, a view's name) and their titles, in the language of the interface.
//!
//! The main window is pictured by egui's own screenshot, which eframe, the processor's window (`software`) and the tests'
//! harness all answer. A dialog or a floating palette in a window of its own on the desktop (`own_window.rs`, `popup.rs`) is
//! not: eframe drops the request there. Its shapes are drawn once more on the same card into a texture ([`offscreen`]), so it
//! comes whole even where another window lies over it.
//!
//! A picture is taken a few frames after it was asked for ([`SETTLE`]), so what the agent did just before is on it, and is cut,
//! made smaller and packed on a thread of its own: the window goes on. Nothing is written to disk here: the asking side has the
//! picture and writes it where it likes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{self, RenderState, wgpu};
use egui::{Color32, ColorImage, Context, Event, Id, Rect, UserData, Vec2, ViewportCommand, ViewportId, pos2, vec2};
use openarchistudio_core::bridge::{self, MAX_LINE, Shot};
use serde_json::{Value, json};

use crate::BimApp;

/// The frames the window draws between a request and its picture: what a command changed is laid out in the first, a dialog's own
/// window opens in the second, and its new letters are on the card in the third.
const SETTLE: u64 = 3;
/// How long the window has to give a picture once it is asked of it.
const DRAWN: Duration = Duration::from_secs(10);
/// What a reply line keeps for everything but the pictures.
const SLACK: usize = 64 << 10;

/// What a part of a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The main window, or one of its own that a palette or a view floats in, whole.
    Window,
    Bar,
    Palette,
    View,
    Dialog,
}

impl Kind {
    fn code(self) -> &'static str {
        match self {
            Kind::Window => "window",
            Kind::Bar => "bar",
            Kind::Palette => "palette",
            Kind::View => "view",
            Kind::Dialog => "dialog",
        }
    }
}

/// A part of a window, as the last frame drew it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub(crate) kind: Kind,
    /// What it is asked for by: the same in every language for a bar and a palette.
    pub(crate) name: String,
    /// What it is called on the screen.
    pub(crate) title: String,
    /// The window it stands in, and where in it, in points.
    pub(crate) viewport: ViewportId,
    pub(crate) rect: Rect,
    /// The view the tools work in.
    pub(crate) active: bool,
}

impl Part {
    pub(crate) fn new(kind: Kind, name: impl Into<String>, title: impl Into<String>, rect: Rect) -> Part {
        Part { kind, name: name.into(), title: title.into(), viewport: ViewportId::ROOT, rect, active: false }
    }

    pub(crate) fn active(mut self, active: bool) -> Part {
        self.active = active;
        self
    }

    /// Whether it is the same part, drawn in another pass or measured anew.
    fn same(&self, other: &Part) -> bool {
        (self.viewport, self.kind, &self.name) == (other.viewport, other.kind, &other.name)
    }

    fn called(&self, name: &str) -> bool {
        [&self.name, &self.title].iter().any(|n| n.to_lowercase() == name)
    }
}

fn parts_id() -> Id {
    Id::new("capture-parts")
}

/// The main window begins a frame: what the frame before drew is forgotten.
pub(crate) fn begin(ctx: &Context, title: &str) {
    let window = Part::new(Kind::Window, "window", title, ctx.viewport_rect());
    ctx.data_mut(|d| d.insert_temp(parts_id(), vec![window]));
}

/// A part of the window this is called in is drawn at its `rect`. Said again in the same frame (a dialog laid out, another
/// pass), it keeps its place in the order they are drawn in, with the new rectangle.
pub(crate) fn note(ctx: &Context, mut part: Part) {
    // Asked outside `data_mut`: the context's lock is held there.
    part.viewport = ctx.viewport_id();
    ctx.data_mut(|d| {
        let parts = d.get_temp_mut_or_default::<Vec<Part>>(parts_id());
        match parts.iter_mut().find(|p| p.same(&part)) {
            Some(known) => *known = part,
            None => parts.push(part),
        }
    });
}

/// A bar along an edge of the main window, by the same name in every language.
pub(crate) fn bar(ctx: &Context, name: &str, rect: Rect) {
    note(ctx, Part::new(Kind::Bar, name, name, rect));
}

/// A dialog, by its title.
pub(crate) fn dialog(ctx: &Context, title: &str, rect: Rect) {
    note(ctx, Part::new(Kind::Dialog, title, title, rect));
}

fn parts(ctx: &Context) -> Vec<Part> {
    ctx.data(|d| d.get_temp::<Vec<Part>>(parts_id())).unwrap_or_default()
}

/// The windows the parts stand in, the main one first.
fn viewports(parts: &[Part]) -> Vec<ViewportId> {
    let mut all = vec![ViewportId::ROOT];
    for p in parts {
        if !all.contains(&p.viewport) {
            all.push(p.viewport);
        }
    }
    all
}

/// The parts `of` names, one but for `all`, which is each window whole. An empty name is the main window; `dialog` the one in
/// front, `view` the active one; else a name or a title, whole or, when just one has it, in part.
fn choose(parts: &[Part], of: &str) -> Result<Vec<Part>, String> {
    let asked = of.trim().to_lowercase();
    let window = parts.iter().find(|p| p.kind == Kind::Window).ok_or("the window has not drawn a frame yet: ask again")?;
    match asked.as_str() {
        "" | "window" => return Ok(vec![window.clone()]),
        "all" => {
            // What is said first in a window of its own is the whole of it.
            let own = viewports(parts).into_iter().skip(1).filter_map(|v| parts.iter().find(|p| p.viewport == v).cloned());
            return Ok(std::iter::once(window.clone()).chain(own).collect());
        }
        "dialog" => {
            let front = parts.iter().rev().find(|p| p.kind == Kind::Dialog);
            return front.map(|p| vec![p.clone()]).ok_or_else(|| "no dialog is open".into());
        }
        "view" => {
            let views = || parts.iter().filter(|p| p.kind == Kind::View);
            let shown = views().find(|p| p.active).or_else(|| views().next_back());
            return shown.map(|p| vec![p.clone()]).ok_or_else(|| "no view is open".into());
        }
        _ => {}
    }
    if let Some(p) = parts.iter().rev().find(|p| p.called(&asked)) {
        return Ok(vec![p.clone()]);
    }
    let holds = |p: &&Part| p.name.to_lowercase().contains(&asked) || p.title.to_lowercase().contains(&asked);
    let mut near = parts.iter().filter(|p| p.kind != Kind::Window).filter(holds);
    match (near.next(), near.next()) {
        (Some(p), None) => Ok(vec![p.clone()]),
        _ => {
            let names: Vec<String> = parts.iter().map(|p| format!("`{}`", p.name)).collect();
            Err(format!("nothing on the screen is called `{}`; there are {}, and `all`, `dialog` and `view`", of.trim(), names.join(", ")))
        }
    }
}

/// What the last frame drew, as an agent reads it.
fn listed(parts: &[Part], pixels_per_point: f32) -> Value {
    let windows = viewports(parts);
    let row = |p: &Part| {
        let r = p.rect;
        json!({
            "name": p.name,
            "title": p.title,
            "kind": p.kind.code(),
            "window": windows.iter().position(|v| *v == p.viewport),
            "rect": [r.left().round(), r.top().round(), r.width().round(), r.height().round()],
            "active": p.active,
        })
    };
    json!({"pixels_per_point": pixels_per_point, "windows": windows.len(), "parts": parts.iter().map(row).collect::<Vec<_>>()})
}

/// What the app and its windows share while pictures are taken: a window of its own is drawn inside the main one's frame, by
/// code that has only the context.
#[derive(Default)]
struct Studio {
    /// The windows of their own to be drawn into a picture, by the number the picture is waited for by.
    wanted: Vec<(ViewportId, u64)>,
    card: Option<RenderState>,
    done: Vec<(u64, Result<Arc<ColorImage>, String>)>,
}

/// The number a main window's screenshot comes back with, so that nobody else's is taken for it.
struct Ticket(u64);

fn studio(ctx: &Context) -> Arc<Mutex<Studio>> {
    ctx.data_mut(|d| Arc::clone(d.get_temp_mut_or_default::<Arc<Mutex<Studio>>>(Id::new("capture-studio"))))
}

fn open(studio: &Mutex<Studio>) -> MutexGuard<'_, Studio> {
    studio.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last thing a window of its own does in its frame: gives its picture, when one is waited for.
pub(crate) fn finish(ctx: &Context) {
    let here = ctx.viewport_id();
    let studio = studio(ctx);
    // A pass egui throws away to lay the window out again is not what is shown.
    if !open(&studio).wanted.iter().any(|(v, _)| *v == here) || ctx.will_discard() {
        return;
    }
    let card = open(&studio).card.clone();
    let image =
        card.ok_or_else(|| "this window's drawing gives no picture".to_string()).and_then(|card| offscreen(ctx, &card)).map(Arc::new);
    let mut s = open(&studio);
    let (mine, rest) = std::mem::take(&mut s.wanted).into_iter().partition(|(v, _)| *v == here);
    s.wanted = rest;
    s.done.extend(Vec::into_iter(mine).map(|(_, n)| (n, image.clone())));
}

/// The main window's pictures that came with this frame's events.
fn collect(ctx: &Context) {
    let came: Vec<(u64, Arc<ColorImage>)> = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| {
                let Event::Screenshot { user_data, image, .. } = e else { return None };
                let ticket = user_data.data.as_ref()?.downcast_ref::<Ticket>()?;
                Some((ticket.0, Arc::clone(image)))
            })
            .collect()
    });
    if came.is_empty() {
        return;
    }
    let studio = studio(ctx);
    let mut s = open(&studio);
    for (n, image) in came {
        // The frame's events are read before the pass and in it.
        if !s.done.iter().any(|(known, _)| *known == n) {
            s.done.push((n, Ok(image)));
        }
    }
}

/// What this window has painted so far in its frame, drawn on `card` into a picture as big as the window.
fn offscreen(ctx: &Context, card: &RenderState) -> Result<ColorImage, String> {
    let (order, to_global) = ctx.memory(|m| (m.layer_ids().collect::<Vec<_>>(), m.to_global.clone()));
    let shapes = ctx.graphics(Clone::clone).drain(&order, &to_global);
    let scale = ctx.pixels_per_point();
    let size = (ctx.viewport_rect().size() * scale).round();
    let most = card.device.limits().max_texture_dimension_2d;
    if !size.is_finite() || size.min_elem() < 1.0 || size.max_elem() > most as f32 {
        return Err(format!("a window of {} x {} pixels gives no picture", size.x, size.y));
    }
    draw(ctx.tessellate(shapes, scale), [size.x as u32, size.y as u32], scale, card)
}

/// `primitives` drawn by egui's own renderer on `card`, with the textures it holds, into a picture of `size` pixels.
fn draw(primitives: Vec<egui::ClippedPrimitive>, size: [u32; 2], pixels_per_point: f32, card: &RenderState) -> Result<ColorImage, String> {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
    let swapped = match card.target_format {
        Rgba8Unorm | Rgba8UnormSrgb => false,
        Bgra8Unorm | Bgra8UnormSrgb => true,
        other => return Err(format!("the card draws the window in {other:?}, which gives no picture")),
    };
    let [width, height] = size;
    let extent = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
    let texture = card.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("window picture"),
        size: extent,
        mip_level_count: 1,
        // eframe's own, which the app doesn't change: one sample and no depth.
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: card.target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point };
    let mut encoder = card.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("window picture") });
    let mut commands = {
        let mut renderer = card.renderer.write();
        let commands = renderer.update_buffers(&card.device, &card.queue, &mut encoder, &primitives, &screen);
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("window picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            })
            .forget_lifetime();
        renderer.render(&mut pass, &primitives, &screen);
        commands
    };
    // A row of the buffer is a multiple of 256 bytes.
    let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = card.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("window picture"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        extent,
    );
    commands.push(encoder.finish());
    card.queue.submit(commands);
    let (tx, mapped) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    card.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("the card gave no picture: {e}"))?;
    mapped.recv().map_err(|e| e.to_string())?.map_err(|e| format!("the card gave no picture: {e}"))?;
    let bytes = buffer.slice(..).get_mapped_range().map_err(|e| format!("the card gave no picture: {e}"))?;
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for line in bytes.chunks_exact(row as usize) {
        pixels.extend(line.as_chunks::<4>().0.iter().take(width as usize).map(|p| {
            let (r, b) = if swapped { (p[2], p[0]) } else { (p[0], p[2]) };
            Color32::from_rgb(r, p[1], b)
        }));
    }
    Ok(ColorImage::new([width as usize, height as usize], pixels))
}

/// A picture on its way: what it is of, and the window's picture once it came.
struct Frame {
    number: u64,
    part: Part,
    image: Option<Arc<ColorImage>>,
}

enum Step {
    /// The window draws what was done before the request, from the frame it came in.
    Settling {
        since: u64,
    },
    Drawing {
        since: Instant,
        pixels_per_point: f32,
        frames: Vec<Frame>,
    },
}

/// A request for a picture, and where its reply goes.
pub(crate) struct Taking {
    shot: Shot,
    reply: Sender<String>,
    abandoned: Arc<AtomicBool>,
    asked: Instant,
    step: Step,
}

impl BimApp {
    /// The parts of the windows on the screen, for `Request::Windows`.
    pub(crate) fn windows_shown(&self, ctx: &Context) -> Value {
        listed(&parts(ctx), ctx.pixels_per_point())
    }

    /// Takes the picture `shot` asks for in the frames to come, and answers `reply` then.
    pub(crate) fn take_picture(&mut self, ctx: &Context, shot: Shot, reply: Sender<String>, abandoned: Arc<AtomicBool>) {
        let step = Step::Settling { since: ctx.cumulative_frame_nr() };
        self.takings.push(Taking { shot, reply, abandoned, asked: Instant::now(), step });
        ctx.request_repaint();
    }

    /// Once a frame, and before it: the pictures that were asked for go on.
    pub(crate) fn take_pictures(&mut self, ctx: &Context) {
        if self.takings.is_empty() {
            return;
        }
        collect(ctx);
        let hidden = ctx.input(|i| i.viewport().visible() == Some(false));
        for mut taking in std::mem::take(&mut self.takings) {
            if taking.abandoned.load(Ordering::SeqCst) {
                continue;
            }
            match self.further(ctx, &mut taking, hidden) {
                Ok(false) => self.takings.push(taking),
                Ok(true) => {}
                Err(e) => {
                    let _ = taking.reply.send(bridge::reply(Err(e)));
                }
            }
        }
        if !self.takings.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Takes one request a step on. True once its picture is on its way to whoever asked.
    fn further(&mut self, ctx: &Context, taking: &mut Taking, hidden: bool) -> Result<bool, String> {
        if hidden {
            return Err("the window is minimized or hidden, so it draws nothing: it has to be on the screen for a picture".into());
        }
        match &mut taking.step {
            Step::Settling { since } => {
                let drawn = ctx.cumulative_frame_nr().saturating_sub(*since) >= SETTLE;
                if !drawn || taking.asked.elapsed() < Duration::from_millis(taking.shot.wait_ms) {
                    return Ok(false);
                }
                let chosen = choose(&parts(ctx), taking.shot.of.as_deref().unwrap_or(""))?;
                let studio = studio(ctx);
                let mut frames = Vec::new();
                for part in chosen {
                    self.pictures += 1;
                    let number = self.pictures;
                    if part.viewport == ViewportId::ROOT {
                        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Screenshot(UserData::new(Ticket(number))));
                    } else {
                        let mut s = open(&studio);
                        s.card = self.card.state.clone();
                        s.wanted.push((part.viewport, number));
                    }
                    frames.push(Frame { number, part, image: None });
                }
                taking.step = Step::Drawing { since: Instant::now(), pixels_per_point: ctx.pixels_per_point(), frames };
                Ok(false)
            }
            Step::Drawing { since, pixels_per_point, frames } => {
                let studio = studio(ctx);
                for f in frames.iter_mut().filter(|f| f.image.is_none()) {
                    let mut s = open(&studio);
                    if let Some(i) = s.done.iter().position(|(n, _)| *n == f.number) {
                        f.image = Some(s.done.swap_remove(i).1?);
                    }
                }
                if frames.iter().any(|f| f.image.is_none()) {
                    if since.elapsed() < DRAWN {
                        return Ok(false);
                    }
                    let mut s = open(&studio);
                    s.wanted.retain(|(_, n)| !frames.iter().any(|f| f.number == *n));
                    return Err("the window gave no picture in time: it may have closed, or be hidden".into());
                }
                let (shot, reply, scale) = (taking.shot.clone(), taking.reply.clone(), *pixels_per_point);
                let frames: Vec<(Part, Arc<ColorImage>)> =
                    std::mem::take(frames).into_iter().filter_map(|f| Some((f.part, f.image?))).collect();
                // Packing a big window takes a good part of a second, which the window doesn't wait for.
                std::thread::Builder::new()
                    .name("window-picture".into())
                    .spawn(move || {
                        let _ = reply.send(bridge::reply(packed(&shot, &frames, scale)));
                    })
                    .map_err(|e| format!("no thread for the picture: {e}"))?;
                Ok(true)
            }
        }
    }
}

/// The reply: each picture cut to what was asked, no bigger than asked, as a PNG.
fn packed(shot: &Shot, frames: &[(Part, Arc<ColorImage>)], pixels_per_point: f32) -> Result<Value, String> {
    let mut pictures = Vec::new();
    let mut taken = 0;
    for (part, image) in frames {
        let rect = match shot.area {
            None => part.rect,
            Some([x, y, w, h]) => {
                let asked = Rect::from_min_size(part.rect.min + vec2(x as f32, y as f32), vec2(w as f32, h as f32));
                let within = asked.intersect(part.rect);
                if !within.is_positive() {
                    let Vec2 { x, y } = part.rect.size();
                    return Err(format!("the area lies outside `{}`, which is {x:.0} x {y:.0} points", part.name));
                }
                within
            }
        };
        let (size, rgba) = cut(image, rect * pixels_per_point).ok_or_else(|| format!("`{}` has no room on the screen", part.name))?;
        let (small, rgba) = shrunk(size, rgba, shot.max_size.unwrap_or(u32::MAX) as usize);
        let png = openarchistudio_core::render::rgba_png(small[0] as u32, small[1] as u32, &rgba)?;
        let png = openarchistudio_core::texture::base64(&png);
        taken += png.len();
        if taken + SLACK > MAX_LINE {
            return Err("the picture is too big for one reply: ask for a smaller `max_size`, or for an `area`".into());
        }
        pictures.push(json!({
            "name": part.name,
            "title": part.title,
            "kind": part.kind.code(),
            "width": small[0],
            "height": small[1],
            // How many of the picture's pixels a point is, to turn a place on it into an `area`.
            "pixels_per_point": pixels_per_point * small[0] as f32 / size[0] as f32,
            "pngBase64": png,
        }));
    }
    Ok(json!({ "pictures": pictures }))
}

/// The pixels of `image` in `rect` (in pixels), without transparency, and their size. None where the two don't meet.
fn cut(image: &ColorImage, rect: Rect) -> Option<([usize; 2], Vec<u8>)> {
    let whole = Rect::from_min_size(egui::Pos2::ZERO, vec2(image.size[0] as f32, image.size[1] as f32));
    let r = Rect::from_min_max(pos2(rect.min.x.round(), rect.min.y.round()), pos2(rect.max.x.round(), rect.max.y.round())).intersect(whole);
    if !r.is_positive() {
        return None;
    }
    let (x, y, w, h) = (r.min.x as usize, r.min.y as usize, r.width() as usize, r.height() as usize);
    let rows = image.pixels.chunks_exact(image.size[0]).skip(y).take(h);
    let rgba = rows.flat_map(|row| row.iter().skip(x).take(w)).flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
    Some(([w, h], rgba))
}

/// A picture no longer than `most` pixels on either side, each pixel the mean of those it stands for.
fn shrunk(size: [usize; 2], rgba: Vec<u8>, most: usize) -> ([usize; 2], Vec<u8>) {
    let [w, h] = size;
    let long = w.max(h);
    if long <= most || most == 0 {
        return (size, rgba);
    }
    let side = |n: usize| ((n as f64 * most as f64 / long as f64).round() as usize).clamp(1, most);
    let (nw, nh) = (side(w), side(h));
    let across = averaged(&rgba, w, h, nw, |x, y| (y * w + x) * 4);
    // Down the columns of what that gave, which stands row by row of the old height.
    let down = averaged(&across, h, nw, nh, |y, x| (y * nw + x) * 4);
    let mut out = vec![0; nw * nh * 4];
    for x in 0..nw {
        for y in 0..nh {
            let (from, to) = ((x * nh + y) * 4, (y * nw + x) * 4);
            out[to..to + 4].copy_from_slice(&down[from..from + 4]);
        }
    }
    ([nw, nh], out)
}

/// `lines` lines of `n` pixels each made of `into`, line after line; `at` says where a line's pixel stands in `from`.
fn averaged(from: &[u8], n: usize, lines: usize, into: usize, at: impl Fn(usize, usize) -> usize) -> Vec<u8> {
    let step = n as f64 / into as f64;
    let mut out = Vec::with_capacity(into * lines * 4);
    for line in 0..lines {
        for i in 0..into {
            let (a, b) = (i as f64 * step, ((i + 1) as f64 * step).min(n as f64));
            let mut sum = [0.0; 4];
            for p in a as usize..(b.ceil() as usize).min(n) {
                let share = b.min((p + 1) as f64) - a.max(p as f64);
                let from = &from[at(p, line)..];
                for (s, v) in sum.iter_mut().zip(from) {
                    *s += share * f64::from(*v);
                }
            }
            out.extend(sum.map(|s| (s / (b - a)).round() as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: Kind, name: &str, title: &str, viewport: ViewportId) -> Part {
        Part { viewport, ..Part::new(kind, name, title, Rect::from_min_size(pos2(10.0, 20.0), vec2(30.0, 40.0))) }
    }

    #[test]
    fn a_part_is_asked_for_by_its_name_its_title_or_what_it_is() {
        let own = ViewportId::from_hash_of("own");
        let parts = [
            part(Kind::Window, "window", "House", ViewportId::ROOT),
            part(Kind::Bar, "toolbars", "toolbars", ViewportId::ROOT),
            part(Kind::Palette, "Project Browser", "Навигатор", ViewportId::ROOT),
            part(Kind::View, "Level 1", "Floor Plan: Level 1", ViewportId::ROOT).active(true),
            part(Kind::View, "Level 2", "Floor Plan: Level 2", ViewportId::ROOT),
            part(Kind::Dialog, "Settings", "Settings", own),
            part(Kind::Dialog, "Color", "Color", ViewportId::from_hash_of("color")),
        ];
        let name = |of: &str| choose(&parts, of).map(|p| p.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join("+"));
        for (of, found) in [
            ("", "window"),
            ("window", "window"),
            ("all", "window+Settings+Color"),
            ("dialog", "Color"),
            ("view", "Level 1"),
            ("НАВИГАТОР", "Project Browser"),
            (" project browser ", "Project Browser"),
            ("Level 2", "Level 2"),
            ("floor plan: level 2", "Level 2"),
            ("browser", "Project Browser"),
        ] {
            assert_eq!(name(of).as_deref(), Ok(found), "{of}");
        }
        let vague = name("level").unwrap_err();
        assert!(vague.contains("`level`") && vague.contains("`Level 2`") && vague.contains("`toolbars`"), "{vague}");
        assert_eq!(choose(&parts[..3], "dialog"), Err("no dialog is open".into()));
        assert_eq!(choose(&parts[..3], "view"), Err("no view is open".into()));
        assert!(choose(&[], "").is_err());
        let list = listed(&parts, 1.5);
        assert_eq!((&list["windows"], &list["pixels_per_point"]), (&json!(3), &json!(1.5)));
        assert_eq!(
            list["parts"][5],
            json!({"name": "Settings", "title": "Settings", "kind": "dialog", "window": 1, "rect": [10.0, 20.0, 30.0, 40.0], "active": false})
        );
    }

    #[test]
    fn a_picture_is_cut_and_made_smaller_by_the_mean() {
        let grey = |v: u8| Color32::from_rgb(v, v, v);
        let image = ColorImage::new([4, 2], [0, 40, 80, 120, 40, 80, 120, 160].map(grey).to_vec());
        let red = |rgba: &[u8]| rgba.chunks(4).map(|p| p[0]).collect::<Vec<_>>();
        let (size, rgba) = cut(&image, Rect::from_min_max(pos2(1.0, 0.0), pos2(9.0, 1.0))).unwrap();
        assert_eq!((size, red(&rgba)), ([3, 1], vec![40, 80, 120]), "held to the picture");
        assert!(cut(&image, Rect::from_min_max(pos2(4.0, 0.0), pos2(9.0, 1.0))).is_none());
        let (size, rgba) = cut(&image, Rect::EVERYTHING.intersect(Rect::from_min_size(egui::Pos2::ZERO, vec2(4.0, 2.0)))).unwrap();
        assert_eq!(shrunk(size, rgba.clone(), 4), (size, rgba.clone()), "small enough already");
        let (small, mean) = shrunk(size, rgba, 2);
        assert_eq!((small, red(&mean)), ([2, 1], vec![40, 120]));
        assert!(mean.chunks(4).all(|p| p[3] == 255));
        // A size that does not divide: three pixels into two, each one and a half of them.
        let (small, mean) = shrunk([3, 1], [0, 90, 180].into_iter().flat_map(|v| [v, v, v, 255]).collect(), 2);
        assert_eq!((small, red(&mean)), ([2, 1], vec![30, 150]));
    }

    #[test]
    fn a_reply_holds_the_area_asked_for_and_says_when_it_lies_outside() {
        let image = Arc::new(ColorImage::filled([200, 200], Color32::from_rgb(9, 8, 7)));
        let frames = [(part(Kind::Dialog, "Color", "Color", ViewportId::ROOT), image)];
        let shot = |area| Shot { area, max_size: None, ..Shot::default() };
        let whole = packed(&shot(None), &frames, 2.0).unwrap();
        assert_eq!((&whole["pictures"][0]["width"], &whole["pictures"][0]["height"]), (&json!(60), &json!(80)));
        let some = packed(&Shot { max_size: Some(10), ..shot(Some([10.0, 0.0, 100.0, 20.0])) }, &frames, 2.0).unwrap();
        let some = &some["pictures"][0];
        assert_eq!((&some["width"], &some["height"], &some["pixels_per_point"]), (&json!(10), &json!(10), &json!(0.5)));
        let out = packed(&shot(Some([30.0, 0.0, 5.0, 5.0])), &frames, 2.0).unwrap_err();
        assert_eq!(out, "the area lies outside `Color`, which is 30 x 40 points");
    }
}
