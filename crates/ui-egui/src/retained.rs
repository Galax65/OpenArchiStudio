//! The 2D canvas's triangles kept on the card: made once by egui's own tessellator from the shapes `canvas::paint` makes, and drawn
//! by the sums and blending of egui's own shader, so a frame that changes nothing costs a draw call, and the pixels are the ones
//! egui would have drawn. Textured quads separate runs. A window without a card uses `canvas::paint`.
//!
//! While a view moves they are drawn moved, whole, until a worker's exact drawing and triangles replace them ([`make`], [`Retained::adopt`]).
use crate::canvas::{self, Place};
use eframe::egui_wgpu::{self, wgpu};
use egui::epaint::{self, TessellationOptions, Tessellator};
use egui::{Context, Painter};
use openarchistudio_core::model::Id;
use openarchistudio_core::render::Drawing;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// eframe's own default, which the app doesn't change: what egui's renderer draws with beside these.
const DITHERING: bool = true;
/// A vertex as epaint lays it out: position, texture position (unused) and colour.
const STRIDE: u64 = 20;
/// The shader's `Locals`.
const LOCALS: u64 = 32;

/// How the card draws what is kept: one for the window.
pub(crate) struct Pipeline {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    /// What draws a drawing while its view zooms: lines that stay sharp (`motion.rs`).
    motion: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl Pipeline {
    /// For a window drawing to `format`, as egui's renderer is made there.
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Pipeline {
        let shader = device.create_shader_module(wgpu::include_wgsl!("retained.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("canvas locals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(LOCALS),
                },
                count: None,
            }],
        });
        let shared = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("canvas"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let exact = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 16, shader_location: 2 },
        ];
        let moving = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 8, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 16, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 20, shader_location: 3 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 24, shader_location: 4 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 28, shader_location: 5 },
        ];
        let linear = format.is_srgb();
        let make = |label, vs, fs, stride, attributes: &[wgpu::VertexAttribute]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&shared),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    unclipped_depth: false,
                    conservative: false,
                    cull_mode: None,
                    front_face: wgpu::FrontFace::default(),
                    polygon_mode: wgpu::PolygonMode::default(),
                    strip_index_format: None,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState { alpha_to_coverage_enabled: false, count: 1, mask: !0 },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline =
            make("canvas", "vs_main", if linear { "fs_main_linear_framebuffer" } else { "fs_main_gamma_framebuffer" }, STRIDE, &exact);
        let motion = make(
            "canvas moving",
            "vs_motion",
            if linear { "fs_motion_linear_framebuffer" } else { "fs_motion_gamma_framebuffer" },
            crate::motion::STRIDE,
            &moving,
        );
        Pipeline { device: device.clone(), queue: queue.clone(), pipeline, motion, layout }
    }
}

/// Triangles on the card: a drawing's, as runs of its primitives' ([`Run`]), so a drawing that differs in a few keeps the rest.
pub(crate) struct Mesh {
    runs: Vec<Arc<Run>>,
    /// Vector runs before each textured quad, and the quad's primitive.
    pictures: Vec<(usize, usize)>,
    /// Each run's first primitive in the drawing.
    starts: Vec<u32>,
    pub locals: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Whether every run that draws has the motion shader's mesh: what is drawn while its view zooms; else the triangles, scaled.
    motion: bool,
}

/// The triangles of a run of a drawing's primitives, cut where a primitive's hash says, so that an edit's primitives change only
/// the runs they are in and the next drawing keeps the rest ([`cuts`]).
struct Run {
    /// Its primitives', owners' and parts' hash, and how many.
    hash: u64,
    len: u32,
    /// Its vertices, indices and their count; none, it draws nothing.
    triangles: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    /// The same as the motion shader draws them while the view zooms.
    motion: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    /// Each primitive that drew anything, of its element: its index from the run's first, its first vertex, its vertices and
    /// its indices.
    pieces: Vec<(Id, Piece)>,
}

/// Primitives a run holds at the least, on average and at the most: runs are cut after a primitive whose hash is a multiple of
/// `CUT`, so where they are cut moves with what is drawn, not with where it is in the drawing.
const LEAST: usize = 256;
const CUT: u64 = 1024;
const MOST: usize = 4096;

/// The buffers of `vertices` and `indices` on the card: none where there are none, or they are more than a buffer holds.
fn buffers<V: bytemuck::Pod>(
    pipeline: &Pipeline,
    label: &str,
    vertices: &[V],
    stride: u64,
    indices: &[u32],
) -> Option<(wgpu::Buffer, wgpu::Buffer, u32)> {
    let device = &pipeline.device;
    let limit = device.limits().max_buffer_size;
    let count = u32::try_from(indices.len()).ok()?;
    if indices.is_empty() || (vertices.len() as u64 * stride).max(indices.len() as u64 * 4) > limit {
        return None;
    }
    // Fill each run on creation. Reserve queue writes for later retinting,
    // instead of staging every new vertex and index on the window's queue.
    use wgpu::util::DeviceExt;
    let buffer = |what: &str, contents, usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} {what}")),
            contents,
            usage: usage | wgpu::BufferUsages::COPY_DST,
        })
    };
    let v = buffer("vertices", bytemuck::cast_slice(vertices), wgpu::BufferUsages::VERTEX);
    let i = buffer("indices", bytemuck::cast_slice(indices), wgpu::BufferUsages::INDEX);
    Some((v, i, count))
}

impl Mesh {
    /// `runs`, one after another, from primitive `starts` of the drawing, drawn with the window's locals.
    fn new(pipeline: &Pipeline, runs: Vec<Arc<Run>>, starts: Vec<u32>) -> Mesh {
        let locals = pipeline.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("canvas locals"),
            size: LOCALS,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = pipeline.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("canvas locals"),
            layout: &pipeline.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: locals.as_entire_binding() }],
        });
        let motion = runs.iter().all(|r| r.triangles.is_none() || r.motion.is_some());
        Mesh { runs, starts, locals, group, motion, pictures: Vec::new() }
    }
}

struct Draw {
    pipeline: Arc<Pipeline>,
    mesh: Arc<Mesh>,
    runs: std::ops::Range<usize>,
    /// How far they are scaled and then moved from where they were made, points.
    k: f32,
    moved: egui::Vec2,
}

impl egui_wgpu::CallbackTrait for Draw {
    fn prepare(
        &self,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        _: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        // As egui's renderer works out its own.
        let (w, h) = (screen.size_in_pixels[0] as f32 / screen.pixels_per_point, screen.size_in_pixels[1] as f32 / screen.pixels_per_point);
        let mut locals = [0u8; LOCALS as usize];
        locals[0..4].copy_from_slice(&w.to_ne_bytes());
        locals[4..8].copy_from_slice(&h.to_ne_bytes());
        locals[8..12].copy_from_slice(&u32::from(DITHERING).to_ne_bytes());
        locals[12..16].copy_from_slice(&self.k.to_ne_bytes());
        locals[16..20].copy_from_slice(&self.moved.x.to_ne_bytes());
        locals[20..24].copy_from_slice(&self.moved.y.to_ne_bytes());
        locals[24..28].copy_from_slice(&screen.pixels_per_point.to_ne_bytes());
        queue.write_buffer(&self.mesh.locals, 0, &locals);
        Vec::new()
    }

    fn paint(&self, info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, _: &egui_wgpu::CallbackResources) {
        // egui narrows the viewport to the callback's rect; the vertices are of the whole screen, and its scissor is the clip.
        pass.set_viewport(0.0, 0.0, info.screen_size_px[0] as f32, info.screen_size_px[1] as f32, 0.0, 1.0);
        pass.set_bind_group(0, &self.mesh.group, &[]);
        // Zoomed, the lines that stay sharp; else (still, or panned by whole points) egui's own triangles, exact. Run after run, in
        // the drawing's order: what a draw call draws is blended in order, and so are the draw calls.
        let zoomed = self.mesh.motion && self.k != 1.0;
        pass.set_pipeline(if zoomed { &self.pipeline.motion } else { &self.pipeline.pipeline });
        for run in &self.mesh.runs[self.runs.clone()] {
            let Some((vertices, indices, count)) = (if zoomed { &run.motion } else { &run.triangles }) else { continue };
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*count, 0, 0..1);
        }
    }
}

/// All but the drawing that the triangles depend on: what a frame or a worker makes them for.
#[derive(Clone, Copy)]
pub(crate) struct Look {
    paper_scale: Option<f32>,
    origin: egui::Pos2,
    clip: egui::Rect,
    pixels_per_point: f32,
    options: TessellationOptions,
    dark: bool,
    /// The paper's colour the user picked, which `canvas::color` paints the drawing's white in.
    ground: Option<egui::Color32>,
    thin: bool,
    hide: Option<Id>,
}

impl Look {
    /// A canvas whose top left is `origin`, painted through `p`.
    pub(crate) fn now(ctx: &Context, p: &Painter, origin: egui::Pos2, hide: Option<Id>, thin: bool) -> Look {
        Look {
            paper_scale: None,
            origin,
            clip: p.clip_rect(),
            pixels_per_point: ctx.pixels_per_point(),
            options: ctx.tessellation_options(|o| *o),
            dark: crate::style::canvas_dark(),
            ground: crate::style::canvas_ground(),
            thin,
            hide,
        }
    }

