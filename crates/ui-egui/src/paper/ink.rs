//! Screen triangles for an unchanged sheet. The same worker that draws
//! the page turns the usual canvas shapes into egui meshes. This keeps
//! pictures, overlays and selection in their normal stacking order.
use super::{Drawing, Id, Place, Prim, STICK, TextureHandle, TextureId};
use crate::{canvas, view_worker::Cancel};
use egui::epaint::{ClippedShape, Primitive, TessellationOptions, Tessellator};
use egui::{Context, Mesh, Painter, Pos2, Rect, Shape};
use std::collections::HashSet;

const MAX_BYTES: usize = 32 << 20;

/// No triangles survive a change of scale, monitor, page position or
/// clipping. Zooming and dragging use the ordinary painter unchanged.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Screen {
    origin: Pos2,
    scale: f32,
    hide: Option<Id>,
    thin: bool,
    clip: Rect,
    pixels: f32,
    options: TessellationOptions,
}

impl Screen {
    pub(super) fn new(ctx: &Context, p: &Painter, at: Place, thin: bool) -> Self {
        Self {
            origin: at.origin,
            scale: at.k,
            hide: at.hide,
            thin,
            clip: p.clip_rect(),
            pixels: ctx.pixels_per_point(),
            options: ctx.tessellation_options(|o| *o),
        }
    }

    pub(super) fn capture(self, selected: &[Id], mouse: Option<(f32, f32)>) -> Option<Request> {
        (self.clip.is_positive() && self.scale > 0. && self.scale.is_finite() && selected.len() <= 4096).then(|| Request {
            screen: self,
            selected: selected.to_vec(),
            mouse,
        })
    }

    fn place(self) -> Place {
        Place { origin: self.origin, k: self.scale, paper: true, hide: self.hide }
    }
}

pub(super) struct Request {
    screen: Screen,
    selected: Vec<Id>,
    mouse: Option<(f32, f32)>,
}

pub(super) struct Frame {
    screen: Screen,
    selected: Vec<Id>,
    hovered: Option<Id>,
    shapes: Vec<Shape>,
}

fn cost(mesh: &Mesh) -> usize {
    mesh.vertices.capacity() * size_of::<egui::epaint::Vertex>() + mesh.indices.capacity() * size_of::<u32>() + size_of::<Shape>()
}

impl Request {
    pub(super) fn prepare(self, d: &Drawing, cancel: &Cancel) -> Option<Frame> {
        let Self { screen, selected, mouse } = self;
        let hovered = mouse.and_then(|q| d.pick_all_kept(q, STICK / screen.scale).first().copied());
        let set: HashSet<_> = selected.iter().copied().collect();
        // Pictures are uploaded by egui on the UI thread. Their slots here
        // are temporary and can only be bound to this very drawing.
        let mut slots = Vec::new();
        for p in &d.prims {
            if matches!(p, Prim::Image { .. }) {
                if slots.len() >= 4096 {
                    return None;
                }
                slots.push(TextureId::User(slots.len() as u64));
            }
        }
        let mut pictures = slots.iter();
        // canvas::paint_prim emits strokes, paths and meshes, never font
        // glyph requests or discs requiring egui's font atlas dimensions.
        let mut tess = Tessellator::new(screen.pixels, screen.options, [1, 1], Vec::new());
        let mut batches = Vec::new();
        let mut complete = 0usize;
        let mut last = 0usize;
        for ((prim, &owner), &part) in d.prims.iter().zip(&d.owners).zip(&d.parts) {
            if cancel.cancelled() || complete + last > MAX_BYTES {
                return None;
            }
            let mut add = |shape| {
                if complete + last > MAX_BYTES {
                    return;
                }
                let n = batches.len();
                tess.tessellate_clipped_shape(ClippedShape { clip_rect: screen.clip, shape }, &mut batches);
                if n != batches.len() {
                    complete += last;
                }
                last = match batches.last().map(|b| &b.primitive) {
                    Some(Primitive::Mesh(mesh)) => cost(mesh),
                    _ => MAX_BYTES + 1,
                };
            };
            canvas::paint_prim(&mut add, screen.clip, screen.place(), (prim, owner, part), &set, hovered, screen.thin, &mut pictures);
        }
        if cancel.cancelled() || complete + last > MAX_BYTES {
            return None;
        }
        let mut shapes = Vec::new();
        for batch in batches {
            let Primitive::Mesh(mesh) = batch.primitive else { return None };
            if !mesh.indices.is_empty() {
                shapes.push(Shape::mesh(mesh));
            }
        }
        Some(Frame { screen, selected, hovered, shapes })
    }
}

