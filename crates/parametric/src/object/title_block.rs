//! What `object::title_block` has for the crates below `openarchistudio-model`, which holds the rest of it.

use super::Kind;
use super::ObjectDefinition;
use super::Val;
use super::number;
use crate::geom::P2;
use crate::model::MAX_PAPER;
use crate::model::MIN_PAPER;
use openarchistudio_i18n::msg;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::HashMap;

/// A title block type's paper's width, mm: a length type parameter every title block has.
pub const SHEET_WIDTH: &str = msg!("Sheet Width");

/// A title block type's paper's height, mm, as [`SHEET_WIDTH`].
pub const SHEET_HEIGHT: &str = msg!("Sheet Height");

/// The starter's reference plane on the paper's right edge, held at Sheet Width from Center (Left/Right).
pub const SHEET_RIGHT: &str = msg!("Sheet Right");

/// The starter's reference plane on the paper's top edge, held at Sheet Height from Center (Front/Back).
pub const SHEET_TOP: &str = msg!("Sheet Top");

impl ObjectDefinition {
    /// Whether it is a title block's.
    pub fn is_title_block(&self) -> bool {
        self.category == super::Category::TitleBlock
    }

    /// The paper its type `type_name` is, width and height in mm; none for a type it hasn't, one whose paper isn't one, or a
    /// object that isn't a title block's.
    pub fn paper(&self, type_name: &str) -> Option<P2> {
        if !self.is_title_block() {
            return None;
        }
        let values = self.values(type_name, &BTreeMap::new()).ok()?;
        paper_in(&values).ok()
    }

    /// What its canvas outlines for a type's worked-out `values`, never printed: its paper (`false`) and its drawing area
    /// (`true`), each by its least and greatest corners; nothing for an object that isn't a title block's, or a paper that isn't
    /// one.
    pub fn outlines(&self, values: &BTreeMap<String, Val>) -> Vec<([P2; 2], bool)> {
        let Some(P2(w, h)) = self.is_title_block().then(|| paper_in(values).ok()).flatten() else { return Vec::new() };
        let mut out = vec![([P2(0.0, 0.0), P2(w, h)], false)];
        if let Some([[x0, y0], [x1, y1]]) = &self.drawing_area {
            let mut read = HashMap::new();
            let mut at = |e| number(e, values, &mut read).ok();
            if let (Some(a), Some(b), Some(c), Some(d)) = (at(x0), at(y0), at(x1), at(y1)) {
                out.push(([P2(a, b), P2(c, d)], true));
            }
        }
        out
    }

    /// Its drawing area worked out for its type `type_name`, its least and greatest corners in paper mm; none when it has none.
    pub fn drawing_area_of(&self, type_name: &str) -> Result<Option<[P2; 2]>, String> {
        let Some([[x0, y0], [x1, y1]]) = &self.drawing_area else { return Ok(None) };
        let values = self.values(type_name, &BTreeMap::new())?;
        let mut read = HashMap::new();
        let mut at = |e| number(e, &values, &mut read);
        Ok(Some([P2(at(x0)?, at(y0)?), P2(at(x1)?, at(y1)?)]))
    }

    /// Whether it is a sound title block: Sheet Width and Sheet Height its length type parameters, a paper a sheet takes for
    /// each type, and a drawing area inside every paper; and that no other object says it has a drawing area or folding marks.
    pub fn check_title_block(&self) -> Result<(), String> {
        if !self.is_title_block() {
            if self.drawing_area.is_some() {
                return Err("`drawing_area` is a title block's option: where its sheet's views go".into());
            }
            if !self.folding_marks {
                return Err("`folding_marks` is a title block's option: whether its sheet prints the standard's".into());
            }
            return Ok(());
        }
        for name in [SHEET_WIDTH, SHEET_HEIGHT] {
            match self.parameters.iter().find(|p| p.name == name) {
                None => {
                    return Err(format!(
                        "a title block's paper is its type parameters `{SHEET_WIDTH}` and `{SHEET_HEIGHT}`, lengths; it has no `{name}`"
                    ));
                }
                Some(p) if p.instance || p.kind != Kind::Length => {
                    return Err(format!("`{name}` is a type parameter of length: each type is a paper, which a sheet takes from its type"));
                }
                Some(_) => {}
            }
        }
        for t in self.types.keys() {
            let values = self.values(t, &BTreeMap::new()).map_err(|e| format!("type `{t}`: {e}"))?;
            let paper = paper_in(&values).map_err(|e| format!("type `{t}`: {e}"))?;
            let Some(area) = self.drawing_area_of(t).map_err(|e| format!("type `{t}`: `drawing_area`: {e}"))? else { continue };
            let [P2(x0, y0), P2(x1, y1)] = area;
            let inside = |x: f64, w: f64| x.is_finite() && (-1e-6..=w + 1e-6).contains(&x);
            if !(inside(x0, paper.0) && inside(x1, paper.0) && inside(y0, paper.1) && inside(y1, paper.1)) {
                return Err(format!(
                    "type `{t}`: `drawing_area` [[{x0}, {y0}], [{x1}, {y1}]] runs off its paper, {} x {} mm",
                    paper.0, paper.1
                ));
            }
            if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
                return Err(format!(
                    "type `{t}`: `drawing_area` [[{x0}, {y0}], [{x1}, {y1}]] is its least corner, then its greatest, at least 1 mm apart"
                ));
            }
        }
        Ok(())
    }
}

