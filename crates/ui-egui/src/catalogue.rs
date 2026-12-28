//! A catalogue has a taller, fixed row for its pictures. Only construct
//! previews and text for the visible rows, with the column names kept in view.
use crate::{pal, t};
use egui::{FontId, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use openarchistudio_core::model::{Id, Schedule};
use openarchistudio_core::{
    model::Model,
    schedule::{self, Column, Field, Table},
};
use serde_json::Value;
use std::sync::{Arc, Weak};

type Input = (Arc<Model>, Option<Id>, Schedule);
type Output = Result<Arc<Table>, String>;

/// Keep a single interactive result for the active snapshot. A change to a
/// material or a layer combination need not change the element revisions.
#[derive(Default)]
pub(super) struct Calculation {
    key: Option<(Weak<Model>, crate::Sheet)>,
    worker: Option<crate::view_worker::Latest<Input, Output>>,
    result: Option<Output>,
    /// The schedule that `result` is of.
    of: Option<Schedule>,
    /// The table before an edit, shown until the next is made, and the schedule it is of.
    before: Option<(Schedule, Arc<Table>)>,
}

impl Calculation {
    pub(super) fn pending(&self, m: &Arc<Model>, sheet: crate::Sheet) -> bool {
        self.result.is_none() && self.matches(m, sheet)
    }

    fn matches(&self, m: &Arc<Model>, sheet: crate::Sheet) -> bool {
        self.key.as_ref().is_some_and(|(active, view)| *view == sheet && active.ptr_eq(&Arc::downgrade(m)))
    }

    /// The table to show; while it is made ([`Calculation::pending`]), the one before the edit, or none.
    pub(super) fn table(&mut self, ui: &Ui, m: &Arc<Model>, sheet: crate::Sheet, id: Option<Id>, sc: &Schedule) -> Option<Output> {
        if cfg!(target_arch = "wasm32") || m.elements.len() < 256 {
            return Some(schedule::table_kept(m, id, sc));
        }
        let changed = !self.matches(m, sheet);
        if !changed && self.result.is_some() {
            return self.result.clone();
        }
        let worker = self.worker.get_or_insert_with(|| {
            let ctx = ui.ctx().clone();
            crate::view_worker::Latest::new(
                |(model, id, spec): Input, cancel| {
                    if cancel.cancelled() {
                        return None;
                    }
                    let result = schedule::table_kept(&model, id, &spec);
                    (!cancel.cancelled()).then_some(result)
                },
                move || ctx.request_repaint(),
            )
        });
        if changed {
            let same = self.key.as_ref().is_some_and(|(_, view)| *view == sheet);
            if let Some(Ok(table)) = self.result.take() {
                self.before = Some((self.of.take().unwrap_or_default(), table));
            }
            self.before.take_if(|(of, _)| !same || of != sc);
            self.of = Some(sc.clone());
            self.key = Some((Arc::downgrade(m), sheet));
            worker.request((Arc::clone(m), id, sc.clone()));
        }
        self.result = if let Some(error) = worker.start().err().or_else(|| worker.take_error()) { Some(Err(error)) } else { worker.take() };
        if self.result.is_none() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(75));
            return self.before.as_ref().map(|(_, table)| Ok(Arc::clone(table)));
        }
        self.before = None;
        self.result.clone()
    }
}

fn width(name: &str) -> f32 {
    match name {
        "Library Part Name" | "Material" | "Surface" | "Cut Pattern" | "Layer" => 137.,
        "Nominal Size" => 87.,
        "Count" => 50.,
        "From Room Number" | "To Room Number" | "Sill" | "Head Height" => 58.,
        field if schedule::is_preview(field) => 82.,
        _ => 67.,
    }
}

fn label(ui: &Ui, cell: Rect, text: String, heading: bool, left: bool) {
    let area = cell.shrink2(vec2(4., 2.));
    let ink = ui.visuals().text_color();
    let font = FontId::proportional(if heading { 11. } else { 12. });
    let painter = ui.painter_at(area);
    let galley = painter.layout(text.clone(), font, ink, area.width());
    let size = galley.size();
    let x = if left { area.left() } else { area.center().x - size.x * 0.5 };
    painter.galley(pos2(x, (area.center().y - size.y * 0.5).max(area.top())), galley, ink);
    if size.y > area.height() || size.x > area.width() {
        ui.interact(cell, ui.id().with(("catalogue label", cell.min.x.to_bits(), cell.min.y.to_bits())), Sense::hover())
            .on_hover_text(text);
    }
}

struct Layout {
    widths: Vec<f32>,
    width: f32,
}

