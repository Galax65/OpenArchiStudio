//! Presentation of a library's view options. Keep parameter values, labels and
//! the kind of control. Pictures and resource references stay in the library.
use super::*;
use openarchistudio_oas::model_options::{Control, Field as OptionField};

/// None marks conflicting controls for a parameter. Combining unrelated
/// pages by spelling would turn their different options into one selector.
#[derive(Default)]
pub(super) struct Controls {
    fields: BTreeMap<String, Option<Widget>>,
    bytes: usize,
}

#[derive(PartialEq)]
struct Widget {
    control: Control,
    cells: Vec<(f64, String)>,
    label: String,
    tooltip: String,
}

fn label(b: &Builder, s: &str) -> String {
    string(s).ok().filter(|v| expr::settled(b, v)).map(|v| source::line(&v)).unwrap_or_default()
}

fn text(b: &Builder, raw: &str) -> String {
    expr::rhs(b, raw).ok().map_or_else(String::new, |s| label(b, &s))
}

impl Widget {
    fn read(b: &mut Builder, op: &str, args: &[&str], tip: Option<&str>) -> Option<Self> {
        let tooltip = tip.map_or_else(String::new, |s| text(b, s));
        let menu = |control, cells| Self { control, cells, label: String::new(), tooltip: tooltip.clone() };
        let toggle = |control, label| Self { control, cells: Vec::new(), label, tooltip: tooltip.clone() };
        match (op, args) {
            ("ui_pict_radiobutton{2}", [_, value, title, _, _, _, _, _]) => {
                let value = number(&expr::expr(b, value).ok()?).ok()?;
                let title = text(b, title);
                Some(Self {
                    control: Control::PictureRadio,
                    cells: vec![(value, if title.is_empty() { tooltip } else { title })],
                    label: String::new(),
                    tooltip: String::new(),
                })
            }
            ("ui_pict_pushcheckbutton{2}", [_, title, _, _, _, _, _, _]) => Some(toggle(Control::PictureToggle, text(b, title))),
            ("ui_infield{3}" | "ui_infield{4}", [_, _, _, _, _, method, ..]) => {
                let control = match number(&expr::expr(b, method).ok()?).ok()? {
                    2. | 3. | 9. => Control::PictureMenu,
                    4. => Control::PictureRadio,
                    8. => Control::TextMenu,
                    7. => Control::CheckBox,
                    6. => Control::PictureToggle,
                    _ => return None,
                };
                let cells = Self::items(b, args.get(13..)?)?;
                if matches!(control, Control::CheckBox | Control::PictureToggle) {
                    let [(x, a), (y, c)] = cells.as_slice() else { return None };
                    if !matches!((*x, *y), (0., 1.) | (1., 0.)) {
                        return None;
                    }
                    return Some(toggle(control, if a == c { a.clone() } else { String::new() }));
                }
                Some(menu(control, cells))
            }
            _ => None,
        }
    }

    /// The matrix dimensions describe a graphic resource. The actual choices
    /// are triples, with a value in the last slot. The three arrays, if used,
    /// have equal dimensions and can include inactive entries.
    fn items(b: &mut Builder, args: &[&str]) -> Option<Vec<(f64, String)>> {
        let (triples, rest) = args.as_chunks::<3>();
        if triples.is_empty() || !rest.is_empty() {
            return None;
        }
        let mut cells = Vec::new();
        for [index, title, value] in triples {
            match (
                cells::spread_with_size(b, index).ok()?,
                cells::spread_with_size(b, title).ok()?,
                cells::spread_with_size(b, value).ok()?,
            ) {
                (None, None, None) => {
                    if cells.len() >= 256 {
                        return None;
                    }
                    cells.push((number(&expr::expr(b, value).ok()?).ok()?, text(b, title)));
                }
                (Some(i), Some(t), Some(v)) if i.size == t.size && i.size == v.size && cells.len() + v.values.len() <= 256 => {
                    for (value, title) in v.values.iter().zip(&t.values) {
                        cells.push((number(value).ok()?, label(b, title)));
                    }
                }
                _ => return None,
            }
        }
        Some(cells)
    }

    fn merge(&mut self, mut other: Self) -> Option<()> {
        if *self == other {
            return Some(());
        }
        if self.control == Control::PictureRadio && other.control == self.control && other.cells.len() == 1 && self.cells.len() < 256 {
            self.cells.append(&mut other.cells);
            return Some(());
        }
        None
    }

    /// Match in script units, before conversion to the native values. Never
    /// invent options from the panel, drop a legal choice, or use an ordinal
    /// as a saved value. Duplicate active rows are ambiguous.
    fn apply(&self, field: &mut OptionField, list: Option<&lists::List>) {
        if field.rows != 0 {
            return;
        }
        if matches!(self.control, Control::PictureToggle | Control::CheckBox) {
            if field.kind != "yesno" {
                return;
            }
            if !self.label.is_empty() {
                field.label.clone_from(&self.label);
            }
        } else {
            let Some(list) = list else { return };
            if field.choices.is_empty() || list.items.len() != field.choices.len() {
                return;
            }
            let mut used = vec![false; list.items.len()];
            let mut ordered = Vec::with_capacity(used.len());
            for (value, title) in &self.cells {
                let Some(i) = list.items.iter().position(|(v, _)| v == value) else { continue };
                if used[i] {
                    return;
                }
                used[i] = true;
                let mut choice = field.choices[i].clone();
                if !title.is_empty() {
                    choice.label.clone_from(title);
                }
                ordered.push(choice);
            }
            if ordered.len() != field.choices.len() {
                return;
            }
            field.choices = ordered;
        }
        field.tooltip.clone_from(&self.tooltip);
        field.control = Some(self.control);
    }
}

impl Controls {
    pub(super) fn note(&mut self, b: &mut Builder, op: &str, raw: &str) {
        if !matches!(op, "ui_infield{3}" | "ui_infield{4}" | "ui_pict_radiobutton{2}" | "ui_pict_pushcheckbutton{2}") {
            return;
        }
        let (raw, tip) = flow::tooltip(raw);
        let Ok(args) = arguments_up_to(raw, 1024) else { return };
        let Some(first) = args.first() else { return };
        let Ok(key) = name(b, first, op == "ui_infield{3}") else { return };
        b.steps += args.len();
        if self.fields.len() >= 1024 || self.bytes >= 1 << 20 || b.step().is_err() {
            self.fields.remove(&key);
            return;
        }
        let widget = Widget::read(b, op, &args, tip);
        if let Some(w) = &widget {
            self.bytes += w.label.len() + w.tooltip.len() + w.cells.iter().map(|(_, text)| text.len() + 64).sum::<usize>();
        }
        match self.fields.entry(key) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(widget);
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                let current = slot.get_mut();
                if widget.and_then(|w| current.as_mut()?.merge(w)).is_none() {
                    *current = None;
                }
            }
        }
    }

    pub(super) fn apply(&self, field: &mut OptionField, key: &str, list: Option<&lists::List>) {
        if let Some(Some(widget)) = self.fields.get(key) {
            widget.apply(field, list);
        }
    }
}