    /// Whether triangles of this look, wherever they were made, are those of `o`.
    fn same_ink(&self, o: &Look) -> bool {
        self.pixels_per_point == o.pixels_per_point
            && self.options == o.options
            && (self.dark, self.ground, self.thin, self.hide) == (o.dark, o.ground, o.thin, o.hide)
    }

    pub(crate) fn shifted(mut self, by: egui::Vec2) -> Self {
        self.origin += by;
        self
    }

    fn covers(&self, o: &Look) -> bool {
        self.origin == o.origin && self.reach().contains_rect(o.clip)
    }

    fn same_place(&self, o: &Look) -> bool {
        self.origin == o.origin && self.clip == o.clip
    }

    pub(crate) fn paper(mut self, scale: f32) -> Self {
        self.paper_scale = Some(scale);
        self
    }

    fn place(&self) -> Place {
        Place { origin: self.origin, k: self.paper_scale.unwrap_or(1.), paper: self.paper_scale.is_some(), hide: self.hide }
    }

    /// How far round the canvas triangles are made: half of it again each way, so a pan shows what is there before the exact drawing
    /// comes. What lies past the clip is cut by the scissor, so the pixels on the canvas don't change.
    fn reach(&self) -> egui::Rect {
        if self.paper_scale.is_some() { egui::Rect::EVERYTHING } else { self.clip.expand2(self.clip.size() / 2.0) }
    }
}

/// All that what is kept depends on.
#[derive(Clone)]
struct Key {
    drawing: Arc<Drawing>,
    look: Look,
}

enum Kept {
    /// It draws nothing.
    Nothing,
    Mesh(Arc<Mesh>, Tinted),
    /// More than the card's buffers hold: today's path.
    TooBig,
}

/// Each element's place among what is kept, and how it is tinted now: a change of tint writes its vertices where they are, so it stays
/// in its place in the drawing's order and costs its own triangles.
struct Tinted {
    /// Each primitive that drew anything, of its element: its first vertex, its vertices and its indices.
    pieces: Vec<(Id, Piece)>,
    /// `pieces` by element, once a few tints have asked: a drawing panned past is never tinted.
    owned: Option<HashMap<Id, Vec<Piece>>>,
    /// How many tints have asked.
    asked: u32,
    selected: Vec<Id>,
    hovered: Option<Id>,
}

#[derive(Clone, Copy)]
struct Piece {
    /// Its primitive in the drawing (in a [`Run`], from the run's first).
    prim: u32,
    /// The run it is in, and its first vertex there.
    run: u32,
    first: u32,
    vertices: u32,
    indices: u32,
}

/// One canvas's kept triangles, of the last frame that drew it.
#[derive(Default)]
pub(crate) struct Retained {
    kept: Option<(Key, Kept)>,
    placing: Option<Placement>,
    dragging: bool,
    #[cfg(test)]
    pub(crate) built: u64,
    #[cfg(test)]
    pub(crate) retinted: u64,
    /// How many runs the last drawing made kept of the one before.
    #[cfg(test)]
    pub(crate) runs_kept: usize,
}

/// A copy of a canvas makes its own: tints are written into the buffers, which two canvases can't share.
impl Clone for Retained {
    fn clone(&self) -> Self {
        Retained::default()
    }
}

/// A dock resize leaves the plan intact. Only the screen-space snapping of
/// its triangles needs finishing at the new origin after the pointer is up.
struct Placement {
    key: Key,
    worker: crate::view_worker::Latest<(), Made>,
}

impl Retained {
    pub(crate) fn placing(&self) -> bool {
        self.placing.is_some()
    }

    pub(crate) fn stop_placing(&mut self) {
        self.placing = None;
        self.dragging = false;
    }

    pub(crate) fn align(&mut self, ctx: &Context, pipeline: &Arc<Pipeline>, d: &Arc<Drawing>, mut look: Look, shift: egui::Vec2) {
        look.origin += shift;
        let same = |key: &Key| Arc::ptr_eq(&key.drawing, d) && key.look.same_ink(&look);
        if !matches!(&self.kept, Some((key, _)) if same(key) && !key.look.covers(&look)) {
            self.stop_placing();
            return;
        }
        self.dragging = ctx.input(|i| i.pointer.any_down());
        if self.dragging {
            self.placing = None;
            return;
        }
        if !self.placing.as_ref().is_some_and(|p| same(&p.key) && p.key.look.same_place(&look)) {
            let key = Key { drawing: Arc::clone(d), look };
            let (selected, hovered) = self.tints();
            let (pipeline, drawing, wake) = (Arc::clone(pipeline), Arc::clone(d), ctx.clone());
            let worker = crate::view_worker::Latest::new(
                move |(), cancel| make(&pipeline, Arc::clone(&drawing), look, &selected, hovered, &|| cancel.cancelled()),
                move || wake.request_repaint(),
            );
            worker.request(());
            self.placing = Some(Placement { key, worker });
        }
        if let Some(p) = &self.placing {
            if let Some(made) = p.worker.take() {
                self.adopt(made);
            } else if p.worker.take_error().is_some() || p.worker.start().is_err() {
                // A failed worker falls back to the regular painter at the exact position.
                *self = Self::default();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    /// Draws `d` through `p`, where `at` puts it, on a canvas whose top left is `base`, as [`canvas::paint`] would, from what is kept.
    /// Put anywhere else than its own place, what is kept of `d` is drawn moved rather than made again. False where it can't, and nothing is drawn.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        &mut self,
        ctx: &Context,
        pipeline: &Arc<Pipeline>,
        p: &Painter,
        at: Place,
        base: egui::Pos2,
        d: &Arc<Drawing>,
        selected: &[Id],
        hovered: Option<Id>,
        thin: bool,
    ) -> bool {
        self.paint_layers(ctx, pipeline, p, at, base, d, selected, hovered, thin, &[])
    }

    /// Keep a plan's vector runs even with pictures between them. The same painter
    /// as the immediate path places and tints each quad, in exact painter's order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_layers(
        &mut self,
        ctx: &Context,
        pipeline: &Arc<Pipeline>,
        p: &Painter,
        at: Place,
        base: egui::Pos2,
        d: &Arc<Drawing>,
        selected: &[Id],
        hovered: Option<Id>,
        thin: bool,
        pictures: &[egui::TextureId],
    ) -> bool {
        if at.paper || p.opacity() != 1.0 {
            return false;
        }
        let moved = at.k != 1.0 || at.origin != base || self.dragging || self.placing();
        let look = Look::now(ctx, p, if at.k == 1.0 { at.origin } else { base }, at.hide, thin);
        let holds = |old: &Key| Arc::ptr_eq(&old.drawing, d) && old.look.same_ink(&look) && (moved || old.look.covers(&look));
        // Only the tints changed: the same triangles, their colours written where they are.
        if let Some((old, Kept::Mesh(mesh, tinted))) = &mut self.kept
            && holds(old)
            && (tinted.selected != selected || tinted.hovered != hovered)
        {
            let _retinted = retint(pipeline, old, mesh, tinted, selected, hovered);
            #[cfg(test)]
            if _retinted {
                self.retinted += 1;
            }
        }
        if !self.kept.as_ref().is_some_and(|(old, kept)| holds(old) && tints_hold(kept, selected, hovered)) {
            let key = Key { drawing: Arc::clone(d), look };
            let source = self.reuse().filter(|old| old.matches(&key.look));
            self.kept = None;
            let kept = build(pipeline, &key, selected, hovered, &|| false, source.as_ref()).unwrap_or(Kept::Nothing);
            #[cfg(test)]
            if let (Some(old), Kept::Mesh(new, _)) = (&source, &kept) {
                self.runs_kept = new.runs.iter().filter(|r| old.runs.iter().any(|o| Arc::ptr_eq(r, o))).count();
            }
            self.kept = Some((key, kept));
            #[cfg(test)]
            {
                self.built += 1;
            }
        }
        let Some((old, kept)) = self.kept.as_ref() else {
            return false;
        };
        draw_layers(pipeline, p, at, d, selected, hovered, thin, pictures, old, kept)
    }

    /// What a worker made takes the place of what is kept.
    pub(crate) fn adopt(&mut self, made: Made) {
        self.stop_placing();
        self.kept = Some((made.key, made.kept));
    }

    pub(crate) fn reuse(&self) -> Option<Reuse> {
        let (key, kept) = self.kept.as_ref()?;
        Reuse::of(key, kept)
    }

    /// The tints what is kept shows, for what's made next to start from.
    pub(crate) fn tints(&self) -> (Vec<Id>, Option<Id>) {
        match &self.kept {
            Some((_, Kept::Mesh(_, tinted))) => (tinted.selected.clone(), tinted.hovered),
            _ => (Vec::new(), None),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_layers(
    pipeline: &Arc<Pipeline>,
    p: &Painter,
    at: Place,
    d: &Arc<Drawing>,
    selected: &[Id],
    hovered: Option<Id>,
    thin: bool,
    pictures: &[egui::TextureId],
    old: &Key,
    kept: &Kept,
) -> bool {
    let scale = at.k / old.look.paper_scale.unwrap_or(1.0);
    match kept {
        Kept::Mesh(mesh, _) => {
            if pictures.len() != mesh.pictures.len() {
                return false;
            }
            let vectors = |runs: std::ops::Range<usize>| {
                if runs.is_empty() {
                    return;
                }
                let draw = Draw {
                    pipeline: Arc::clone(pipeline),
                    mesh: Arc::clone(mesh),
                    runs,
                    k: scale,
                    moved: at.origin - old.look.origin * scale,
                };
                p.add(egui_wgpu::Callback::new_paint_callback(p.clip_rect(), draw));
            };
            let mut first = 0;
            if !pictures.is_empty() {
                let set = selected.iter().copied().collect();
                let mut textures = pictures.iter();
                for &(end, i) in &mesh.pictures {
                    vectors(first..end);
                    canvas::paint_prim(
                        &mut |shape| {
                            p.add(shape);
                        },
                        p.clip_rect(),
                        at,
                        (&d.prims[i], d.owners[i], d.parts[i]),
                        &set,
                        hovered,
                        thin,
                        &mut textures,
                    );
                    first = end;
                }
            }
            vectors(first..mesh.runs.len());
            true
        }
        Kept::Nothing => true,
        _ => false,
    }
}

/// A sheet's vectors live in paper coordinates between pans. Build the exact
/// zoom on a worker once the wheel stops (BIMCraft 9db95e1764, MIT).
#[derive(Default)]
pub(crate) struct Sheet {
    worker: Option<crate::view_worker::Latest<SheetJob, Made>>,
    requested: Option<Look>,
    current: Option<Made>,
    motion: Option<(f32, egui::Pos2, f64)>,
}

struct SheetJob {
    pipeline: Arc<Pipeline>,
    drawing: Arc<Drawing>,
    look: Look,
    selected: Vec<Id>,
    hovered: Option<Id>,
}

impl Sheet {
    pub(crate) fn reuse(&self) -> Option<Reuse> {
        let made = self.current.as_ref()?;
        Reuse::of(&made.key, &made.kept)
    }

    pub(crate) fn adopt(&mut self, made: Made) {
        self.requested = Some(made.key.look);
        self.current = Some(made);
    }

    /// Keep a finished frame, never a worker or its queued model, for undo.
    pub(crate) fn take_frame(&mut self) -> Option<Made> {
        self.current.take()
    }

    pub(crate) fn busy(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.busy())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        &mut self,
        ctx: &Context,
        pipeline: &Arc<Pipeline>,
        p: &Painter,
        at: Place,
        d: &Arc<Drawing>,
        selected: &[Id],
        hovered: Option<Id>,
        thin: bool,
        pictures: &[egui::TextureId],
    ) -> bool {
        if p.opacity() != 1.0 || !at.k.is_finite() || at.k <= 0.0 {
            return false;
        }
        let look = Look::now(ctx, p, at.origin, at.hide, thin).paper(at.k);
        let now = ctx.input(|i| i.time);
        if self.motion.is_some_and(|(k, origin, _)| k != at.k || origin != at.origin) {
            self.motion = Some((at.k, at.origin, now));
        }
        let (_, _, since) = *self.motion.get_or_insert((at.k, at.origin, now - 1.));
        let delay = 0.12 - (now - since);
        let worker = self.worker.get_or_insert_with(|| {
            let wake = ctx.clone();
            crate::view_worker::Latest::new(
                |job: SheetJob, cancel| make(&job.pipeline, job.drawing, job.look, &job.selected, job.hovered, &|| cancel.cancelled()),
                move || wake.request_repaint(),
            )
        });
        if let Some(done) = worker.take()
            && Arc::ptr_eq(&done.key.drawing, d)
        {
            self.current = Some(done);
        }
        if worker.take_error().is_some() {
            self.requested = None;
        }
        let mut paint = false;
        let mut need_tint = false;
        if let Some(made) = &mut self.current
            && Arc::ptr_eq(&made.key.drawing, d)
            && made.key.look.same_ink(&look)
        {
            if let Kept::Mesh(mesh, tinted) = &mut made.kept
                && (tinted.selected != selected || tinted.hovered != hovered)
            {
                need_tint = !retint(pipeline, &made.key, mesh, tinted, selected, hovered);
            }
            if !need_tint {
                paint = draw_layers(pipeline, p, at, d, selected, hovered, thin, pictures, &made.key, &made.kept);
            }
        }
        // A whole viewport can change tint as a pan begins. Rebuild that
        // immediately, even while the exact position and scale can wait.
        let urgent = need_tint && !worker.busy();
        if delay > 0. && !urgent && self.current.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay.min(0.12)));
        } else if urgent
            || self.requested.as_ref().is_none_or(|old| {
                !old.same_ink(&look) || old.paper_scale != look.paper_scale || (old.origin != look.origin && !worker.busy())
            })
        {
            self.requested = Some(look);
            worker.request(SheetJob { pipeline: Arc::clone(pipeline), drawing: Arc::clone(d), look, selected: selected.to_vec(), hovered });
        }
        // A shared queue may have been full. Keep trying without replacing its pending input.
        if worker.start().is_err() {
            self.requested = None;
        }
        if worker.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(75));
        }
        paint
    }
}