impl Layout {
    fn row(&self, ui: &mut Ui, height: f32, fill: egui::Color32, mut content: impl FnMut(&Ui, usize, Rect)) -> Rect {
        let (row, _) = ui.allocate_exact_size(vec2(self.width, height), Sense::hover());
        let p = ui.painter_at(row);
        p.rect_filled(row, 0., fill);
        let mut x = row.left();
        let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
        for (i, &w) in self.widths.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(x, row.top()), vec2(w, height));
            if ui.is_rect_visible(cell) {
                content(ui, i, cell);
                p.line_segment([cell.right_top(), cell.right_bottom()], stroke);
            }
            x += w;
        }
        p.line_segment([row.left_bottom(), row.right_bottom()], stroke);
        row
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut Ui,
    m: &Model,
    table: &Table,
    fields: &[Field],
    headings: &[String],
    selected: &[bool],
    format: impl Fn(usize, &Column, &Value) -> String,
    mut pick: impl FnMut(&mut Ui, usize, Rect),
) -> Rect {
    // Respect individual words in translated headers. Limit long strings
    // without spaces to leave the remaining columns reachable.
    let font = FontId::proportional(11.);
    let ink = ui.visuals().text_color();
    let widths: Vec<_> = headings
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let minimum = width(fields.get(i).map_or("", |f| &f.name));
            label
                .split_whitespace()
                .map(|word| (ui.painter().layout_no_wrap(word.into(), font.clone(), ink).size().x.ceil() + 9.).min(146.))
                .fold(minimum, f32::max)
        })
        .collect();
    let total = widths.iter().sum::<f32>();
    let scale = ((ui.available_width() - 12.) / total.max(1.)).clamp(1., 1.8);
    let layout = Layout { widths: widths.iter().map(|w| w * scale).collect(), width: total * scale };
    let tall = fields.iter().any(|f| f.formula.is_none() && schedule::is_preview(&f.name));
    let row_height = if tall { 64. } else { 38. };
    let area = ScrollArea::horizontal().id_salt("catalogue columns").show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        let height = headings
            .iter()
            .zip(&layout.widths)
            .map(|(label, w)| ui.painter().layout(label.clone(), font.clone(), ink, *w - 8.).size().y + 6.)
            .fold(60., f32::max)
            .min(100.);
        let header = layout.row(ui, height, ui.visuals().widgets.inactive.bg_fill, |ui, i, rect| {
            label(ui, rect, headings[i].clone(), true, false);
        });
        let count = table.rows.len() + usize::from(table.totals.is_some());
        let body = ScrollArea::vertical().id_salt("catalogue rows").show_rows(ui, row_height, count, |ui, range| {
            ui.set_min_width(layout.width);
            for j in range {
                let Some(row) = table.rows.get(j).or(table.totals.as_ref()) else { continue };
                let ids = table.ids.get(j).map(Vec::as_slice).unwrap_or_default();
                let color = if selected.get(j) == Some(&true) {
                    ui.visuals().selection.bg_fill.gamma_multiply(0.5)
                } else if j % 2 == 0 {
                    ui.visuals().faint_bg_color
                } else {
                    pal().surface
                };
                let rect = layout.row(ui, row_height, color, |ui, i, rect| {
                    let Some(v) = row.get(i) else { return };
                    let field = fields.get(i).filter(|f| f.formula.is_none()).map_or("", |f| f.name.as_str());
                    if field == "Color"
                        && let Some(rgb) = v.as_str().and_then(schedule::swatch)
                    {
                        ui.painter_at(rect).rect_filled(rect.shrink(5.), 1., egui::Color32::from_rgb(rgb.0, rgb.1, rgb.2));
                    } else if let Some(&id) = ids.first()
                        && schedule::is_preview(field)
                    {
                        let box_ = rect.shrink2(vec2(5., 5.));
                        let painter = ui.painter_at(box_);
                        for line in schedule::preview(m, id, field, box_.width(), box_.height()) {
                            painter.line_segment(line.map(|(x, y)| box_.min + vec2(x, y)), (1., ui.visuals().text_color()));
                        }
                    } else {
                        let value = if i == 0 && ids.is_empty() && v.is_null() {
                            t("Total").to_string()
                        } else {
                            let s = format(i, &table.columns[i], v);
                            match field {
                                "Handing" => t(&s).to_string(),
                                "Category" if !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()) => {
                                    crate::lang::category(&s, false)
                                }
                                _ => s,
                            }
                        };
                        label(ui, rect, value, false, matches!(field, "Library Part Name" | "Material" | "Surface" | "Layer"));
                    }
                });
                if !ids.is_empty() {
                    let visible = rect.intersect(ui.clip_rect());
                    if visible.is_positive() {
                        pick(ui, j, visible);
                    }
                }
            }
        });
        header.union(body.inner_rect)
    });
    area.inner.intersect(area.inner_rect)
}
