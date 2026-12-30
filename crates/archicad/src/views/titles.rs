//! An optional title is a separate placed part owned by the drawing.
//! Its current inputs decide which fields are live and its own measured
//! box includes manual offsets that the clipping polygon cannot supply.
use super::*;
use openarchistudio_core::{model::ViewportTitle, object::Align};

fn inputs(v: Data<'_>) -> Result<Value> {
    let count = v.int(57)?;
    require(count <= 8192 && count <= v.0.len().saturating_sub(73) / 72, "drawing title inputs")?;
    let end = 73 + count * 72;
    let mut fields = serde_json::Map::new();
    for i in 0..count {
        let at = 73 + i * 72;
        if v.byte(at + 2)? != 0 || !matches!(v.short(at)?, 0 | 2..=4 | 11..=13) {
            continue;
        }
        require(v.int(at + 60)? <= 65536, "drawing title field extent")?;
        let row = source_parameters::field(v, at, end)?;
        let name = row.name.to_ascii_lowercase();
        if name.starts_with("gs_show_") && !matches!(name.as_str(), "gs_show_drawing_name" | "gs_show_drawing_scale") {
            require(row.value == false, "additional drawing title fields")?;
        }
        require(fields.insert(name, row.value).is_none(), "duplicate drawing title field")?;
    }
    Ok(Value::Object(fields))
}

fn layout(p: &Value, title: &str, [left, right, bottom, top]: [f64; 4], [lo, hi]: [P2; 2], scale: f64) -> Result<ViewportTitle> {
    let number = |name: &str| p[name].as_f64().ok_or_else(|| format!("unknown title value {name}"));
    let pen = |name: &str| p[name].as_u64().and_then(|n| u8::try_from(n).ok()).ok_or("drawing title pen");
    let close = |x: f64, y: f64| (x - y).abs() <= 0.01;
    require(
        !title.trim().is_empty()
            && p["ac_drawingname"] == title
            && p["gs_show_drawing_name"] == true
            && p["gs_boverride_drawing_name"] == false
            && p["gs_drawing_name_custom"] == false
            && p["gs_drawing_name_extension"] == false
            && number("gs_title_rotation_angle")? == 0.
            && p["ac_textstyle_1"] == 0
            && p["ac_titlefitmode"] == 1,
        "unsupported drawing title content",
    )?;
    let show_scale = p["gs_show_drawing_scale"].as_bool().ok_or("unknown drawing scale field")?;
    if show_scale {
        let ratio = p["ac_drawingscale"].as_str().and_then(|s| s.strip_prefix("1:")).and_then(|s| s.parse::<f64>().ok());
        require(p["gs_boverride_drawing_scale"] == false && ratio.is_some_and(|s| (s - scale).abs() <= 1e-6), "unverified drawing scale")?;
    }
    let size = number("ac_textsize_1")?;
    let width = right - left;
    require(width > 0. && close(width, number("gs_title_width")?) && (size..=size * 2.).contains(&(top - bottom)), "title dimensions")?;
    // In a single row the rule sits 1.6 cap heights below the top of
    // the part's box. The automatic form also supplies that line's exact
    // paper distance from the drawing, independently of the text height.
    let rule = top - 1.6 * size;
    let (align, width, offset, line_pen) = match (p["ac_manualposition"].as_bool(), p["gs_link_title_width"].as_bool()) {
        (Some(false), Some(true)) => {
            let gap = number("gs_offset_paper")?;
            require(
                close(left, lo.0)
                    && close(right, hi.0)
                    && close(rule, hi.1 + gap)
                    && close(width, number("gs_title_width_paper")?)
                    && number("gs_drawing_name_pos_x_paper")? == 0.
                    && number("gs_drawing_name_pos_y_paper")? == 0.,
                "title does not follow drawing frame",
            )?;
            (Align::Center, None, P2(0., gap), Some(pen("gs_title_pen")?))
        }
        (Some(true), Some(false)) => {
            require(
                !show_scale
                    && p["ititleconfiguration"] == 1
                    && ["upper", "middle", "bottom", "left", "right"].iter().all(|side| p[format!("gs_title_{side}_line")] == false),
                "unsupported manual drawing title",
            )?;
            // A manual placement can extend beyond the drawing (even
            // beyond the paper). Only the right-aligned name is printed.
            let delta = P2((right + left - hi.0 - lo.0) * 0.5, rule - hi.1);
            (Align::Right, Some(width), delta, None)
        }
        _ => return Err("unsupported drawing title placement".into()),
    };
    let title = ViewportTitle {
        text: title.into(),
        font: p["ac_textfont_1"].as_str().ok_or("drawing title font")?.to_owned(),
        pen: pen("ac_textpen_1")?,
        size,
        width,
        align,
        offset,
        line_pen,
        show_scale,
    };
    title.check()?;
    Ok(title)
}

