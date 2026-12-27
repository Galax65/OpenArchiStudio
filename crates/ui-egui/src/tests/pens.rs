//! A pen is chosen in one kind of field everywhere: its number, and the palette its sample opens; a line weight from a list
//! that shows how heavy each is.

use super::*;
use openarchistudio_core::pen::Pen;

fn dimension_type(h: &mut Harness<BimApp>) -> String {
    let model = h.state().session.model.clone();
    let name = model.default_type("dimension").map_or_else(|| model.dimension_types.keys().next().cloned().unwrap(), str::to_owned);
    // Its own pens are asked for where the view has a set of pens.
    h.state_mut().dimension_type_dialog = Some(crate::dimtypes::DimensionTypeDialog::new(&model, name.clone(), Vec::new()));
    h.run();
    name
}

fn with_pens() -> Harness<'static, BimApp> {
    let mut s = openarchistudio_core::engine::Session::default();
    s.script(BOX).unwrap();
    let set = openarchistudio_core::pen_sets::standard().as_ref().clone();
    s.model_mut().pen_sets.sets.insert(1, std::sync::Arc::new(set));
    s.model_mut().pen_sets.model = 1;
    let mut h = app(BOX);
    h.state_mut().session = s;
    h.run();
    h
}

#[test]
fn a_dimension_types_pens_and_weights_are_picked_from_their_palettes() {
    let mut h = with_pens();
    let name = dimension_type(&mut h);
    press(&mut h, "Dimension line pen: Pen palette");
    assert!(h.query_by_label("Pen 12").is_some() && h.query_by_label("Pen 255").is_some(), "every pen of the set");
    press(&mut h, "Pen 12");
    assert!(h.query_by_label("Pen 12").is_none(), "a pick closes it");
    choose(&mut h, "Line Weight", "13 · 0.70 mm");
    press(&mut h, "OK");
    let ty = &h.state().session.model.dimension_types[&name];
    assert_eq!((ty.line_number, ty.line_pen), (12, Pen(13)));
    // Back to the dimension's own pen.
    dimension_type(&mut h);
    press(&mut h, "Dimension line pen: Pen palette");
    press(&mut h, "Inherit pen");
    press(&mut h, "OK");
    assert_eq!(h.state().session.model.dimension_types[&name].line_number, 0);
}

/// The windows a pen is chosen in, light and dark: `OPENARCHISTUDIO_PENS_DUMP` names the folder.
#[test]
fn pictures_of_the_pen_fields() {
    let Some(folder) = std::env::var_os("OPENARCHISTUDIO_PENS_DUMP") else { return };
    let folder = std::path::PathBuf::from(folder);
    for (dark, look) in [(false, "light"), (true, "dark")] {
        let mut h = with_pens();
        if dark {
            h.ctx.set_theme(egui::Theme::Dark);
        }
        let shot = |h: &mut Harness<BimApp>, name: &str| {
            h.run();
            h.render().unwrap().save(folder.join(format!("{name}-{look}.png"))).unwrap();
        };
        dimension_type(&mut h);
        shot(&mut h, "dimension");
        press(&mut h, "Dimension line pen: Pen palette");
        shot(&mut h, "dimension-pens");
        key(&mut h, Key::Escape);
        list_field(&h, "Line Weight").click_accesskit();
        shot(&mut h, "dimension-weights");
        h.state_mut().dimension_type_dialog = None;
        let model = h.state().session.model.clone();
        h.state_mut().constructions = Some(crate::constructions::Dialog::new(&model));
        shot(&mut h, "constructions");
        h.state_mut().constructions = None;
        h.state_mut().object_styles_dialog = Some(crate::objectstyles::ObjectStylesDialog::new(&model));
        shot(&mut h, "object-styles");
        h.state_mut().object_styles_dialog = None;
        h.state_mut().line_styles_dialog = Some(crate::linestyles::LineStylesDialog::new(&model));
        shot(&mut h, "line-styles");
        h.state_mut().line_styles_dialog = None;
        h.state_mut().open_graphic_overrides(true);
        shot(&mut h, "overrides");
    }
}
