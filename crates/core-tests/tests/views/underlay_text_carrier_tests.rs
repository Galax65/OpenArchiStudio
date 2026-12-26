use openarchistudio_core::render;
use openarchistudio_core::render::Drawing;
use openarchistudio_core::render::Part;
use openarchistudio_core::render::Prim;
use openarchistudio_core::render::Rgb;
use openarchistudio_core::render::View;
use openarchistudio_core::underlay::*;

#[test]
fn text_carrier_underlay_keeps_paint_and_hides_annotation() {
    let m = openarchistudio_core::engine::Session::new().model;
    let view = View { scale: 1.0, cx: 0.0, cy: 0.0, width: 200, height: 100, angle: 0.0 };
    let layout = openarchistudio_core::text::layout(&openarchistudio_core::text::TextType::default(), "Notes", &[]);
    let make = |wrapped: bool| {
        let mut d = Drawing::new(view);
        render::lettering(&mut d, &layout, render::NoteFrame { at: (10.0, 10.0), k: 5.0, angle: 0.2 }, Rgb(COLOR[0], COLOR[1], COLOR[2]));
        if !wrapped {
            d.prims = d.prims.iter().flat_map(Prim::paint).cloned().collect();
            d.parts = vec![Part::Text; d.prims.len()];
            d.owners = vec![None; d.prims.len()];
        }
        d
    };
    let mut u = Underlay { fills: false, hide_annotation: false, ..Underlay::of(m.guid(100000)) };
    assert_eq!(render::svg(&restyle(&m, &u, make(true), view)), render::svg(&restyle(&m, &u, make(false), view)));
    u.hide_annotation = true;
    assert!(restyle(&m, &u, make(true), view).prims.is_empty());
}
