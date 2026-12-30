//! The native editor reflows controls. Source coordinates are used only to
//! identify an unambiguous caption, a containing group and the reading order.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Rect {
    x: i32,
    y: i32,
    right: i32,
    bottom: i32,
}

impl Rect {
    pub(super) fn read(b: &Builder, raw: [&str; 4]) -> Option<Self> {
        let [Some(x), Some(y), Some(w), Some(h)] = raw.map(|s| {
            let v = number(&expr::expr(b, s).ok()?).ok()?;
            (v.abs() <= 65535.).then(|| v.round() as i32)
        }) else {
            return None;
        };
        (w > 0 && h > 0).then_some(Self { x, y, right: x + w, bottom: y + h })
    }

    fn contains(self, inner: Self) -> bool {
        self.x <= inner.x && self.y <= inner.y && self.right >= inner.right && self.bottom >= inner.bottom
    }

    fn labels(self, field: Self) -> bool {
        let overlap = self.bottom.min(field.bottom) - self.y.max(field.y);
        let beside = (0..=12).contains(&(field.x - self.right)) && overlap * 2 >= (self.bottom - self.y).min(field.bottom - field.y);
        let above = (-2..=4).contains(&(field.y - self.bottom)) && (field.x - self.x).abs() <= 1 && (field.right - self.right).abs() <= 1;
        beside || above
    }
}

struct Note {
    page: u32,
    guard: Option<String>,
    rect: Rect,
    group: bool,
    text: String,
    tooltip: Option<String>,
}

#[derive(Default)]
pub(super) struct Layout {
    pages: BTreeMap<u32, (usize, Page)>,
    pub(super) dialog: String,
    notes: Vec<Note>,
    lists: BTreeMap<(u32, u32), (Rect, Option<String>)>,
}

fn list_id(b: &Builder, raw: &str) -> Result<u32> {
    let n = number(&expr::expr(b, raw)?)?;
    if n.fract() != 0. || !(0. ..=65535.).contains(&n) {
        return Err("invalid control list".into());
    }
    Ok(n as u32)
}

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) list: u32,
    item: Option<u32>,
    child: bool,
}

impl Row {
    pub(super) fn read(b: &Builder, list: &str, item: &str, child: Option<&str>) -> Result<Self> {
        // A dynamic item ID must not invalidate the known rectangle of the
        // list and hence the ordering of unrelated fields on this page.
        let item = list_id(b, item).ok();
        let (item, child) = match child.map(|arg| list_id(b, arg)).transpose() {
            Ok(None | Some(0)) => (item, false),
            Ok(Some(1)) => (item, true),
            _ => (None, false),
        };
        Ok(Self { list: list_id(b, list)?, item, child })
    }
}

impl Layout {
    /// Keep the page tree from the first reading, but only the labels and
    /// lists drawn with that page selected. Others can depend on the selection.
    pub(super) fn other_pages(&mut self, current: u32) -> Vec<u32> {
        self.notes.retain(|n| n.page == current);
        self.lists.retain(|&(page, _), _| page == current);
        self.pages.keys().copied().filter(|&id| id != current).collect()
    }

    pub(super) fn visit(&mut self, page: &Page) -> Result<()> {
        let id = page.id.max(1);
        let order = self.pages.len();
        if let Some((_, old)) = self.pages.get_mut(&id) {
            if old.title.is_empty() {
                *old = page.clone();
            } else if !page.title.is_empty() && (page.title != old.title || page.parent != old.parent) {
                return Err("ambiguous page title".into());
            }
        } else {
            if order >= 1024 {
                return Err("input page limit".into());
            }
            self.pages.insert(id, (order, page.clone()));
        }
        Ok(())
    }

    pub(super) fn note(&mut self, b: &Builder, op: &str, raw: &str, page: u32, tooltip: Option<String>) -> Result<()> {
        if self.notes.len() + self.lists.len() >= 1024 {
            return Err("input layout limit".into());
        }
        let args = arguments_up_to(raw, 32)?;
        let text = |s: &str| {
            let value = string(&expr::rhs(b, s)?)?;
            let label = source::line(&value);
            if label.is_empty() || value.chars().any(char::is_control) {
                return Err("unresolved control caption".to_owned());
            }
            Ok(label)
        };
        if op == "ui_dialog" {
            if b.guard.is_some() {
                return Err("conditional dialog name".into());
            }
            self.dialog = text(args.first().ok_or("missing dialog name")?)?;
            return Ok(());
        }
        let [first, x, y, w, h, ..] = args[..] else { return Err("missing control bounds".into()) };
        let rect = Rect::read(b, [x, y, w, h]).ok_or("dynamic control bounds")?;
        if op == "ui_listfield" {
            if b.guard.is_some() {
                return Err("conditional control list".into());
            }
            self.lists.insert((page, list_id(b, first)?), (rect, tooltip));
        } else {
            self.notes.push(Note { page, guard: b.guard.clone(), rect, group: op == "ui_groupbox", text: text(first)?, tooltip });
        }
        Ok(())
    }

