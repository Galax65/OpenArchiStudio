//! Title block objects, as Revit's: an object of category `title_block`, two-dimensional as an annotation object is, its
//! millimetres the paper's, its 0,0 the paper's bottom left corner. Nothing about it is special but its paper: each type's is
//! its [`SHEET_WIDTH`] by its [`SHEET_HEIGHT`], two length type parameters every title block has, edited in Object Types as
//! any other object's, so another size is another type. An object has a drawing area (two corners, numbers or formulas,
//! inside every type's paper), where views are placed, and whether the standard's folding marks print (`folding_marks`).
//! [`starter`] is what a new one begins as: one type of the standard's paper, reference planes on its right and top edges
//! held to the paper by dimensions labelled with its width and height (its left and bottom edges are the centre datums), and
//! the standard's border and title box drawn as lines that follow every type.

use super::CENTER_FRONT_BACK;
use super::CENTER_LEFT_RIGHT;
use super::Expr;
use super::ObjectDefinition;
use super::Val;
use crate::geom::P2;
use crate::model::Model;
use openarchistudio_i18n::msg;
pub use openarchistudio_parametric::object::title_block::*;
use serde_json::json;
use std::collections::BTreeMap;

/// A new title block object in the active standard of `m`: one type of its default paper, landscape, named for it; reference
/// planes on the paper's right and top edges, each held by a dimension labelled with Sheet Width or Sheet Height so they
/// follow every type; the standard's border at its margins and its title box in the border's bottom right corner, drawn in
/// Wide Lines, each corner a formula of the paper's width and height; its drawing area the border's inside over the box.
pub fn starter(m: &Model) -> Result<ObjectDefinition, String> {
    let size = m.standard().default_sheet_size();
    let P2(w, h) = crate::model::paper(size).unwrap_or(P2(420.0, 297.0));
    let name = crate::model::named_paper(size).map_or_else(|| format!("{w} x {h}"), str::to_string);
    let margins = m.standard_margins(size);
    let (l, b, r, t) = (margins.left, margins.bottom, margins.right, margins.top);
    let box_w = margins.title_width.min(w - l - r).max(0.0);
    let box_h = margins.title_height.min(h - b - t).max(0.0);
    let right = format!("{SHEET_WIDTH} - {r}");
    let top = format!("{SHEET_HEIGHT} - {t}");
    let box_left = format!("{SHEET_WIDTH} - {}", r + box_w);
    let box_top = b + box_h;
    let wide = "Wide Lines";
    let (on_right, on_top) = (crate::ids::Guid::new(), crate::ids::Guid::new());
    let object = json!({
        "category": "title_block",
        "parameters": [
            {"name": SHEET_WIDTH, "kind": "length", "value": w},
            {"name": SHEET_HEIGHT, "kind": "length", "value": h},
        ],
        "types": {name: {}},
        "planes": [
            {"guid": on_right, "name": SHEET_RIGHT, "start": [w, -50.0, 0.0], "end": [w, h + 50.0, 0.0], "up": [0.0, 0.0, 1.0], "reference": "right"},
            {"guid": on_top, "name": SHEET_TOP, "start": [-50.0, h, 0.0], "end": [w + 50.0, h, 0.0], "up": [0.0, 0.0, 1.0], "reference": "top"},
        ],
        "dimensions": [
            {"view": "plan", "refs": [{"plane": CENTER_LEFT_RIGHT}, {"plane": on_right}], "at": [0.0, -25.0, 0.0], "label": SHEET_WIDTH},
            {"view": "plan", "refs": [{"plane": CENTER_FRONT_BACK}, {"plane": on_top}], "at": [-25.0, 0.0, 0.0], "label": SHEET_HEIGHT},
        ],
        "symbols": [
            {"line": [[l, b], [&right, b], [&right, &top], [l, &top], [l, b]], "style": wide},
            {"line": [[&box_left, b], [&box_left, box_top], [&right, box_top]], "style": wide},
        ],
    });
    let mut f: ObjectDefinition = serde_json::from_value(object).map_err(|e| e.to_string())?;
    f.drawing_area = Some([[Expr::Number(l), Expr::Number(box_top)], [Expr::Formula(right), Expr::Formula(top)]]);
    f.check(&|_| true)?;
    Ok(f)
}