/// The paper a title block type's worked-out `values` say, or why they say none a sheet takes.
fn paper_in(values: &BTreeMap<String, Val>) -> Result<P2, String> {
    let side = |name: &str| match values.get(name) {
        Some(Val::Number(x)) if x.is_finite() && (MIN_PAPER..=MAX_PAPER).contains(x) => Ok(*x),
        Some(Val::Number(x)) => Err(format!("`{name}` is {x} mm; a sheet's side is {MIN_PAPER} to {MAX_PAPER} mm")),
        _ => Err(format!("`{name}` isn't a length")),
    };
    Ok(P2(side(SHEET_WIDTH)?, side(SHEET_HEIGHT)?))
}

/// The parameters every title block reads without having them, as Revit's title block category's: each a sheet's or the
/// project's, worked out where the title block is drawn ([`values_on`]), with the key of the old title blocks' automatic
/// field it was ([`crate::titleblock::AUTO`]).
pub const BUILT_IN: &[(&str, &str)] = &[
    ("Sheet Number", "SHEET_NUMBER"),
    ("Sheet Name", "SHEET_NAME"),
    ("Scale", "SCALE"),
    ("Sheet Issue Date", "DATE"),
    ("Paper Size", "PAPER"),
    ("Sheet Index", "SHEET_INDEX"),
    ("Sheet Subset", "SHEET_SUBSET"),
    ("Sheet Subset ID", "SHEET_SUBSET_ID"),
    ("Month Number", "MONTH_NUMBER"),
    ("Long Date", "DATE_LONG"),
    ("Sheet Count", "SHEET_COUNT"),
    ("Current Revision", "REVISION"),
    ("Project Name", "PROJECT"),
    ("Project Number", "PROJECT_NUMBER"),
    ("Client Name", "CLIENT"),
    ("Project Address", "PROJECT_ADDRESS"),
    ("Project Status", "PROJECT_STATUS"),
    ("Project Issue Date", "ISSUE_DATE"),
    ("Author", "AUTHOR"),
    ("Organization Name", "ORGANIZATION"),
    ("Organization Description", "ORGANIZATION_DESCRIPTION"),
    ("Building Name", "BUILDING"),
];

/// The built-in parameter an old title block's automatic field `key` is ([`BUILT_IN`]).
pub fn built_in_of_key(key: &str) -> Option<&'static str> {
    BUILT_IN.iter().find(|(_, k)| k.eq_ignore_ascii_case(key)).map(|(n, _)| *n)
}

/// A fixed field or the live sheet count of a specific subset.
pub fn is_built_in(name: &str) -> bool {
    BUILT_IN.iter().any(|(n, _)| *n == name) || counted_subset(name).is_some()
}

/// The name a project's title block object made for it by OpenArchiStudio takes: Revit's default template's is alike.
pub const DEFAULT: &str = msg!("Default Title Block");

/// The type of title block object `f` whose paper is `paper`, mm, to a tenth of a millimetre: the first by name.
pub fn type_of_paper(f: &ObjectDefinition, paper: P2) -> Option<String> {
    f.types.keys().find(|t| f.paper(t).is_some_and(|p| (p.0 - paper.0).abs() < 0.1 && (p.1 - paper.1).abs() < 0.1)).cloned()
}

/// Title block object `f` given a type of paper `paper`, named `name` (another name where that is taken), as Revit's New
/// Size: its first type's values, its Sheet Width and Sheet Height `paper`'s. Its name.
pub fn add_paper_type(f: &mut ObjectDefinition, paper: P2, name: &str) -> String {
    let mut named = name.to_string();
    let mut n = 2;
    while f.types.contains_key(&named) {
        named = format!("{name} {n}");
        n += 1;
    }
    let mut values = f.types.values().next().cloned().unwrap_or_default();
    values.insert(SHEET_WIDTH.into(), json!(paper.0));
    values.insert(SHEET_HEIGHT.into(), json!(paper.1));
    f.types.insert(named.clone(), values);
    named
}

const COUNT_IN: &str = "Sheet Count in ";

/// Keep the folder identity in the label. Two sheets sharing a title block
/// can refer to the same subset even when they are filed in different ones.
pub fn subset_count_field(id: crate::ids::Guid) -> String {
    format!("{COUNT_IN}{id}")
}

pub fn counted_subset(name: &str) -> Option<crate::ids::Guid> {
    let id = crate::ids::Guid::parse(name.strip_prefix(COUNT_IN)?)?;
    (!id.is_nil()).then_some(id)
}
