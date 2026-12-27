//! The stored pixels or PDF page stay shared. Only this placement changes.
use super::*;
use egui::{DragValue, Ui};
use openarchistudio_core::model::PlacedImage;
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picture {
    pub(super) image: PlacedImage,
    pub(super) layer: Option<u32>,
}

fn number(ui: &mut Ui, label: &str, n: &mut f64, range: std::ops::RangeInclusive<f64>, suffix: &str) -> bool {
    ui.horizontal(|ui| {
        caption(ui, 144., t(label));
        ui.add_sized([144., 22.], DragValue::new(n).speed(0.25).range(range).clamp_existing_to_range(false).max_decimals(3).suffix(suffix))
            .changed()
    })
    .inner
}

impl BimApp {
    pub(super) fn picture_panel(&self, ui: &mut Ui, d: &mut SelectTitleBlock, id: Id, source: &PlacedImage) {
        let m = &self.session.model;
        let asset = source.source_picture(m);
        let item = d.pictures.entry(id).or_insert_with(|| Picture { image: source.clone(), layer: Some(m.project_layer(id)) });
        let im = &mut item.image;
        let pixels = asset.map(|a| a.size());
        section(ui, msg!("Identification"), true, |ui| {
            field(ui, msg!("Drawing ID"), &format!("#{id}"));
            field(ui, "Source", asset.map_or(t(msg!("Missing")), |a| a.name()));
            field(ui, "File", im.path.as_deref().unwrap_or(t(msg!("Stored in project"))));
            if let Some(page) = im.page {
                field(ui, "PDF", &page.to_string());
            }
            if let Some((w, h)) = pixels {
                field(ui, "Image", &format!("{w} × {h} px"));
            }
            self.drawing_update_fields(
                ui,
                &mut d.updates,
                &mut d.drawing_status,
                id,
                Update { manual: source.manual_update, stored: !source.external_only },
                source.path.is_some() && asset.is_some(),
            );
        });
        section(ui, msg!("Size and appearance"), false, |ui| {
            number(ui, "Width", &mut im.width, 0.01..=10000000., " mm");
            if let Some(mut height) = im.height(m) {
                let old = height;
                if number(ui, "Height", &mut height, 0.01..=10000000., " mm") && old > 0. {
                    im.width *= height / old;
                }
            }
            if let Some([pw, _]) = im.paper(m) {
                let mut scale = pw / im.width;
                if number(ui, msg!("Drawing scale"), &mut scale, 0.001..=100000., "") {
                    im.width = pw / scale;
                }
            } else if let Some((w, _)) = pixels {
                let mut dpi = w as f64 * 25.4 / im.width;
                if number(ui, msg!("Resolution"), &mut dpi, 0.01..=100000., " dpi") {
                    im.width = w as f64 * 25.4 / dpi;
                }
            }
            number(ui, msg!("Rotation"), &mut im.angle, -36000.0..=36000., "°");
            ui.horizontal(|ui| {
                caption(ui, 144., t("Mirror"));
                ui.checkbox(&mut im.flip_x, "X");
                ui.checkbox(&mut im.flip_y, "Y");
                ui.checkbox(&mut im.front, t(msg!("In front of drawings")));
            });
        });
        section(ui, msg!("Drawing frame"), false, |ui| {
            let mut custom = im.crop.is_some();
            if ui.checkbox(&mut custom, t(msg!("Crop drawing to frame"))).changed() {
                im.crop = custom.then_some([0., 0., 1., 1.]);
            }
            if let Some(crop) = &mut im.crop {
                for (i, key) in ["Left", "Bottom", "Right", "Top"].iter().enumerate() {
                    let mut margin = if i < 2 { crop[i] * 100. } else { (1. - crop[i]) * 100. };
                    let max = if i < 2 { crop[i + 2] * 100. } else { (1. - crop[i - 2]) * 100. };
                    if number(ui, key, &mut margin, f64::NEG_INFINITY..=(max.min(100.) - 0.001), " %") {
                        crop[i] = if i < 2 { margin / 100. } else { 1. - margin / 100. };
                    }
                }
            }
        });
        section(ui, msg!("Placement on layout"), false, |ui| {
            number(ui, "X", &mut im.at.0, -1e7..=1e7, " mm");
            number(ui, "Y", &mut im.at.1, -1e7..=1e7, " mm");
        });
        ui.horizontal(|ui| {
            ui.label(t("Layer"));
            self.layer_field(ui, &mut item.layer, false);
        });
    }
}
impl Picture {
    pub(super) fn commands(&self, id: Id, app: &BimApp, out: &mut Vec<(&str, serde_json::Value)>) {
        let im = &self.image;
        if let Some(Element::Image(old)) = app.session.model.elements.get(id)
            && im != old
        {
            out.push(("modify",json!({"id":id,"width":im.width,"at":im.at,"crop":im.crop,"angle":openarchistudio_core::model::normalize_angle(im.angle),"front":im.front,"flip_x":im.flip_x,"flip_y":im.flip_y})));
        }
        app.push_layer_change(id, self.layer, out);
    }
}