/// Whose value a title block placed on a sheet reads of project parameter `name`, when it isn't the title block's own:
/// `sheet` for a parameter for sheets, `project` for one of the project's information, and not for title blocks. None
/// for any other element, or a parameter the title block holds itself.
pub fn read_from(m: &Model, e: &crate::model::Element, name: &str) -> Option<&'static str> {
    if m.parameter_category(e) != "titleblock" {
        return None;
    }
    let p = m.parameters.get(name)?;
    let is = |c: &str| p.categories.iter().any(|x| x == c);
    if is("titleblock") {
        None
    } else if is("sheet") {
        Some("sheet")
    } else if is("project") {
        Some("project")
    } else {
        None
    }
}

/// What title block `a` (of object `f`) is drawn with on its sheet: its parameters' values, its own and its type's, and over
/// them each [`BUILT_IN`] parameter's, the sheet's value of each of its parameters for sheets and the project's of those of
/// the project's information ([`read_from`]).
pub fn values_on(m: &Model, a: &crate::model::Annotation, f: &ObjectDefinition) -> Result<BTreeMap<String, Val>, String> {
    let own: BTreeMap<String, serde_json::Value> =
        a.params.iter().filter(|(k, _)| f.parameters.iter().any(|p| p.name == **k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut values = m.paper_values(f, &a.type_name, &own)?;
    let Some(sheet) = m.sheet(a.view) else { return Ok(values) };
    let said = crate::titleblock::values(m, a.view, &crate::sheet::scale_text(m, a.view));
    for (name, key) in BUILT_IN {
        values.insert((*name).to_string(), Val::Text(said.get(*key).cloned().unwrap_or_default()));
    }
    subset_counts(m, f, &mut values);
    let info = m.project_info().map(|(_, i)| &i.params);
    for p in &f.parameters {
        let Some(pp) = m.parameters.get(&p.name) else { continue };
        let is = |c: &str| pp.categories.iter().any(|x| x == c);
        let given = if is("titleblock") {
            None
        } else if is("sheet") {
            sheet.params.get(&p.name)
        } else if is("project") {
            info.and_then(|i| i.get(&p.name))
        } else {
            None
        };
        let v = match given {
            Some(serde_json::Value::String(t)) => Val::Text(t.clone()),
            Some(serde_json::Value::Number(n)) => n.as_f64().map_or(Val::Text(n.to_string()), Val::Number),
            Some(serde_json::Value::Bool(b)) => Val::Number(if *b { 1.0 } else { 0.0 }),
            Some(_) | None if is("sheet") || is("project") => Val::Text(String::new()),
            _ => continue,
        };
        values.insert(p.name.clone(), v);
    }
    Ok(values)
}

/// Count nested sheets once, including when several labels read the same
/// subset. An absent folder must not fall back to the whole book.
fn subset_counts(m: &Model, f: &ObjectDefinition, values: &mut BTreeMap<String, Val>) {
    use crate::browser::{Folder, Item};
    use crate::ids::Guid;

    fn count(m: &Model, folder: &Folder, totals: &mut BTreeMap<Guid, usize>) -> usize {
        let direct = folder.items.iter().filter(|item| matches!(item, Item::View(id) if m.sheet(*id).is_some())).count();
        let total = direct + folder.folders.iter().map(|child| count(m, child, totals)).sum::<usize>();
        totals.insert(folder.guid, total);
        total
    }

    let totals = std::cell::OnceCell::new();
    for label in f.symbols.iter().filter_map(|s| s.text.as_ref()) {
        for field in super::label_parameters(&label.value).unwrap_or_default() {
            let Some(id) = counted_subset(field) else { continue };
            let counts = totals.get_or_init(|| {
                let mut counts = BTreeMap::new();
                for folder in &m.browser.sheets.folders {
                    count(m, folder, &mut counts);
                }
                counts
            });
            values.insert(field.to_owned(), Val::Text(counts.get(&id).map(usize::to_string).unwrap_or_default()));
        }
    }
}

/// What the title block on sheet `sheet` letters, label by label as drawn: nothing for a sheet with none.
pub fn lettered(m: &Model, sheet: impl crate::model::Key) -> Result<Vec<String>, String> {
    let Some((_, a)) = m.title_block_on(sheet) else { return Ok(Vec::new()) };
    let f = m.objects.get(&a.object).ok_or_else(|| format!("there's no object `{}`", a.object))?;
    let values = values_on(m, a, f)?;
    Ok(super::annotation::marks_indexed(f, &values)?
        .into_iter()
        .filter_map(|(_, mark)| match mark {
            super::annotation::PaperMark::Label { text, .. } => Some(text),
            _ => None,
        })
        .collect())
}

/// The name of the type of a title block of paper `paper`, mm, given as `size` (`A1`, `500 x 300`): its named size, or its
/// width by height, with "Portrait" after a named size stood up.
pub fn type_name(size: &str, paper: P2) -> String {
    match crate::model::named_paper(size) {
        Some(n) if crate::model::paper(n).is_some_and(|p| p.0 >= p.1) == (paper.0 >= paper.1) => n.to_string(),
        Some(n) => format!("{n} {}", msg!("Portrait")),
        None => format!("{} x {}", paper.0, paper.1),
    }
}

/// The title block object a project gets when it has none: its standard's own title block where the standard has one
/// (made an object, [`from_old`]), else [`starter`] with labels in its box of the project's name and its information's client
/// and number, and the sheet's name, scale and number, where the built-in title box lettered them. Its name, and it.
pub fn default_object(m: &Model) -> Result<(String, ObjectDefinition), String> {
    let definition = m.standard_definition();
    if let Some((name, tb)) = definition.adopted_title_block() {
        let size = m.standard().default_sheet_size();
        let paper = crate::model::paper(size).unwrap_or(P2(420.0, 297.0));
        return Ok((name.to_string(), from_old(m, tb, &[(type_name(size, paper), paper)], &BTreeMap::new())?));
    }
    let mut f = starter(m)?;
    let size = m.standard().default_sheet_size();
    let margins = m.standard_margins(size);
    let (r, b) = (margins.right, margins.bottom);
    let x = |from_right: f64| json!(format!("{SHEET_WIDTH} - {}", r + from_right));
    let w = margins.title_width;
    let label = |at: [serde_json::Value; 2], height: f64, align: &str, name: &str, sample: &str| {
        json!({"text": {"at": at, "height": height, "value": "", "align": align, "valign": "bottom",
            "parts": [{"parameter": name, "sample": sample}]}})
    };
    let more: Vec<serde_json::Value> = vec![
        label([x(w - 4.0), json!(b + 31.0)], 5.0, "left", "Project Name", "PROJECT"),
        label([x(4.0), json!(b + 34.5)], 2.5, "right", "Client Name", "CLIENT"),
        json!({"text": {"at": [x(4.0), json!(b + 29.0)], "height": 2.0, "value": "", "align": "right", "valign": "bottom",
            "parts": [{"parameter": "Project Number", "sample": "0001"}, {"parameter": "Project Status", "sample": "STATUS"},
                {"parameter": "Project Issue Date", "sample": "DATE"}]}}),
        label([x(w - 4.0), json!(b + 15.25)], 3.5, "left", "Sheet Name", "SHEET NAME"),
        label([x(w - 4.0), json!(b + 6.0)], 2.0, "left", "Scale", "1 : 100"),
        label([x(25.0), json!(b + 9.5)], 7.0, "center", "Sheet Number", "A101"),
    ];
    let mut symbols: Vec<super::Symbol> = serde_json::from_value(serde_json::Value::Array(more)).map_err(|e| e.to_string())?;
    // The built-in box's rules: across over the sheet's name, and up beside its number.
    let rules: Vec<super::Symbol> = serde_json::from_value(json!([
        {"line": [[x(w), b + 26.0], [x(0.0), b + 26.0]], "style": "Medium Lines"},
        {"line": [[x(50.0), b], [x(50.0), b + 26.0]], "style": "Medium Lines"},
    ]))
    .map_err(|e| e.to_string())?;
    f.symbols.extend(rules);
    f.symbols.append(&mut symbols);
    // As the built-in box: views go anywhere in the border, clear of the box.
    f.drawing_area = None;
    f.check(&|_| true)?;
    Ok((m.language.word(DEFAULT).to_string(), f))
}

/// An old title block `tb` (FORMAT 21 and older, a DXF read or a starter's) as a title block object of a type for each of
/// `papers` (name, paper): the standard's border unless it draws its own, its lines, fills and lettering moved to where it
/// stood, the bottom right corner inside the border, `{KEY}` lettering as labels (an automatic field's the built-in parameter
/// it is), its sheet fields instance parameters and its project fields type parameters of the value `values` gives them
/// (else their default). Its logos wait for pictures in objects.
pub fn from_old(
    m: &Model,
    tb: &crate::titleblock::TitleBlock,
    papers: &[(String, P2)],
    values: &BTreeMap<String, String>,
) -> Result<ObjectDefinition, String> {
    from_old_named(m, tb, papers, values).map(|(f, _)| f)
}

/// [`from_old`], and the parameter each of `tb`'s fields became, by its uppercase key.
pub fn from_old_named(
    m: &Model,
    tb: &crate::titleblock::TitleBlock,
    papers: &[(String, P2)],
    values: &BTreeMap<String, String>,
) -> Result<(ObjectDefinition, BTreeMap<String, String>), String> {
    use crate::titleblock::Scope;
    let first = papers.first().map_or(P2(420.0, 297.0), |(_, p)| *p);
    let size = crate::model::PAPER_SIZES
        .iter()
        .find(|s| crate::model::paper(s).is_some_and(|p| p == first || P2(p.1, p.0) == first))
        .copied()
        .unwrap_or("A3");
    let margins = m.standard_margins(size);
    // A point of it, where it stands: from the paper's right edge, as formulas of its width.
    let from_right = margins.right + tb.width;
    let x = |px: f64| {
        let d = from_right - px;
        if d >= 0.0 { json!(format!("{SHEET_WIDTH} - {d}")) } else { json!(format!("{SHEET_WIDTH} + {}", -d)) }
    };
    let y = |py: f64| json!(margins.bottom + py);
    let at = |p: P2| json!([x(p.0), y(p.1)]);
    let mut parameters = vec![
        json!({"name": SHEET_WIDTH, "kind": "length", "value": first.0}),
        json!({"name": SHEET_HEIGHT, "kind": "length", "value": first.1}),
    ];
    let mut names = BTreeMap::new();
    for field in &tb.fields {
        let key = field.key.to_ascii_uppercase();
        if built_in_of_key(&key).is_some() {
            continue;
        }
        // Its label, as a parameter's name says it: what a name can't hold a space, so `Розробив — ПІБ` is `Розробив ПІБ`.
        let mut name = field
            .shown()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '_' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !super::nameable(&name)
            || is_built_in(&name)
            || name == SHEET_WIDTH
            || name == SHEET_HEIGHT
            || names.values().any(|n| *n == name)
        {
            name = key.clone();
        }
        let value = match field.scope {
            Scope::Sheet => field.default.clone(),
            Scope::Project => values.get(&key).filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| field.default.clone()),
        };
        parameters.push(json!({"name": name, "kind": "text", "instance": field.scope == Scope::Sheet, "value": value}));
        names.insert(key, name);
    }
    let named = |key: &str| -> String {
        let key = key.to_ascii_uppercase();
        built_in_of_key(&key).map(str::to_string).or_else(|| names.get(&key).cloned()).unwrap_or(key)
    };
    let style_of = |pen: crate::pen::Pen| -> String {
        let n = pen.0;
        let mut by_pen: Vec<(&String, &crate::lines::LineStyle)> =
            m.line_styles.iter().filter(|(_, s)| s.pattern.is_none() && s.color == [0, 0, 0]).collect();
        by_pen.sort_by_key(|(_, s)| (i32::from(s.pen.0) - i32::from(n)).abs());
        by_pen.first().map_or_else(|| crate::lines::THIN.to_string(), |(k, _)| (*k).clone())
    };
    let mut symbols = Vec::new();
    if !tb.template_border {
        let (l, b, r, t) = (margins.left, margins.bottom, margins.right, margins.top);
        let (rx, ty) = (format!("{SHEET_WIDTH} - {r}"), format!("{SHEET_HEIGHT} - {t}"));
        symbols.push(json!({"line": [[l, b], [&rx, b], [&rx, &ty], [l, &ty], [l, b]], "style": style_of(crate::pen::Pen::BORDER)}));
    }
    for s in &tb.lines {
        let mut pts: Vec<serde_json::Value> = s.points.iter().map(|p| at(*p)).collect();
        if s.closed
            && let Some(p) = s.points.first()
        {
            pts.push(at(*p));
        }
        let mut sym = json!({"line": pts, "style": style_of(s.pen)});
        if let Some(c) = s.color {
            sym["color"] = json!(c);
        }
        symbols.push(sym);
    }
    for fill in &tb.fills {
        let rings: Vec<Vec<serde_json::Value>> = fill.rings.iter().map(|r| r.iter().map(|p| at(*p)).collect()).collect();
        let mut sym = json!({"fill": {"rings": rings, "type": crate::fills::SOLID_BLACK}});
        if let Some(c) = fill.color {
            sym["color"] = json!(c);
        }
        symbols.push(sym);
    }
    for text in &tb.texts {
        let align = match text.align {
            crate::titleblock::Align::Left => "left",
            crate::titleblock::Align::Center => "center",
            crate::titleblock::Align::Right => "right",
        };
        let keys = crate::titleblock::keys_in(&text.text);
        let mut label = json!({"at": at(text.at), "height": text.size, "align": align, "valign": "bottom"});
        match crate::titleblock::whole_key(&text.text) {
            Some(key) => {
                label["value"] = json!("");
                label["parts"] = json!([{"parameter": named(&key)}]);
            }
            None => {
                let mut v = text.text.clone();
                for key in &keys {
                    v = v.replace(&format!("{{{key}}}"), &format!("{{{}}}", named(key)));
                }
                label["value"] = json!(v);
            }
        }
        if text.angle != 0.0 {
            label["angle"] = json!(text.angle);
        }
        if let Some([w, _]) = text.wrap {
            label["wrap"] = json!(w);
        }
        let mut sym = json!({"text": label});
        if let Some(c) = text.color {
            sym["color"] = json!(c);
        }
        symbols.push(sym);
    }
    let types: serde_json::Map<String, serde_json::Value> =
        papers.iter().map(|(n, p)| (n.clone(), json!({SHEET_WIDTH: p.0, SHEET_HEIGHT: p.1}))).collect();
    let mut f: ObjectDefinition = serde_json::from_value(json!({
        "category": "title_block",
        "parameters": parameters,
        "types": if types.is_empty() { json!({type_name(size, first): {}}) } else { serde_json::Value::Object(types) },
        "symbols": symbols,
    }))
    .map_err(|e| e.to_string())?;
    f.drawing_area = tb.drawing_area.map(|[lo, hi]| [[Expr::Number(lo.0), Expr::Number(lo.1)], [Expr::Number(hi.0), Expr::Number(hi.1)]]);
    f.check(&|_| true)?;
    Ok((f, names))
}