    pub(super) fn list(&self, page: u32, id: u32) -> Option<&(Rect, Option<String>)> {
        self.lists.get(&(page, id))
    }

    fn title(&self, page: &Page) -> Option<String> {
        let mut path = vec![page.title.as_str()];
        let mut parent = page.parent;
        let mut seen = BTreeSet::from([page.id]);
        while parent != 0 {
            if path.len() == 16 || !seen.insert(parent) {
                return None;
            }
            let Some((_, up)) = self.pages.get(&parent) else { break };
            if !up.title.is_empty() {
                path.push(&up.title);
            }
            parent = up.parent;
        }
        path.reverse();
        let title = path.join(" / ");
        (title.len() <= 1024).then_some(title)
    }

    /// The order on any page with an unresolved position stays the order of its
    /// declarations. Never pair a label with just one of several possible fields.
    pub(super) fn arrange(&self, fields: &mut [Field]) -> bool {
        let mut partial = false;
        let unsorted: BTreeSet<_> = fields.iter().filter(|f| f.rect.is_none()).map(|f| f.page.id).collect();
        let mut ids = BTreeSet::new();
        let mut unresolved = BTreeSet::new();
        for field in fields.iter() {
            if let Some(row) = field.row
                && row.item.is_none_or(|item| !ids.insert((field.page.id, row.list, item)))
            {
                unresolved.insert((field.page.id, row.list));
                partial = true;
            }
        }
        // A list can be declared out of order. Its ID, and not the
        // position of the command, determines the order within the box.
        fields.sort_by_key(|f| {
            let order = self.pages.get(&f.page.id).map(|p| p.0);
            let xy = f.rect.filter(|_| !unsorted.contains(&f.page.id)).map(|r| (r.y, r.x));
            let item = f.row.filter(|r| xy.is_some() && !unresolved.contains(&(f.page.id, r.list))).map(|r| (r.list, r.item));
            (order, xy, item)
        });
        let mut headers = BTreeMap::new();
        for i in 0..fields.len() {
            let id = fields[i].page.id;
            let Some((_, page)) = self.pages.get(&id) else { continue };
            fields[i].page.parent = page.parent;
            fields[i].page.title = if page.title.is_empty() {
                if self.pages.len() == 1 { self.dialog.clone() } else { String::new() }
            } else {
                self.title(page).unwrap_or_else(|| {
                    partial = true;
                    page.title.clone()
                })
            };
            let Some(rect) = fields[i].rect else { continue };
            if let Some(row) = fields[i].row {
                let key = (id, row.list);
                if !unsorted.contains(&id) && !unresolved.contains(&key) {
                    if !row.child {
                        headers.insert(key, i);
                    } else if let Some(&j) = headers.get(&key)
                        && (fields[j].guard.is_none() || fields[j].guard == fields[i].guard)
                        && !fields[j].caption.is_empty()
                    {
                        fields[i].group = fields[j].caption.clone();
                    } else {
                        partial = true;
                    }
                }
            }
            let mut group: Option<&Note> = None;
            let mut label: Option<&Note> = None;
            let mut ambiguous = false;
            for note in self.notes.iter().filter(|n| n.page == id && (n.guard.is_none() || n.guard == fields[i].guard)) {
                if note.group && note.rect.contains(rect) {
                    if let Some(previous) = group {
                        if previous.rect.contains(note.rect) && !note.rect.contains(previous.rect) {
                            group = Some(note);
                        } else if !note.rect.contains(previous.rect) || previous.rect.contains(note.rect) {
                            ambiguous = true;
                        }
                    } else {
                        group = Some(note);
                    }
                } else if !note.group && fields[i].row.is_none() && fields[i].caption.is_empty() && note.rect.labels(rect) {
                    if label.is_some() {
                        ambiguous = true;
                    }
                    label = Some(note);
                }
            }
            if ambiguous {
                partial = true;
                continue;
            }
            if let Some(note) = group {
                let title = &mut fields[i].group;
                if title.is_empty() {
                    title.clone_from(&note.text);
                } else if *title != note.text {
                    let nested = format!("{} / {}", note.text, title);
                    if nested.len() <= 1024 {
                        *title = nested;
                    } else {
                        partial = true;
                    }
                }
            }
            if let Some(note) = label
                && !unsorted.contains(&id)
            {
                let mut candidates = fields.iter().filter(|f| f.page.id == id && f.rect.is_some_and(|r| note.rect.labels(r)));
                if candidates.nth(1).is_none() {
                    fields[i].caption.clone_from(&note.text);
                    if fields[i].tooltip.is_none() {
                        fields[i].tooltip.clone_from(&note.tooltip);
                    }
                } else {
                    partial = true;
                }
            }
        }
        partial
    }
}