/// A drawing's triangles, made away from the interface's thread.
pub(crate) struct Made {
    key: Key,
    kept: Kept,
}

/// An immutable source of runs for a worker. A frame kept for undo and a
/// worker building its successor must never see each other's selection writes.
pub(crate) struct Reuse {
    key: Key,
    runs: Vec<Arc<Run>>,
    starts: Vec<u32>,
    selected: Vec<Id>,
    hovered: Option<Id>,
}

impl Reuse {
    fn of(key: &Key, kept: &Kept) -> Option<Self> {
        let Kept::Mesh(mesh, tinted) = kept else { return None };
        // Clone the run handles, not the mesh. Paint callbacks can still own
        // that mesh without sharing a run with another revision.
        Some(Self {
            key: key.clone(),
            runs: mesh.runs.clone(),
            starts: mesh.starts.clone(),
            selected: tinted.selected.clone(),
            hovered: tinted.hovered,
        })
    }

    fn matches(&self, look: &Look) -> bool {
        let old = &self.key.look;
        old.same_ink(look) && old.same_place(look) && old.paper_scale == look.paper_scale
    }

    pub(crate) fn make(
        &self,
        pipeline: &Pipeline,
        drawing: Arc<Drawing>,
        look: Look,
        selected: &[Id],
        hovered: Option<Id>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Made> {
        let key = Key { drawing, look };
        let kept = build(pipeline, &key, selected, hovered, cancelled, self.matches(&look).then_some(self))?;
        Some(Made { key, kept })
    }

    pub(crate) fn small(&self) -> bool {
        self.runs
            .iter()
            .flat_map(|r| r.triangles.iter().chain(&r.motion))
            .map(|(vertices, indices, _)| vertices.size() + indices.size())
            .sum::<u64>()
            <= 96 << 20
    }
}

/// `drawing`'s triangles on the card, for [`Retained::adopt`]; none for what stays on `canvas::paint`, or when `cancelled`.
pub(crate) fn make(
    pipeline: &Pipeline,
    drawing: Arc<Drawing>,
    look: Look,
    selected: &[Id],
    hovered: Option<Id>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Made> {
    let key = Key { drawing, look };
    let kept = build(pipeline, &key, selected, hovered, cancelled, None)?;
    Some(Made { key, kept })
}

/// Whether what is kept shows these tints. What draws nothing has none to show; what the card couldn't hold is drawn by `canvas::paint`.
fn tints_hold(kept: &Kept, selected: &[Id], hovered: Option<Id>) -> bool {
    match kept {
        Kept::Mesh(_, tinted) => tinted.selected == selected && tinted.hovered == hovered,
        Kept::Nothing | Kept::TooBig => true,
    }
}

/// Each primitive's hash, of what it paints, whose it is and what part: what [`cuts`] cuts runs by, and what finds a run kept.
fn hashes(d: &Drawing) -> Vec<u64> {
    use rayon::prelude::*;
    use std::hash::{Hash, Hasher};
    (0..d.prims.len())
        .into_par_iter()
        .with_min_len(1024)
        .map(|i| {
            let mut h = std::hash::DefaultHasher::new();
            if let Some(prim) = d.prims.get(i) {
                prim.hash_paint(&mut h);
            }
            d.owners.get(i).hash(&mut h);
            d.parts.get(i).hash(&mut h);
            h.finish()
        })
        .collect()
}

/// Where a drawing's primitives are cut into runs: after one whose hash is a multiple of [`CUT`], once a run holds [`LEAST`], and
/// at [`MOST`]. Cut by what is drawn, an edit's primitives change the runs they are in and leave where the others are cut.
fn cuts(hashes: &[u64], d: &Drawing, pictures: &mut Vec<(usize, usize)>) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start = 0;
    for (i, h) in hashes.iter().enumerate() {
        if matches!(d.prims.get(i), Some(openarchistudio_core::render::Prim::Image { .. })) {
            if start < i {
                runs.push(start..i);
            }
            pictures.push((runs.len(), i));
            start = i + 1;
            continue;
        }
        let len = i + 1 - start;
        if (len >= LEAST && h % CUT == 0) || len >= MOST {
            runs.push(start..i + 1);
            start = i + 1;
        }
    }
    if start < hashes.len() {
        runs.push(start..hashes.len());
    }
    runs
}

/// A run's hash: of its primitives' hashes.
fn run_hash(hashes: &[u64]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::hash::DefaultHasher::new();
    hashes.iter().for_each(|x| h.write_u64(*x));
    h.finish()
}

/// Whether primitives `a` of drawing `d` are `b` of `e` to the bit, whose they are and what part.
fn same_run(d: &Drawing, a: std::ops::Range<usize>, e: &Drawing, b: std::ops::Range<usize>) -> bool {
    a.len() == b.len()
        && a.zip(b).all(|(i, j)| {
            d.owners.get(i) == e.owners.get(j)
                && d.parts.get(i) == e.parts.get(j)
                && matches!((d.prims.get(i), e.prims.get(j)), (Some(x), Some(y)) if x.same_as(y))
        })
}

/// Keep identical runs only if they also keep their selection and hover colours.
fn build(
    pipeline: &Pipeline,
    key: &Key,
    selected: &[Id],
    hovered: Option<Id>,
    cancelled: &(dyn Fn() -> bool + Sync),
    again: Option<&Reuse>,
) -> Option<Kept> {
    use rayon::prelude::*;
    let d = &key.drawing;
    let (at, reach, look) = (key.look.place(), key.look.reach(), &key.look);
    let set: HashSet<Id> = selected.iter().copied().collect();
    let hashes = hashes(d);
    let mut pictures = Vec::new();
    let ranges = cuts(&hashes, d, &mut pictures);
    // The runs kept: each of another drawing's found by its hash and length, and checked to the bit.
    let mut found: Vec<Option<Arc<Run>>> = vec![None; ranges.len()];
    if let Some(mesh) = again {
        let mut changed: HashSet<Id> = mesh.selected.iter().copied().collect::<HashSet<_>>().symmetric_difference(&set).copied().collect();
        if mesh.hovered != hovered {
            changed.extend(mesh.hovered);
            changed.extend(hovered);
        }
        let mut by: HashMap<(u64, u32), Vec<usize>> = HashMap::new();
        for (r, run) in mesh.runs.iter().enumerate() {
            if !changed.is_empty() && run.pieces.iter().any(|(id, _)| changed.contains(id)) {
                continue;
            }
            by.entry((run.hash, run.len)).or_default().push(r);
        }
        // Each run's kept twin, compared to the bit on every core; then each kept run given to one run only.
        let twins: Vec<Vec<usize>> = ranges
            .par_iter()
            .map(|range| {
                let hash = run_hash(&hashes[range.clone()]);
                by.get(&(hash, range.len() as u32)).map_or_else(Vec::new, |candidates| {
                    candidates
                        .iter()
                        .copied()
                        .filter(|&r| {
                            let from = mesh.starts[r] as usize;
                            same_run(&mesh.key.drawing, from..from + range.len(), d, range.clone())
                        })
                        .collect()
                })
            })
            .collect();
        let mut given = HashSet::new();
        for (k, twins) in twins.into_iter().enumerate() {
            if let Some(r) = twins.into_iter().find(|r| given.insert(*r)) {
                found[k] = Some(Arc::clone(&mesh.runs[r]));
            }
        }
    }
    let made: Vec<Option<Arc<Run>>> = ranges
        .par_iter()
        .zip(found)
        .map(|(range, found)| {
            if let Some(run) = found {
                return Some(run);
            }
            if cancelled() {
                return None;
            }
            // The canvas's look is kept per thread, and this may be another.
            crate::style::set_canvas(look.dark, look.ground);
            // The shapes `canvas::paint` makes hold no circles or text, the only things that read the two last.
            let mut tessellator = Tessellator::new(look.pixels_per_point, look.options, [1, 1], Vec::new());
            tessellator.set_clip_rect(reach);
            let (mut mesh, mut pieces, mut motion) = (epaint::Mesh::default(), Vec::new(), crate::motion::Mesh::default());
            for i in range.clone() {
                let (Some(prim), Some(owner), Some(part)) = (d.prims.get(i), d.owners.get(i), d.parts.get(i)) else { continue };
                let (first, indices) = (mesh.vertices.len(), mesh.indices.len());
                // The same shapes, as the motion shader draws them while the view zooms.
                let out = &mut |shape: epaint::Shape, pen| {
                    motion.add(&shape, pen);
                    tessellator.tessellate_shape(shape, &mut mesh)
                };
                canvas::paint_with_pens(out, reach, at, (prim, *owner, *part), &set, hovered, look.thin, &mut [].iter());
                if let Some(id) = owner
                    && mesh.vertices.len() > first
                {
                    let piece = Piece {
                        prim: (i - range.start) as u32,
                        run: 0,
                        first: first as u32,
                        vertices: (mesh.vertices.len() - first) as u32,
                        indices: (mesh.indices.len() - indices) as u32,
                    };
                    pieces.push((*id, piece));
                }
            }
            let triangles = buffers(pipeline, "canvas", &mesh.vertices, STRIDE, &mesh.indices);
            // More than a buffer holds: not drawn here at all.
            if triangles.is_none() && !mesh.indices.is_empty() {
                return None;
            }
            let motion = buffers(pipeline, "canvas motion", &motion.vertices, crate::motion::STRIDE, &motion.indices);
            Some(Arc::new(Run { hash: run_hash(&hashes[range.clone()]), len: range.len() as u32, triangles, motion, pieces }))
        })
        .collect();
    if cancelled() {
        return None;
    }
    let Some(runs) = made.into_iter().collect::<Option<Vec<Arc<Run>>>>() else { return Some(Kept::TooBig) };
    if pictures.is_empty() && runs.iter().all(|run| run.triangles.is_none()) {
        return Some(Kept::Nothing);
    }
    let starts: Vec<u32> = ranges.iter().map(|r| r.start as u32).collect();
    let pieces = runs
        .iter()
        .zip(&starts)
        .enumerate()
        .flat_map(|(r, (run, start))| {
            run.pieces.iter().map(move |(id, piece)| (*id, Piece { prim: piece.prim + start, run: r as u32, ..*piece }))
        })
        .collect();
    let mut mesh = Mesh::new(pipeline, runs, starts);
    mesh.pictures = pictures;
    Some(Kept::Mesh(Arc::new(mesh), Tinted { pieces, owned: None, asked: 0, selected: selected.to_vec(), hovered }))
}

/// `tinted` brought to `selected` and `hovered`, each element whose tint changes tessellated again and written where it is.
/// False when that can't be done (most of the drawing changes, or its triangles came out otherwise): make it again.
fn retint(pipeline: &Pipeline, key: &Key, mesh: &Mesh, tinted: &mut Tinted, selected: &[Id], hovered: Option<Id>) -> bool {
    #[derive(PartialEq)]
    enum Tint {
        Selected,
        Hovered,
        Plain,
    }
    let (was, now): (HashSet<Id>, HashSet<Id>) = (tinted.selected.iter().copied().collect(), selected.iter().copied().collect());
    let tint = |id: Id, set: &HashSet<Id>, over: Option<Id>| {
        if set.contains(&id) {
            Tint::Selected
        } else if over == Some(id) {
            Tint::Hovered
        } else {
            Tint::Plain
        }
    };
    let touched = was.iter().chain(&now).copied().chain(tinted.hovered).chain(hovered).collect::<HashSet<Id>>();
    let changed: Vec<Id> = touched.into_iter().filter(|id| tint(*id, &was, tinted.hovered) != tint(*id, &now, hovered)).collect();
    let d = &key.drawing;
    // Each element's pieces, kept once a few tints have asked: the first tints after a drawing (an edit's) find theirs alone.
    tinted.asked += 1;
    if tinted.owned.is_none() && tinted.asked > 2 {
        let mut owned: HashMap<Id, Vec<Piece>> = HashMap::new();
        for (id, piece) in &tinted.pieces {
            owned.entry(*id).or_default().push(*piece);
        }
        tinted.owned = Some(owned);
    }
    let found: HashMap<Id, Vec<Piece>>;
    let owned = match &tinted.owned {
        Some(owned) => owned,
        None => {
            let mut some: HashMap<Id, Vec<Piece>> = changed.iter().map(|id| (*id, Vec::new())).collect();
            for (id, piece) in &tinted.pieces {
                if let Some(pieces) = some.get_mut(id) {
                    pieces.push(*piece);
                }
            }
            found = some;
            &found
        }
    };
    let pieces: usize = changed.iter().filter_map(|id| owned.get(id)).map(Vec::len).sum();
    if pieces > d.prims.len() / 4 + 16 {
        return false;
    }
    let (at, reach, look) = (key.look.place(), key.look.reach(), &key.look);
    let mut tessellator = Tessellator::new(look.pixels_per_point, look.options, [1, 1], Vec::new());
    tessellator.set_clip_rect(reach);
    // All first: a piece that doesn't come out the same leaves what is kept as it was.
    let mut writes = Vec::with_capacity(pieces);
    for id in &changed {
        for piece in owned.get(id).map_or(&[][..], Vec::as_slice) {
            let i = piece.prim as usize;
            let (Some(prim), Some(part)) = (d.prims.get(i), d.parts.get(i)) else { return false };
            let mut again = epaint::Mesh::default();
            let out = &mut |shape| tessellator.tessellate_shape(shape, &mut again);
            canvas::paint_prim(out, reach, at, (prim, Some(*id), *part), &now, hovered, look.thin, &mut [].iter());
            if again.vertices.len() != piece.vertices as usize || again.indices.len() != piece.indices as usize {
                return false;
            }
            writes.push((piece.run, piece.first, again.vertices));
        }
    }
    // A worker or an undo frame can still own a run. Before writing any
    // colours, turn a shared write into a rebuild of only the affected runs.
    if writes.iter().any(|(i, _, _)| mesh.runs.get(*i as usize).is_some_and(|run| Arc::strong_count(run) > 1)) {
        return false;
    }
    for (run, first, vertices) in writes {
        let Some((buffer, _, _)) = mesh.runs.get(run as usize).and_then(|r| r.triangles.as_ref()) else { continue };
        pipeline.queue.write_buffer(buffer, u64::from(first) * STRIDE, bytemuck::cast_slice(&vertices));
    }
    tinted.selected = selected.to_vec();
    tinted.hovered = hovered;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Pos2, RawInput, Rect, Stroke, ViewportId, pos2, vec2};
    use openarchistudio_core::engine::Session;
    use openarchistudio_core::render::{self, View};

