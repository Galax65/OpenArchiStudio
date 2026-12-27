//! Measuring an unframed plan or section can require a full model traversal.
//! Reuse the exact displayed frame or measure it on the shared drawing pool.
use super::{Id, Model, P2, Placement, Viewport, msg, sheet, t};
use crate::view_worker::Latest;
use egui::Context;
use openarchistudio_core::render::View;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Resize {
    pub vertical: bool,
    pub before: f64,
    pub length: f64,
}

impl Resize {
    fn scale(self, scale: f64, double: P2) -> f64 {
        // Margins have a constant paper width. Only the difference measured
        // at twice the magnification scales with the model.
        let span = (if self.vertical { double.1 } else { double.0 }) - self.before;
        if span <= 0. {
            return scale;
        }
        let factor = 1. + (self.length - self.before) / span;
        if factor > 0. { (scale / factor).clamp(1., 10000.) } else { 10000. }
    }
}

struct Frame {
    scale: f64,
    size: P2,
    bounds: [P2; 2],
}

impl Frame {
    fn view(view: View, scale: f64) -> Self {
        let centre = P2(view.cx, view.cy);
        let pixels = P2(f64::from(view.width), f64::from(view.height));
        let half = pixels * (0.5 / view.scale);
        Self { scale, size: pixels * (1. / sheet::DENSITY), bounds: [centre - half, centre + half] }
    }

    fn crop(bounds: [P2; 2], scale: f64, resize: Option<Resize>) -> Self {
        let extent = bounds[1] - bounds[0];
        let scale = resize.map_or(scale, |r| r.scale(scale, extent * (2. / scale)));
        Self { scale, size: extent * (1. / scale), bounds }
    }
}

pub(super) struct Pending {
    job: Latest<(), Option<Frame>>,
    anchor: Option<P2>,
    follow: bool,
    resizing: bool,
}

impl Placement {
    pub(in crate::select_title_block) fn resizing(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.resizing)
    }

    fn measured(&mut self, frame: Frame, anchor: Option<P2>, follow: bool) {
        self.scale = frame.scale;
        self.follow = follow;
        self.size = Some(frame.size);
        self.bounds = Some(frame.bounds);
        if let Some(at) = anchor {
            self.at = at - self.delta(frame.size);
        }
    }

    pub(in crate::select_title_block) fn poll_frame(&mut self, ctx: &Context) {
        let Some(p) = self.pending.take() else { return };
        if let Some(e) = p.job.start().err().or_else(|| p.job.take_error()) {
            self.failed = Some(e);
        } else if let Some(result) = p.job.take() {
            if let Some(frame) = result {
                self.measured(frame, p.anchor, p.follow);
            } else {
                self.failed = Some(t(msg!("Unable to measure the drawing.")).to_owned());
            }
        } else {
            // A full queue is retried on a later frame.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            self.pending = Some(p);
        }
    }

    fn begin(&mut self, ctx: &Context, anchor: Option<P2>, resizing: bool, compute: impl Fn() -> Option<Frame> + Send + 'static) {
        let wake = ctx.clone();
        let job = Latest::new(
            move |(), cancel| {
                if cancel.cancelled() {
                    return None;
                }
                let frame = compute();
                (!cancel.cancelled()).then_some(frame)
            },
            move || wake.request_repaint(),
        );
        job.request(());
        self.pending = Some(Pending { job, anchor, follow: self.follow, resizing });
        self.failed = None;
        self.size = None;
        self.bounds = None;
        ctx.request_repaint();
    }

    pub(super) fn ensure_frame(&mut self, ctx: &Context, model: &Arc<Model>, id: Id, v: &Viewport, manual: bool, source_scale: f64) {
        let frozen = manual && v.manual_update;
        let mut anchor = None;
        if self.frozen != frozen {
            anchor = self.size.map(|size| self.at + self.delta(size));
            self.frozen = frozen;
            self.pending = None;
            self.size = None;
            self.failed = None;
            if self.follow {
                self.scale = if frozen { v.scale } else { source_scale };
            }
        }
        if self.pending.is_some() || self.size.is_some() || self.failed.is_some() {
            return;
        }
        if !frozen && let Some(crop) = self.crop {
            self.measured(Frame::crop(crop, self.scale, None), anchor, self.follow);
            return;
        }
        let scale = self.scale;
        if (frozen || v.crop.is_none())
            && v.scale == scale
            && v.manual_update == frozen
            && let Some(saved) = model.derived.drawings.get(model, id)
        {
            self.measured(Frame::view(saved.view, scale), anchor, self.follow);
            return;
        }
        let m = Arc::clone(model);
        let view = v.view;
        self.begin(ctx, anchor, false, move || {
            let frame = if frozen { sheet::frame(&m, id)?.0 } else { sheet::framing(&m, view, scale)? };
            Some(Frame::view(frame, scale))
        });
    }

    pub(super) fn resize(&mut self, ctx: &Context, model: &Arc<Model>, id: Id, target: Option<Resize>, anchor: P2, previous: (f64, bool)) {
        if let Some(crop) = self.crop {
            self.measured(Frame::crop(crop, self.scale, target), Some(anchor), self.follow);
            return;
        }
        let m = Arc::clone(model);
        let scale = self.scale;
        self.begin(ctx, Some(anchor), true, move || {
            let openarchistudio_core::model::Element::Viewport(v) = m.elements.get(id)? else { return None };
            let scale = match target {
                Some(r) => r.scale(scale, sheet::size(&m, v.view, scale / 2.)?),
                None => scale,
            };
            Some(Frame::view(sheet::framing(&m, v.view, scale)?, scale))
        });
        // A failed measurement cannot leave a half-applied size change.
        (self.scale, self.follow) = previous;
    }
}