pub(super) fn read(db: &Records, id: Id, pos: &DrawingPosition<'_>, frame: [P2; 2], scale: f64) -> Result<Option<ViewportTitle>> {
    let candidates = db.many(pos.v, "object");
    if candidates.is_empty() {
        return Ok(None);
    }
    let [key] = candidates.as_slice() else { return Err("ambiguous drawing title".into()) };
    let object = db.get(*key);
    require(
        db.link(object, "drawing")? == id && object.byte(124)? == 0 && object.number(145)? == 0.,
        "unverified drawing title placement",
    )?;
    let part = db.one(object, "part")?;
    let fields = inputs(db.one(part, "current-inputs")?)?;
    let bounds = objects::bounds_record(db.one(object, "bounds")?, object.number(129)?, object.number(137)?)?;
    layout(&fields, &pos.v.text(pos.title)?, bounds.map(|m| m * 1000.), frame, scale).map(Some)
}

#[test]
fn drawing_title_uses_its_own_manual_box_or_the_verified_frame_and_live_scale() {
    let mut fields = json!({
        "ac_drawingname":"Court","gs_show_drawing_name":true,"gs_boverride_drawing_name":false,
        "gs_drawing_name_custom":false,"gs_drawing_name_extension":false,"gs_title_rotation_angle":0.,
        "ac_textstyle_1":0,"ac_titlefitmode":1,"gs_show_drawing_scale":true,"gs_boverride_drawing_scale":false,
        "ac_drawingscale":"1:50","ac_textsize_1":2.5,"gs_title_width":90.,"ac_manualposition":false,"gs_link_title_width":true,
        "gs_offset_paper":3.,"gs_title_width_paper":90.,"gs_drawing_name_pos_x_paper":0.,"gs_drawing_name_pos_y_paper":0.,
        "gs_title_pen":8,"ac_textfont_1":"Sans","ac_textpen_1":3
    });
    let frame = [P2(20., 30.), P2(110., 130.)];
    let row = [20., 110., 132.7, 137.];
    let automatic = layout(&fields, "Court", row, frame, 50.).unwrap();
    assert_eq!(automatic.align, Align::Center);
    assert_eq!((automatic.offset, automatic.width, automatic.line_pen), (P2(0., 3.), None, Some(8)));
    assert!(automatic.show_scale);
    assert!(layout(&fields, "Court", row, frame, 25.).is_err());
    assert!(layout(&fields, "Park", row, frame, 50.).is_err());
    fields["ac_manualposition"] = json!(true);
    fields["gs_link_title_width"] = json!(false);
    fields["gs_show_drawing_scale"] = json!(false);
    fields["ititleconfiguration"] = json!(1);
    for side in ["upper", "middle", "bottom", "left", "right"] {
        fields[format!("gs_title_{side}_line")] = json!(false);
    }
    let manual = layout(&fields, "Court", [-5., 85., 144.7, 149.], frame, 50.).unwrap();
    assert_eq!(manual.align, Align::Right);
    assert_eq!((manual.offset, manual.width, manual.line_pen), (P2(-25., 15.), Some(90.), None));
    assert!(!manual.show_scale);
    fields["gs_title_bottom_line"] = json!(true);
    assert!(layout(&fields, "Court", row, frame, 50.).is_err());
}