    const SIDE: [u32; 2] = [900, 640];

    fn card() -> Option<(wgpu::Device, wgpu::Queue)> {
        crate::gpu::checked_gpu(
            crate::gpu::test_adapter()
                .and_then(|adapter| pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()),
        )
    }

    /// The window's pixels, drawn by egui's own renderer as the window's, what `draw` paints between a ground and an overlay.
    fn frame(
        (device, queue): &(wgpu::Device, wgpu::Queue),
        format: wgpu::TextureFormat,
        ppp: f32,
        clip: Rect,
        mut draw: impl FnMut(&Painter, &Context),
    ) -> Vec<u8> {
        let ctx = Context::default();
        ctx.options_mut(crate::style::tessellation);
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(SIDE[0] as f32, SIDE[1] as f32) / ppp)),
            ..RawInput::default()
        };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let output = ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            let window = ctx.layer_painter(egui::LayerId::background());
            window.rect_filled(ctx.content_rect(), 0.0, Color32::from_rgb(40, 60, 90));
            let p = window.with_clip_rect(clip);
            p.rect_filled(clip, 0.0, canvas::color(render::PAPER));
            draw(&p, &ctx);
            // What the tools draw over it must stay over it.
            p.add(egui::Shape::line_segment([clip.min, clip.max], Stroke::new(3.0, Color32::from_rgba_unmultiplied(200, 30, 30, 160))));
        });
        pixels((device, queue), format, &ctx, vec![output])
    }

    /// `outputs`, frames of `ctx` one after another, drawn as the window's renderer would; the last frame's pixels.
    fn pixels(
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        format: wgpu::TextureFormat,
        ctx: &Context,
        mut outputs: Vec<egui::FullOutput>,
    ) -> Vec<u8> {
        let mut renderer = egui_wgpu::Renderer::new(
            device,
            format,
            egui_wgpu::RendererOptions { msaa_samples: 1, depth_stencil_format: None, dithering: DITHERING, ..Default::default() },
        );
        for output in &mut outputs {
            for (id, deltas) in output.textures_delta.set.drain() {
                for delta in deltas {
                    renderer.update_texture(device, queue, id, &delta);
                }
            }
            output.textures_delta.free.clear();
        }
        let Some(mut output) = outputs.pop() else { return Vec::new() };
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: SIDE, pixels_per_point: output.pixels_per_point };
        let size = wgpu::Extent3d { width: SIDE[0], height: SIDE[1], depth_or_array_layers: 1 };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let prepared = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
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
            });
            renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        let row = (SIDE[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * SIDE[1]),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            size,
        );
        queue.submit(prepared.into_iter().chain([encoder.finish()]));
        read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mapped = read.slice(..).get_mapped_range().unwrap();
        mapped.chunks(row as usize).flat_map(|r| r[..SIDE[0] as usize * 4].iter().copied()).collect()
    }

    /// A house with dashed lines, fills and lettering, its plan fitted to the window; and an element of it.
    fn drawing() -> (Arc<openarchistudio_core::model::Model>, Id, View, Id) {
        let mut s = Session::new();
        s.script(openarchistudio_core::sample::SAMPLE).unwrap();
        let m = Arc::clone(&s.model);
        let level = m.levels()[0].0;
        let view = render::plan(&m, level, SIDE[0], SIDE[1]).view;
        let owner = render::draw(&m, level, view).owners.iter().flatten().next().copied().unwrap();
        (m, level, view, owner)
    }

    #[test]
    fn pictures_between_vector_runs_keep_their_order_and_their_tint() {
        let Some(card) = card() else { return };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
        let (_, _, view, owner) = drawing();
        let mut drawing = Drawing::new(view);
        drawing.own(Some(owner));
        let line = |y| render::Prim::Line {
            pts: vec![(0., y), (400., y)],
            width: 12.,
            color: openarchistudio_core::render::PAPER,
            dash: None,
            closed: false,
        };
        drawing.push(line(80.));
        for x in [45., 82.] {
            drawing.push(render::Prim::Image {
                at: (x, 30.),
                width: 100,
                height: 100,
                rgba: vec![180; 40000],
                ink: false,
                angle: 0.2,
                source: None,
            });
        }
        drawing.push(line(100.));
        let d = Arc::new(drawing);
        let mut kept = Retained::default();
        let mut paint = |retain| {
            frame(&card, format, 1., Rect::from_min_max(pos2(40., 20.), pos2(300., 200.)), |p, ctx| {
                let textures = [Color32::RED, Color32::GREEN]
                    .map(|c| ctx.load_texture("ink", egui::ColorImage::filled([2, 2], c), egui::TextureOptions::NEAREST));
                let pictures = textures.each_ref().map(egui::TextureHandle::id);
                let at = Place::at(Pos2::ZERO);
                if retain {
                    assert!(kept.paint_layers(ctx, &pipeline, p, at, at.origin, &d, &[owner], None, false, &pictures));
                } else {
                    canvas::paint(p, at, &d, &[owner], None, false, &pictures);
                }
            })
        };
        let expected = paint(false);
        assert!(paint(true) == expected);
        assert!(paint(true) == expected);
        assert_eq!(kept.built, 1);

        // A sheet can reuse the same buffers even when its origin changes.
        let mut sheet = Sheet::default();
        for offset in [0., 24., -16.] {
            let at = Place { origin: pos2(offset, 0.), paper: true, k: 1.25, hide: None };
            let mut draw = |retain| {
                frame(&card, format, 1., Rect::from_min_max(pos2(40., 20.), pos2(300., 200.)), |p, ctx| {
                    let textures = [Color32::RED, Color32::GREEN]
                        .map(|c| ctx.load_texture("sheet", egui::ColorImage::filled([2, 2], c), egui::TextureOptions::NEAREST));
                    let pictures = textures.each_ref().map(egui::TextureHandle::id);
                    if retain {
                        if sheet.current.is_none() {
                            let mut look = Look::now(ctx, p, at.origin, None, false);
                            look.paper_scale = Some(at.k);
                            sheet.current = make(&pipeline, Arc::clone(&d), look, &[owner], None, &|| false);
                            sheet.requested = Some(look);
                        }
                        assert!(sheet.paint(ctx, &pipeline, p, at, &d, &[owner], None, false, &pictures));
                        assert!(!sheet.busy());
                    } else {
                        canvas::paint(p, at, &d, &[owner], None, false, &pictures);
                    }
                })
            };
            assert!(draw(false) == draw(true), "sheet pictures after a pan by {offset}");
        }
    }

    #[test]
    fn kept_triangles_draw_the_pixels_egui_draws() {
        let Some(card) = card() else {
            eprintln!("no card: the comparison needs one");
            return;
        };
        let (m, level, view, owner) = drawing();
        let second = render::draw(&m, level, view).owners.iter().flatten().copied().find(|id| *id != owner).unwrap();
        let zoomed = View { scale: view.scale * 6.0, ..view };
        let clips = [Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 640.0)), Rect::from_min_max(pos2(37.0, 21.0), pos2(611.0, 503.0))];
        for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb] {
            let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
            // A paper of the user's colour, which the canvas paints the drawing's white in.
            let tan = Some(egui::Color32::from_rgb(232, 220, 196));
            for (ppp, view, clip, selected, hovered, thin, dark, ground) in [
                (1.0, view, clips[0], vec![], None, false, false, None),
                (1.0, view, clips[0], vec![], None, false, true, None),
                (1.0, view, clips[1], vec![owner], None, false, false, None),
                (1.0, zoomed, clips[1], vec![], Some(owner), true, true, None),
                (1.5, zoomed, clips[0], vec![owner], None, false, false, None),
                (1.0, view, clips[0], vec![owner], None, false, false, tan),
            ] {
                crate::style::set_canvas(dark, ground);
                let d = Arc::new(render::draw(&m, level, view));
                let at = Place::at(clip.min);
                let today = frame(&card, format, ppp, clip, |p, _| canvas::paint(p, at, &d, &selected, hovered, thin, &[]));
                let mut retained = Retained::default();
                let mut drew = false;
                let kept = frame(&card, format, ppp, clip, |p, ctx| {
                    drew = retained.paint(ctx, &pipeline, p, at, at.origin, &d, &selected, hovered, thin);
                });
                assert!(drew, "the kept triangles draw");
                // And brought there from another tint, written in place.
                let mut moved = Retained::default();
                let other = frame(&card, format, ppp, clip, |p, ctx| {
                    moved.paint(ctx, &pipeline, p, at, at.origin, &d, &[], Some(second), thin);
                });
                let through = frame(&card, format, ppp, clip, |p, ctx| {
                    moved.paint(ctx, &pipeline, p, at, at.origin, &d, &selected, hovered, thin);
                });
                assert_eq!(moved.built, 1, "a change of tint keeps the triangles");
                assert!(moved.retinted <= 1);
                let differs = today.chunks(4).zip(through.chunks(4)).filter(|(a, b)| a != b).count();
                assert_eq!(differs, 0, "{format:?} at {ppp}: {differs} pixels differ once retinted (dark {dark}, thin {thin})");
                let second_today = frame(&card, format, ppp, clip, |p, _| canvas::paint(p, at, &d, &[], Some(second), thin, &[]));
                assert!(other.chunks(4).zip(second_today.chunks(4)).all(|(a, b)| a == b), "the tint it came from");
                assert!(today.iter().any(|b| *b != today[0]), "the frame holds something");
                let differs = today.chunks(4).zip(kept.chunks(4)).filter(|(a, b)| a != b).count();
                assert_eq!(differs, 0, "{format:?} at {ppp}: {differs} pixels differ from egui's (dark {dark}, thin {thin})");
            }
        }
        crate::style::set_canvas(false, None);
    }

    /// Lettering a third of a pixel below the clip: its outline, a stroke thinner than a pixel, is drawn with a soft edge a pixel
    /// wide, which reaches the clip's last row. egui's coarse culling measured it by half its width and left it out, so the kept
    /// triangles, made for more than the clip, drew a row egui didn't (a fallback font on Linux ARM put a room tag there).
    #[test]
    fn lettering_just_past_the_clip_shows_its_soft_edge_as_egui_draws_it() {
        let Some(card) = card() else {
            eprintln!("no card: the comparison needs one");
            return;
        };
        let (m, level, view, _) = drawing();
        let clip = Rect::from_min_max(pos2(37.0, 21.0), pos2(611.0, 503.0));
        let mut d = render::draw(&m, level, view);
        // In the drawing's pixels, which the canvas puts at the clip's corner.
        let (left, top) = (400.0, clip.max.y - clip.min.y + 0.3);
        d.prims.push(render::Prim::Fill {
            alpha: 255,
            rings: vec![vec![(left, top), (left + 10.0, top), (left + 10.0, top + 10.0), (left, top + 10.0)]],
            color: render::Rgb(0, 0, 0),
        });
        d.owners.push(None);
        d.parts.push(render::Part::Text);
        d.pens.push(None);
        let d = Arc::new(d);
        let at = Place::at(clip.min);
        crate::style::set_canvas(false, None);
        for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb] {
            let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
            let today = frame(&card, format, 1.0, clip, |p, _| canvas::paint(p, at, &d, &[], None, false, &[]));
            let mut retained = Retained::default();
            let kept = frame(&card, format, 1.0, clip, |p, ctx| {
                retained.paint(ctx, &pipeline, p, at, at.origin, &d, &[], None, false);
            });
            let last = |v: &[u8]| {
                let row = (clip.max.y as usize - 1) * SIDE[0] as usize * 4;
                v[row + (clip.min.x + left) as usize * 4..row + (clip.min.x + left + 10.0) as usize * 4].to_vec()
            };
            assert!(last(&today).chunks(4).any(|px| px[0] < 250), "{format:?}: the soft edge shows on the clip's last row");
            let differs = today.chunks(4).zip(kept.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(differs, 0, "{format:?}: {differs} pixels differ from egui's");
        }
    }

    /// The whole app's window on a plan, with a wall selected: `card` given or not.
    fn window(
        card: &(wgpu::Device, wgpu::Queue),
        format: wgpu::TextureFormat,
        pipeline: Option<Arc<Pipeline>>,
        dark: bool,
        light_canvas: bool,
    ) -> (Vec<u8>, bool) {
        let mut s = Session::new();
        s.script(openarchistudio_core::sample::SAMPLE).unwrap();
        let level = s.model.levels()[0].0;
        let wall =
            s.model.elements.iter().find_map(|(&id, e)| matches!(e, openarchistudio_core::model::Element::Wall(_)).then_some(id)).unwrap();
        let mut app = crate::BimApp::new(s);
        app.light_canvas = light_canvas;
        app.open_sheet(crate::Sheet::Plan(level));
        app.selection = vec![wall];
        app.card.canvas = pipeline;
        app.theme_wanted = Some(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
        let ctx = Context::default();
        let mut outputs: Vec<_> = (0..6).map(|i| step(&mut app, &ctx, i)).collect();
        // A size-only change can settle on the retained drawing. The pixel
        // comparison below still compares the complete window in both paths.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut i = 6;
        while !app.canvas.plan_ready(level, false) {
            assert!(std::time::Instant::now() < deadline, "the worker published nothing");
            std::thread::sleep(std::time::Duration::from_millis(5));
            outputs.push(step(&mut app, &ctx, i));
            i += 1;
        }
        assert_eq!(
            (crate::style::dark(), crate::style::canvas_dark()),
            (dark, dark && !light_canvas),
            "the look asked for is the one drawn"
        );
        let kept = app.canvas.drawing.retained.built > 0;
        (pixels((&card.0, &card.1), format, &ctx, outputs), kept)
    }

    /// The whole app's window on a section of the house, with a wall selected: `pipeline` given or not; and whether the drawing over
    /// the picture was drawn from kept triangles.
    fn section_window(card: &(wgpu::Device, wgpu::Queue), format: wgpu::TextureFormat, pipeline: Option<Arc<Pipeline>>) -> (Vec<u8>, bool) {
        let mut s = Session::new();
        s.script(openarchistudio_core::sample::SAMPLE).unwrap();
        let section =
            s.execute("section", &serde_json::json!({"start": [-2000, 3000], "end": [14000, 3000]})).unwrap()["id"].as_u64().unwrap();
        let wall =
            s.model.elements.iter().find_map(|(&id, e)| matches!(e, openarchistudio_core::model::Element::Wall(_)).then_some(id)).unwrap();
        let mut app = crate::BimApp::new(s);
        app.open_sheet(crate::Sheet::Section(section));
        app.selection = vec![wall];
        app.card.canvas = pipeline;
        app.theme_wanted = Some(egui::ThemePreference::Light);
        let ctx = Context::default();
        let outputs: Vec<_> = (0..8).map(|i| step(&mut app, &ctx, i)).collect();
        let kept = app.cut.retained.built > 0;
        (pixels((&card.0, &card.1), format, &ctx, outputs), kept)
    }

    /// A section's drawing over its picture on kept triangles is the window egui draws, a pixel at most where the card's
    /// renderer rounds otherwise.
    #[test]
    fn a_section_on_kept_triangles_is_the_window_egui_draws() {
        let Some(card) = card() else { return };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
        let (today, off) = section_window(&card, format, None);
        let (kept, on) = section_window(&card, format, Some(pipeline));
        assert!(!off && on, "the two paths are the two paths");
        assert!(today.iter().any(|b| *b != today[0]), "the window holds something");
        let differs = today.chunks(4).zip(kept.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(differs <= crate::gpu::pixels_that_may_differ(), "{differs} pixels of the section's window differ");
    }

    #[test]
    #[ignore = "exports object document pixels for visual inspection"]
    fn export_object_document_looks() {
        let card = card().expect("a graphics adapter for visual inspection");
        let dir = std::path::Path::new("target/a3-verification/looks");
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("size.txt"), format!("{} {}", SIDE[0], SIDE[1])).unwrap();
        for profile in [true, false] {
            for (look, dark, light_canvas) in [("light", false, false), ("dark", true, false), ("dark-ui-light-canvas", true, true)] {
                let mut app = crate::BimApp::new(Session::new());
                app.compact = profile;
                app.light_canvas = light_canvas;
                app.theme_wanted = Some(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
                app.new_object(openarchistudio_core::object::Category::Generic);
                let ctx = Context::default();
                let side = Rect::from_min_size(Pos2::ZERO, vec2(SIDE[0] as f32, SIDE[1] as f32));
                let mut outputs = Vec::new();
                for i in 0..6 {
                    let mut raw = RawInput { screen_rect: Some(side), time: Some(f64::from(i) * 10.), ..RawInput::default() };
                    raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.);
                    outputs.push(ctx.run_ui(raw, |ui| app.show(ui)));
                }
                let rgba = pixels((&card.0, &card.1), wgpu::TextureFormat::Rgba8Unorm, &ctx, outputs);
                std::fs::write(dir.join(format!("{profile:?}-{look}.rgba")), rgba).unwrap();
            }
        }
    }

    #[test]
    fn the_whole_window_is_the_same_on_kept_triangles_in_each_look() {
        let Some(card) = card() else { return };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
        let mut looks: Vec<Vec<u8>> = Vec::new();
        for (name, dark, light_canvas) in [("light", false, false), ("dark", true, false), ("dark-ui-light-canvas", true, true)] {
            let (today, off) = window(&card, format, None, dark, light_canvas);
            let (kept, on) = window(&card, format, Some(Arc::clone(&pipeline)), dark, light_canvas);
            assert!(!off && on, "{name}: the two paths are the two paths");
            let differs = today.chunks(4).zip(kept.chunks(4)).filter(|(a, b)| a != b).count();
            assert!(differs <= crate::gpu::pixels_that_may_differ(), "{name}: {differs} pixels of the window differ");
            assert!(!looks.contains(&kept), "{name} looks like a look before it");
            looks.push(kept);
        }
    }

    #[test]
    fn what_nothing_changed_in_is_not_made_again() {
        let Some(card) = card() else { return };
        let (m, level, view, owner) = drawing();
        let d = Arc::new(render::draw(&m, level, view));
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, wgpu::TextureFormat::Rgba8Unorm));
        let clip = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 640.0));
        let ctx = Context::default();
        let p = Painter::new(ctx.clone(), egui::LayerId::background(), clip);
        let at = Place::at(clip.min);
        let mut kept = Retained::default();
        for _ in 0..5 {
            assert!(kept.paint(&ctx, &pipeline, &p, at, at.origin, &d, &[], None, false));
        }
        assert_eq!(kept.built, 1, "frames that change nothing make nothing");
        assert!(kept.paint(&ctx, &pipeline, &p, at, at.origin, &d, &[], Some(owner), false));
        assert!(kept.paint(&ctx, &pipeline, &p, at, at.origin, &d, &[owner], Some(owner), false));
        assert!(kept.paint(&ctx, &pipeline, &p, at, at.origin, &d, &[owner], Some(owner), true));
        assert_eq!((kept.built, kept.retinted), (2, 2), "a tint writes its element where it is; Thin Lines makes the whole again");
        let again = Arc::new(render::draw(&m, level, view));
        assert!(kept.paint(&ctx, &pipeline, &p, at, at.origin, &again, &[owner], Some(owner), true));
        assert_eq!(kept.built, 3, "another drawing shows");
        // The worker still needs its selected version while the live
        // canvas clears the selection. It must not receive the new tint.
        let prior = kept.reuse().unwrap();
        assert!(kept.paint(&ctx, &pipeline, &p, at, at.origin, &again, &[], None, true));
        let next = kept.reuse().unwrap();
        assert!(prior.runs.iter().zip(&next.runs).all(|(a, b)| { Arc::ptr_eq(a, b) != a.pieces.iter().any(|(id, _)| *id == owner) }));
    }

    #[test]
    fn what_is_kept_moves_a_whole_pixel_to_what_egui_draws_there_and_is_not_made_again() {
        let Some(card) = card() else { return };
        let (m, level, view, owner) = drawing();
        let zoomed = View { scale: view.scale * 3.0, ..view };
        let d = Arc::new(render::draw(&m, level, zoomed));
        let clip = Rect::from_min_max(pos2(37.0, 21.0), pos2(611.0, 503.0));
        let base = clip.min;
        for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb] {
            let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
            let mut kept = Retained::default();
            frame(&card, format, 1.0, clip, |p, ctx| {
                kept.paint(ctx, &pipeline, p, Place::at(base), base, &d, &[owner], None, false);
            });
            for by in [vec2(40.0, -25.0), vec2(-90.0, 60.0)] {
                let at = Place::at(base + by);
                let moved = frame(&card, format, 1.0, clip, |p, ctx| {
                    assert!(kept.paint(ctx, &pipeline, p, at, base, &d, &[owner], None, false));
                });
                let today = frame(&card, format, 1.0, clip, |p, _| canvas::paint(p, at, &d, &[owner], None, false, &[]));
                // A vertex's position is summed otherwise, in floats, so an edge's coverage may round the other way: this is what shows
                // only until the exact drawing comes.
                let differs: Vec<u8> = today.iter().zip(&moved).filter(|(a, b)| a != b).map(|(a, b)| a.abs_diff(*b)).collect();
                // (Three levels where sRGB's curve is steep, at its darkest.)
                let rounding = if format.is_srgb() { 3 } else { 1 };
                assert!(differs.iter().all(|d| *d <= rounding), "{format:?} moved {by:?}: a pixel is further off than rounding");
                assert!(differs.len() < 200, "{format:?} moved {by:?}: {} channels differ", differs.len());
            }
            assert_eq!(kept.built, 1, "moving makes nothing");
            // A zoom scales them; and home again, the pixels they were made for.
            let home = frame(&card, format, 1.0, clip, |p, _| canvas::paint(p, Place::at(base), &d, &[owner], None, false, &[]));
            let scaled = frame(&card, format, 1.0, clip, |p, ctx| {
                kept.paint(ctx, &pipeline, p, Place { k: 1.5, ..Place::at(base) }, base, &d, &[owner], None, false);
            });
            assert_ne!(home, scaled);
            let back = frame(&card, format, 1.0, clip, |p, ctx| {
                kept.paint(ctx, &pipeline, p, Place::at(base), base, &d, &[owner], None, false);
            });
            assert_eq!(home, back);
            assert_eq!(kept.built, 1);
        }
    }

    /// While a view zooms its lines are as dark as egui draws them at that zoom: each segment of a letter or of an arc drawn past
    /// both its ends, one over another, made dimensions blots until the exact drawing came.
    #[test]
    fn a_drawing_zoomed_has_the_ink_of_the_exact_drawing_there() {
        let Some(card) = card() else { return };
        let (m, level, view, _) = drawing();
        let d = Arc::new(render::draw(&m, level, view));
        let clip = Rect::from_min_max(pos2(0.0, 0.0), pos2(600.0, 420.0));
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
        for ppp in [1.0, 1.5] {
            let mut kept = Retained::default();
            let start = Place::at(clip.min);
            frame(&card, format, ppp, clip, |p, ctx| {
                kept.paint(ctx, &pipeline, p, start, start.origin, &d, &[], None, false);
            });
            for k in [0.5, 0.8, 1.3, 2.0] {
                // About its middle, as the wheel does there.
                let at = Place { k, ..Place::at(start.origin + vec2(SIDE[0] as f32, SIDE[1] as f32) / 2.0 * (1.0 - k)) };
                let moving = frame(&card, format, ppp, clip, |p, ctx| {
                    assert!(kept.paint(ctx, &pipeline, p, at, start.origin, &d, &[], None, false));
                });
                let there = render::draw(&m, level, View { scale: view.scale * f64::from(k), ..view });
                let exact = frame(&card, format, ppp, clip, |p, _| canvas::paint(p, start, &there, &[], None, false, &[]));
                let ink = |pixels: &[u8]| pixels.chunks(4).map(|c| 255.0 - f64::from(c[1])).sum::<f64>();
                let paper = frame(&card, format, ppp, clip, |_, _| ());
                let (blank, moving_ink, exact_ink) = (ink(&paper), ink(&moving), ink(&exact));
                let ratio = (moving_ink - blank) / (exact_ink - blank);
                let off = moving.chunks(4).zip(exact.chunks(4)).filter(|(a, b)| a[1].abs_diff(b[1]) > 48).count();
                let inked = exact.chunks(4).zip(paper.chunks(4)).filter(|(a, b)| a[1].abs_diff(b[1]) > 48).count();
                assert!((0.97..1.03).contains(&ratio), "at {ppp} pixels a point, zoomed {k}: {ratio:.3} of the exact drawing's ink");
                // What is left lies half a pixel off: a dash that begins elsewhere, a line egui rounds to a pixel.
                assert!(off * 6 < inked, "at {ppp} pixels a point, zoomed {k}: {off} of {inked} pixels are far off");
            }
        }
    }

    /// After an edit, the runs of triangles the edit left are kept, and the frame is the pixels egui draws of the drawing after it,
    /// in each tint: no line, seam or triangle more or less.
    #[test]
    fn an_edit_keeps_the_runs_it_leaves_and_draws_the_pixels_egui_draws() {
        let Some(card) = card() else { return };
        for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb] {
            let mut s = Session::new();
            s.script(openarchistudio_core::sample::SAMPLE).unwrap();
            let row: String = (0..400)
                .map(|i| format!("wall {{\"points\": [[{x}, -6000], [{x}, -5000]], \"type\": \"Interior - 100mm\"}}\n", x = i * 60))
                .collect();
            s.script(&row).unwrap();
            let level = s.model.levels()[0].0;
            let walls: Vec<Id> = s
                .model
                .elements
                .iter()
                .filter_map(|(&id, e)| matches!(e, openarchistudio_core::model::Element::Wall(_)).then_some(id))
                .collect();
            let view = render::plan(&s.model, level, SIDE[0], SIDE[1]).view;
            let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
            let clip = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 640.0));
            let at = Place::at(clip.min);
            let mut retained = Retained::default();
            let (d, mut plan) = render::draw_near_kept(&s.model, level, view, false, None);
            let selected = vec![walls[0]];
            let d = Arc::new(d);
            frame(&card, format, 1.0, clip, |p, ctx| {
                retained.paint(ctx, &pipeline, p, at, at.origin, &d, &selected, None, false);
            });
            let edits = [
                ("move", serde_json::json!({"ids": [walls[0]], "by": [0, 120]})),
                ("move", serde_json::json!({"ids": [walls[walls.len() - 5]], "by": [30, 0]})),
                ("delete", serde_json::json!({"ids": [walls[walls.len() / 2]]})),
                ("undo", serde_json::json!({})),
            ];
            let mut kept_any = false;
            for (i, (command, params)) in edits.iter().enumerate() {
                s.execute(command, params).unwrap();
                let (d, next) = render::draw_near_kept(&s.model, level, view, false, Some(plan));
                plan = next;
                let d = Arc::new(d);
                // A tint that changes too, now and then.
                let hovered = (i % 2 == 1).then_some(walls[2]);
                let today = frame(&card, format, 1.0, clip, |p, _| canvas::paint(p, at, &d, &selected, hovered, false, &[]));
                let through = frame(&card, format, 1.0, clip, |p, ctx| {
                    assert!(retained.paint(ctx, &pipeline, p, at, at.origin, &d, &selected, hovered, false));
                });
                kept_any |= retained.runs_kept > 0;
                let differs = today.chunks(4).zip(through.chunks(4)).filter(|(a, b)| a != b).count();
                assert_eq!(differs, 0, "{format:?}, after {command} {params}: {differs} pixels differ from egui's");
            }
            assert!(kept_any, "{format:?}: an edit keeps runs it left");
        }
    }

    /// One frame of the app in `ctx`.
    fn step(app: &mut crate::BimApp, ctx: &Context, i: u32) -> egui::FullOutput {
        let side = Rect::from_min_size(Pos2::ZERO, vec2(SIDE[0] as f32, SIDE[1] as f32));
        let mut raw = RawInput { screen_rect: Some(side), time: Some(f64::from(i) * 10.0), ..RawInput::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.0);
        ctx.run_ui(raw, |ui| app.show(ui))
    }

    #[test]
    fn a_view_moved_shows_what_is_kept_until_a_worker_replaces_it_with_the_exact_pixels() {
        let Some(card) = card() else { return };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, format));
        let (_, level, _, _) = drawing();
        let start = |pipeline: Option<Arc<Pipeline>>| {
            let mut s = Session::new();
            s.script(openarchistudio_core::sample::SAMPLE).unwrap();
            let mut app = crate::BimApp::new(s);
            app.open_sheet(crate::Sheet::Plan(level));
            app.card.canvas = pipeline;
            app
        };
        let (lo, hi) = (openarchistudio_core::geom::P2(1000.0, 1000.0), openarchistudio_core::geom::P2(6000.0, 5000.0));

        let mut app = start(Some(Arc::clone(&pipeline)));
        let ctx = Context::default();
        let mut outputs = Vec::new();
        for i in 0..4 {
            outputs.push(step(&mut app, &ctx, i));
        }
        assert_eq!(app.canvas.drawing.retained.built, 1, "the plan's first drawing is made in the frame");
        // The window's layout settles over its first frames, which is a view that moved too.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut i = 4;
        while !app.canvas.plan_ready(level, false) {
            assert!(std::time::Instant::now() < deadline, "the worker published nothing");
            std::thread::sleep(std::time::Duration::from_millis(5));
            outputs.push(step(&mut app, &ctx, i));
            i += 1;
        }
        let first = app.canvas.drawing.shown_drawing().unwrap();
        app.canvas.show(level, lo, hi);
        outputs.push(step(&mut app, &ctx, i));
        i += 1;
        assert!(Arc::ptr_eq(&first, &app.canvas.drawing.shown_drawing().unwrap()), "the frame that moved doesn't wait for a drawing");
        let wanted = app.canvas.current_view(level).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app.canvas.drawing.shown_drawing().unwrap().view != wanted {
            assert!(std::time::Instant::now() < deadline, "the worker published nothing");
            std::thread::sleep(std::time::Duration::from_millis(5));
            outputs.push(step(&mut app, &ctx, i));
            i += 1;
        }
        for _ in 0..3 {
            outputs.push(step(&mut app, &ctx, i));
            i += 1;
        }
        assert_eq!(app.canvas.drawing.retained.built, 1, "nothing was made on the interface's thread for the move");
        let kept = pixels((&card.0, &card.1), format, &ctx, outputs);

        // The same window drawn the way a window with no card draws it, at the same view.
        let mut today = start(None);
        let ctx = Context::default();
        let mut outputs = Vec::new();
        for i in 0..2 {
            outputs.push(step(&mut today, &ctx, i));
        }
        today.canvas.show(level, lo, hi);
        for i in 2..6 {
            outputs.push(step(&mut today, &ctx, i));
        }
        let differs = pixels((&card.0, &card.1), format, &ctx, outputs).chunks(4).zip(kept.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(differs, 0, "{differs} pixels differ once the exact drawing is in");
    }

    #[test]
    fn an_edit_while_a_worker_draws_shows_at_once_and_what_the_worker_made_of_before_is_dropped() {
        let Some(card) = card() else { return };
        let pipeline = Arc::new(Pipeline::new(&card.0, &card.1, wgpu::TextureFormat::Bgra8Unorm));
        let (_, level, _, _) = drawing();
        let mut s = Session::new();
        s.script(openarchistudio_core::sample::SAMPLE).unwrap();
        let mut app = crate::BimApp::new(s);
        app.open_sheet(crate::Sheet::Plan(level));
        app.card.canvas = Some(pipeline);
        let ctx = Context::default();
        let mut outputs = Vec::new();
        for i in 0..4 {
            outputs.push(step(&mut app, &ctx, i));
        }
        let before = app.canvas.drawing.shown_drawing().unwrap().prims.len();
        app.canvas.show(level, openarchistudio_core::geom::P2(1000.0, 1000.0), openarchistudio_core::geom::P2(6000.0, 5000.0));
        outputs.push(step(&mut app, &ctx, 4));
        app.session.execute("wall", &serde_json::json!({"points": [[500, 500], [500, 3000]]})).unwrap();
        outputs.push(step(&mut app, &ctx, 5));
        let edited = app.canvas.drawing.shown_drawing().unwrap();
        let wanted = app.canvas.current_view(level).unwrap();
        assert_eq!(edited.view, wanted, "the edit's frame made its own drawing");
        assert_ne!(edited.prims.len(), before, "and it holds the edit");
        for i in 6..40 {
            outputs.push(step(&mut app, &ctx, i));
            std::thread::sleep(std::time::Duration::from_millis(10));
            assert!(
                Arc::ptr_eq(&edited, &app.canvas.drawing.shown_drawing().unwrap()),
                "what the worker made of the model before never shows"
            );
        }
        // The frames' textures must be handed on, as a window's are.
        pixels((&card.0, &card.1), wgpu::TextureFormat::Bgra8Unorm, &ctx, outputs);
    }

    #[test]
    fn what_was_moved_is_picked_where_it_shows() {
        let (m, level, view, _) = drawing();
        let d = Arc::new(render::draw(&m, level, view));
        let (q, owner) = d
            .prims
            .iter()
            .zip(&d.owners)
            .find_map(|(prim, owner)| match prim {
                render::Prim::Line { pts, .. } => owner.and_then(|o| pts.first().map(|p| (*p, o))),
                _ => None,
            })
            .unwrap();
        // Half as far in, and moved: the same element is where it now shows.
        let later = View { scale: view.scale * 2.0, cx: view.cx + 500.0, cy: view.cy - 300.0, ..view };
        let shown = canvas::Shown::new(Arc::clone(&d), later, Pos2::ZERO);
        let there = later.px(view.mm(q));
        assert!(shown.pick_all(there, 2.0).contains(&owner));
        let held = canvas::Shown::new(Arc::clone(&d), view, Pos2::ZERO);
        assert_eq!(held.pick_all(q, 2.0), d.pick_all(q, 2.0));
        assert_eq!((held.place.k, held.place.origin), (1.0, Pos2::ZERO), "at its own view it is exactly where it was");
    }

    #[test]
    fn what_cant_reach_the_canvas_makes_no_shapes() {
        let (m, level, view, _) = drawing();
        let zoomed = View { scale: view.scale * 64.0, ..view };
        let d = render::draw(&m, level, zoomed);
        let count = |clip| {
            let mut n = 0;
            canvas::paint_to(&mut |_| n += 1, clip, Place::at(Pos2::ZERO), &d, &[], None, false, &[]);
            n
        };
        let everywhere = count(Rect::EVERYTHING);
        let canvas = count(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 640.0)));
        assert!(canvas < everywhere, "{canvas} shapes on the canvas of {everywhere}");
        assert_eq!(count(Rect::from_min_size(pos2(1e7, 1e7), vec2(10.0, 10.0))), 0);
    }
}