impl Frame {
    pub(super) fn bind(mut self, textures: &[TextureHandle]) -> Option<Self> {
        for s in &mut self.shapes {
            let Shape::Mesh(mesh) = s else { return None };
            if let TextureId::User(i) = mesh.texture_id {
                std::sync::Arc::get_mut(mesh)?.texture_id = textures.get(i as usize)?.id();
            }
        }
        Some(self)
    }

    pub(super) fn matches(&self, screen: &Screen, selected: &[Id], hovered: Option<Id>) -> bool {
        self.screen == *screen && self.hovered == hovered && self.selected == selected
    }

    pub(super) fn paint(&self, p: &Painter) {
        p.extend(self.shapes.iter().cloned());
    }
}

#[test]
fn paper_frame_matches_the_canvas_at_noninteger_scale_and_invalidates_with_its_ink() {
    use egui::{Color32, ColorImage, TextureOptions, pos2};
    use openarchistudio_core::render::{INK, View};
    let mut d = Drawing::new(View { width: 400, height: 300, scale: 1., angle: 0., cx: 0., cy: 0. });
    d.own(Some(1));
    d.push(Prim::Fill { rings: vec![vec![(5., 5.), (95., 5.), (95., 75.), (5., 75.)]], alpha: 124, color: INK });
    d.own(Some(2));
    d.push(Prim::Image { at: (40., 50.), width: 8, height: 9, rgba: vec![128; 8 * 9 * 4], source: None, angle: 0.3, ink: false });
    d.own(Some(3));
    d.push(Prim::Line { pts: vec![(3., 7.), (133., 8.)], color: INK, width: 0.9, dash: Some(vec![5., 2.]), closed: false });
    let screen = Screen {
        origin: pos2(20., 15.),
        scale: 0.83,
        clip: Rect::from_min_max(pos2(0., 0.), pos2(120., 120.)),
        pixels: 1.25,
        options: TessellationOptions::default(),
        hide: None,
        thin: false,
    };
    let texture = Context::default().load_texture("sample", ColorImage::filled([8, 9], Color32::WHITE), TextureOptions::LINEAR);
    let pos = (28., 39.);
    let hovered = d.pick(pos, STICK / screen.scale);
    let frame =
        screen.capture(&[3], Some(pos)).unwrap().prepare(&d, &Cancel::default()).unwrap().bind(std::slice::from_ref(&texture)).unwrap();
    assert_eq!(hovered, Some(1));
    assert!(frame.matches(&screen, &[3], hovered));
    assert!(!frame.matches(&screen, &[], hovered));
    assert!(!frame.matches(&screen, &[3], None));
    assert!(!frame.matches(&Screen { scale: 0.84, ..screen }, &[3], hovered));
    assert!(!frame.matches(&Screen { hide: Some(1), ..screen }, &[3], hovered));
    assert!(!frame.matches(&Screen { thin: true, ..screen }, &[3], hovered));
    assert!(!frame.matches(&Screen { pixels: 1., ..screen }, &[3], hovered));
    let mut raw = Vec::new();
    canvas::paint_to(&mut |shape| raw.push(shape), screen.clip, screen.place(), &d, &[3], hovered, false, &[texture.id()]);
    let meshes = |shapes: Vec<Shape>| {
        let mut tess = Tessellator::new(screen.pixels, screen.options, [1, 1], Vec::new());
        let clips = shapes.into_iter().map(|shape| ClippedShape { clip_rect: screen.clip, shape }).collect();
        tess.tessellate_shapes(clips)
            .into_iter()
            .map(|s| match s.primitive {
                Primitive::Mesh(m) => m,
                Primitive::Callback(_) => panic!("a sheet has no callback"),
            })
            .collect::<Vec<_>>()
    };
    let before = meshes(raw);
    assert_eq!(before.len(), 3);
    assert_eq!(before[1].texture_id, texture.id());
    assert_eq!(meshes(frame.shapes), before);
}
