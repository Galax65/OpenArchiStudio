//! Conditions on ordinary parameter fields. Gather them during the same bounded parameter
//! script pass as VALUES, then attach them once geometry and its input budget are known.
use super::*;
mod controls;
mod panels;
use panels::{Layout, Rect, Row};

/// GDL's hierarchical page tree writes the selected page number here.
pub(in crate::convert) const CURRENT_PAGE: &str = "gs_ui_current_page";

struct Rule {
    names: BTreeSet<String>,
    except: bool,
    hide: bool,
    unlock: bool,
    guard: Option<String>,
}

#[derive(Clone, Default)]
struct Page {
    id: u32,
    parent: u32,
    title: String,
}

struct Field {
    name: String,
    page: Page,
    direct: bool,
    guard: Option<String>,
    rect: Option<Rect>,
    row: Option<Row>,
    tooltip: Option<String>,
    caption: String,
    group: String,
}

/// One selected cell of a text popup. Its value, not its position in
/// the image table, identifies the item in the parameter script's list.
struct Selection {
    name: String,
    page: u32,
    value: i32,
    title: String,
}

impl Selection {
    fn read(b: &Builder, name: &str, page: u32, args: &[&str]) -> Option<Self> {
        let value = b.vars.get(name)?.parse::<i32>().ok()?;
        let cells = args.get(13..)?;
        if !(6..=96).contains(&cells.len()) || !cells.len().is_multiple_of(3) {
            return None;
        }
        let mut matched = cells
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|cell| expr::expr(b, cell[2]).and_then(|v| number(&v)).is_ok_and(|v| v == f64::from(value)));
        let cell = matched.next()?;
        if matched.next().is_some() {
            return None;
        }
        let title = expr::rhs(b, cell[1])
            .and_then(|text| string(&text))
            .ok()
            .filter(|text| expr::settled(b, text) && !text.chars().any(char::is_control))
            .map(|text| source::line(&text))
            .unwrap_or_default();
        Some(Self { name: name.into(), page, value, title })
    }

    // A held model option can also have a popup. Do not visit its other
    // states. Outside the dialog only declarations of this field are safe.
    fn exclude_used(choices: &mut Vec<Self>, scripts: &source::Scripts) {
        for (role, script) in &scripts.by_role {
            if choices.is_empty() || !matches!(role.as_str(), "1DSC" | "2DSC" | "3DSC" | "VLSC") {
                continue;
            }
            let script = script.to_ascii_lowercase();
            choices.retain(|choice| {
                let key = choice.name.as_str();
                !script.contains(key)
                    || script.split(['\r', '\n']).all(|line| {
                        if line.trim_start().starts_with('!') || !line.contains(key) || !words(line).any(|word| word == key) {
                            return true;
                        }
                        let mut tokens = words(line);
                        role == "VLSC"
                            && matches!(tokens.next(), Some("values" | "lock" | "unlock" | "hideparameter"))
                            && tokens.next() == Some(key)
                            && !tokens.any(|word| word == key)
                    })
            });
        }
    }
}

#[derive(Default)]
pub(in crate::convert) struct Access {
    rules: Vec<Rule>,
    fields: Vec<Field>,
    selections: Vec<Selection>,
    controls: Option<controls::Controls>,
    page: Page,
    layout: Layout,
    unknown_page: bool,
    current: Option<u32>,
    requested: Option<u32>,
    names: usize,
    pub(super) delegated: bool,
    replaced: Option<BTreeSet<String>>,
    direct: Option<BTreeSet<String>>,
    pub(super) partial: bool,
}

fn ambiguous_captions(fields: &[Field]) -> BTreeSet<(u32, &String, &String)> {
    let mut captions = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for field in fields {
        if field.caption.is_empty() {
            continue;
        }
        let key = (field.page.id, &field.group, &field.caption);
        if captions.insert(key, &field.name).is_some_and(|name| name != &field.name) {
            ambiguous.insert(key);
        }
    }
    ambiguous
}

fn name(b: &Builder, raw: &str, variable: bool) -> Result<String> {
    let own = if variable && expr::quoted(raw).is_none() { expr::key(b, raw)? } else { string(&expr::rhs(b, raw)?)? };
    if own.is_empty() || own.len() > 96 || !own.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return Err("unsupported input name".into());
    }
    Ok(own.to_lowercase())
}

/// A state-dependent or computed text must not be stored as a permanent label.
fn caption(raw: &str) -> Option<String> {
    let (text, rest) = expr::quoted(raw)?;
    (rest.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

/// A checkbox has two cells. The first forms associate them by order,
/// the later forms by value. Only a single, common caption fits a native row.
fn checkbox(op: &str, args: &[&str]) -> Option<String> {
    let cells = args.get(13..)?;
    let (a, b) = match (op, cells) {
        ("ui_infield" | "ui_infield{2}", [_, a, _, b]) => (a, b),
        ("ui_infield{3}" | "ui_infield{4}", [_, a, x, _, b, y]) if matches!((*x, *y), ("0", "1") | ("1", "0")) => (a, b),
        _ => return None,
    };
    let label = caption(a)?;
    (label == caption(b)?).then_some(label)
}

fn page(b: &Builder, raw: &str) -> Result<Page> {
    let args = arguments(raw)?;
    let id = |s: &str, allow_root: bool| {
        let n = number(&expr::expr(b, s)?)?;
        // GDL UI_PAGE uses -1 only in the parent slot to denote a top-level page.
        if allow_root && n == -1. {
            return Ok(0);
        }
        if !(0. ..=65535.).contains(&n) || n.fract() != 0. || !allow_root && n == 0. {
            return Err("invalid page number".to_owned());
        }
        Ok(n as u32)
    };
    match args[..] {
        [one] => Ok(Page { id: id(one, false)?, ..Default::default() }),
        [one, parent, title, ..] => {
            let title = string(&expr::rhs(b, title)?)?;
            if title.chars().any(char::is_control) {
                return Err("unresolved page name".into());
            }
            Ok(Page { id: id(one, false)?, parent: id(parent, true)?, title: source::line(&title) })
        }
        _ => Err("unsupported page".into()),
    }
}

impl Context<'_> {
    pub(super) fn read_dialog(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        vars: &Variables,
        delegated: bool,
        lists: &BTreeMap<String, lists::List>,
    ) {
        b.vars.clone_from(vars);
        self.dialog = true;
        self.access.get_or_insert_default().delegated = delegated;
        let complete = self.read_pages(b, entry, scripts, vars);
        let access = self.access.get_or_insert_default();
        access.partial |= access.layout.arrange(&mut access.fields);
        if complete && !delegated && access.controls.is_none() && !access.selections.is_empty() {
            self.read_selections(b, entry, scripts, vars, lists);
        }
    }

    fn read_pages(&mut self, b: &mut Builder, entry: &Entry, scripts: &source::Scripts, vars: &Variables) -> bool {
        let origin = self.origins[0].clone();
        let complete = self.run(b, entry, scripts, "UISC", origin.clone()).is_ok();
        let access = self.access.get_or_insert_default();
        if !complete {
            access.incomplete_dialog();
            return false;
        }
        // A UI_PAGE can declare a tab whose fields only exist while it is
        // selected. Discover the tree once, then read each other tab with
        // its own master, macro arguments and guards. Never treat a local
        // variable or a macro's private default as a caller's page switch.
        let Some(current) = access.current else { return false };
        if vars.get(CURRENT_PAGE).and_then(|v| v.parse().ok()) != Some(current) {
            access.partial = true;
            return false;
        }
        access.fields.retain(|f| f.page.id == current);
        access.selections.retain(|s| s.page == current);
        for id in access.layout.other_pages(current) {
            // All pages share the original operation, source and field
            // limits. Charge copying the input table on every additional pass.
            b.steps += vars.len();
            let access = self.access.get_or_insert_default();
            if b.step().is_err() {
                access.partial = true;
                break;
            }
            access.requested = Some(id);
            access.current = None;
            access.page = Page::default();
            access.unknown_page = false;
            access.replaced = None;
            let start = access.fields.len();
            let first = access.selections.len();
            b.vars.clone_from(vars);
            b.vars.insert(CURRENT_PAGE.into(), id.to_string());
            let complete = self.run(b, entry, scripts, "UISC", origin.clone()).is_ok();
            let access = self.access.get_or_insert_default();
            if !complete || access.current != Some(id) {
                access.fields.truncate(start);
                access.selections.truncate(first);
                access.controls = None;
                access.partial = true;
            }
        }
        true
    }

    fn read_selections(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        vars: &Variables,
        lists: &BTreeMap<String, lists::List>,
    ) {
        let mut normal = self.access.take().unwrap_or_default();
        let mut choices = std::mem::take(&mut normal.selections);
        let mut remaining = 16;
        choices.retain(|selected| {
            let key = &selected.name;
            let Some(list) = lists.get(key) else { return false };
            key.is_ascii()
                && list.range.is_none()
                && (2..=remaining).contains(&list.items.len())
                && list.items.iter().any(|&(v, _)| v == f64::from(selected.value))
                && list.items.iter().all(|&(v, _)| v == f64::from(v as i32))
                && vars.get(key).and_then(|v| v.parse().ok()) == Some(selected.value)
                && scripts.fields.get(key).is_some_and(|&(kind, _)| kind == "integer")
                && normal.condition(b, key, false).is_ok_and(|v| v == "0")
                && normal.fields.iter().filter(|f| f.name == *key).count() == 1
        });
        Selection::exclude_used(&mut choices, scripts);
        for (_, script) in self.loaded.macros.borrow().values() {
            if choices.is_empty() {
                break;
            }
            Selection::exclude_used(&mut choices, script);
        }
        let previous = std::mem::take(&mut b.vars);
        let mut count = normal.fields.len() + normal.rules.len();
        for selected in choices {
            let key = &selected.name;
            let Some(list) = lists.get(key) else { continue };
            if list.items.len() > remaining {
                normal.partial = true;
                continue;
            }
            // Re-evaluate the original part, never the macro in isolation.
            // A fresh layout prevents captions at the same coordinates on
            // different selections from labelling one another's fields.
            remaining -= list.items.len();
            let id = selected.page;
            let mut variants = Vec::new();
            for &(value, ref label) in &list.items {
                if value == f64::from(selected.value) {
                    let title = if selected.title.is_empty() { label } else { &selected.title };
                    // The current selection's fields are already in normal.
                    variants.push((title.clone(), Vec::new()));
                    continue;
                }
                b.steps += vars.len();
                if b.step().is_err() {
                    break;
                }
                self.access = Some(Access { requested: Some(id), ..Access::default() });
                b.vars.clone_from(vars);
                b.vars.insert(CURRENT_PAGE.into(), id.to_string());
                b.vars.insert(key.clone(), value.to_string());
                let complete = self.run(b, entry, scripts, "UISC", self.origins[0].clone()).is_ok();
                let mut other = self.access.take().unwrap_or_default();
                count += other.fields.len();
                if !complete || count >= 1024 || other.current != Some(id) {
                    break;
                }
                let Some(choice) = other.selections.iter().find(|s| s.name == *key && s.page == id && f64::from(s.value) == value) else {
                    break;
                };
                normal.partial |= other.partial;
                normal.partial |= other.layout.arrange(&mut other.fields);
                let title = if choice.title.is_empty() { label } else { &choice.title };
                variants.push((title.clone(), other.fields));
            }
            let mut titles = BTreeSet::new();
            if variants.len() != list.items.len() || variants.iter().any(|(title, _)| title.is_empty() || !titles.insert(title)) {
                normal.partial = true;
                continue;
            }
            normal.group_selection(id, variants, &b.shared);
        }
        b.vars = previous;
        self.access = Some(normal);
    }
}

impl Access {
    /// Only direct fields unique to a single selection belong in its group.
    /// Retain the guards of shared profile controls until apply() resolves
    /// local names and compares their actual visibility expressions.
    fn group_selection(&mut self, id: u32, mut variants: Vec<(String, Vec<Field>)>, shared: &Shared) {
        let mut counts = BTreeMap::<String, usize>::new();
        let mut guarded = BTreeSet::new();
        for field in self.fields.iter().filter(|f| f.page.id == id).chain(variants.iter().flat_map(|(_, fields)| fields)) {
            *counts.entry(field.name.clone()).or_default() += 1;
            if field.direct && field.guard.as_deref().is_some_and(|g| super::cases::mentions_profile(shared, g)) {
                guarded.insert(field.name.clone());
            }
        }
        let unique = |f: &Field| f.direct && f.page.id == id && counts.get(&f.name) == Some(&1);
        let start = self
            .fields
            .iter()
            .position(unique)
            .or_else(|| self.fields.iter().rposition(|f| f.page.id == id).map(|i| i + 1))
            .unwrap_or(self.fields.len());
        let mut repeated = Vec::new();
        for (title, fields) in &mut variants {
            if fields.is_empty() {
                fields.extend(self.fields.extract_if(.., |f| unique(f)));
            } else {
                repeated.extend(fields.extract_if(.., |f| f.direct && f.page.id == id && !unique(f) && guarded.contains(&f.name)));
                fields.retain(unique);
            }
            for field in fields {
                field.group = if field.group.is_empty() { title.clone() } else { source::line(&format!("{title} / {}", field.group)) };
            }
        }
        self.fields.splice(start..start, variants.into_iter().flat_map(|(_, fields)| fields).chain(repeated));
    }

    /// Only one direct call with PARAMETERS ALL has a known correspondence
    /// to this object's inputs. Helper macros with no panel do not own it.
    pub(super) fn forwarded(&mut self, replaced: Option<BTreeSet<String>>) -> Result<()> {
        if self.replaced.is_some() || replaced.is_none() {
            return Err("ambiguous delegated panel".into());
        }
        self.replaced = replaced;
        Ok(())
    }

    /// Only the direct inputs forwarded by one unconditional PARAMETERS ALL
    /// may inherit the macro's ranges or access rules, including LOCK ALL.
    pub(super) fn forwarded_rules(&mut self, names: &[String], params: &Variables, replaced: Option<BTreeSet<String>>) {
        let Some(replaced) = replaced.filter(|_| self.direct.is_none()) else {
            self.partial = true;
            return;
        };
        let bound = |key: &&String| {
            if replaced.contains(*key) || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                return false;
            }
            let input = match key.as_str() {
                "a" => "Width".to_owned(),
                "b" => "Height".to_owned(),
                _ => format!("Input_{key}"),
            };
            params.get(*key).is_some_and(|v| v == &input || v == &format!("({input} / 1000)"))
        };
        self.direct = Some(names.iter().filter(bound).cloned().collect());
    }

    pub(super) fn verified_rules(&mut self) -> &BTreeSet<String> {
        self.delegated = false;
        let direct = self.direct.get_or_insert_default();
        if self.partial {
            direct.clear();
        }
        direct
    }

    pub(super) fn incomplete_dialog(&mut self) {
        self.controls = None;
        self.partial = true;
        if self.delegated {
            self.fields.clear();
        }
    }

    pub(super) fn start_library(&mut self) {
        self.controls = Some(controls::Controls::default());
    }

    pub(super) fn note_control(&mut self, b: &mut Builder, op: &str, raw: &str) {
        if let Some(controls) = &mut self.controls
            && !self.unknown_page
            && b.guard.is_none()
            && self.requested.is_none_or(|id| self.page.id.max(1) == id)
        {
            controls.note(b, op, raw);
        }
    }

    pub(super) fn read(&mut self, b: &mut Builder, op: &str, raw: &str) -> Result<()> {
        if let Some(id) = self.requested
            && !matches!(op, "ui_page" | "ui_current_page")
            && (self.unknown_page || self.page.id.max(1) != id)
        {
            return Ok(());
        }
        if self.rules.len() + self.fields.len() >= 1024 {
            return Err("input rule limit".into());
        }
        let (raw, tip) = if op.starts_with("ui_infield") || op.starts_with("ui_listitem") || matches!(op, "ui_listfield" | "ui_outfield") {
            flow::tooltip(raw)
        } else {
            (raw, None)
        };
        // An unresolved override is different from an absent tooltip.
        // Never replace an expression with the list's default or the label.
        let mut tooltip = tip.map(|text| {
            caption(text).unwrap_or_else(|| {
                self.partial = true;
                String::new()
            })
        });
        match op {
            "lock" | "unlock" | "hideparameter" => {
                let raw = raw.trim_start();
                let except = raw.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("all"))
                    && !raw[3..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
                let rest = if except { raw[3..].trim_start().trim_start_matches(',').trim_start() } else { raw };
                let names = if except && rest.is_empty() {
                    BTreeSet::new()
                } else {
                    let args = arguments_up_to(rest, 1024)?;
                    self.names += args.len();
                    if self.names > 4096 {
                        return Err("input rule name limit".into());
                    }
                    b.steps += args.len();
                    args.into_iter().map(|arg| name(b, arg, false)).collect::<Result<_>>()?
                };
                self.rules.push(Rule { names, except, hide: op == "hideparameter", unlock: op == "unlock", guard: b.guard.clone() });
            }
            "ui_current_page" => {
                if b.guard.is_some() {
                    return Err("conditional page selection".into());
                }
                if raw.trim().eq_ignore_ascii_case(CURRENT_PAGE) {
                    self.current = Some(b.vars.get(CURRENT_PAGE).and_then(|v| v.parse().ok()).ok_or("unresolved page selection")?);
                } else {
                    // A fixed initial page doesn't make an arbitrary scalar a navigation parameter.
                    page(b, raw)?;
                }
            }
            "ui_page" => {
                self.page = Page::default();
                self.unknown_page = true;
                if b.guard.is_some() {
                    return Err("conditional page".into());
                }
                self.page = page(b, raw)?;
                self.layout.visit(&self.page)?;
                self.unknown_page = false;
            }
            "ui_dialog" | "ui_outfield" | "ui_groupbox" | "ui_listfield" => {
                if !self.unknown_page {
                    self.layout.note(b, op, raw, self.page.id.max(1), tooltip)?;
                }
            }
            "ui_infield" | "ui_infield{2}" | "ui_infield{3}" | "ui_infield{4}" | "ui_listitem" | "ui_listitem{2}" => {
                let args = arguments_up_to(raw, 1024)?;
                let mut page = self.page.clone();
                page.id = page.id.max(1);
                let mut row = None;
                let mut label = String::new();
                let (field, rect) = match args[..] {
                    [item, list, field, ..] if op.starts_with("ui_listitem") => {
                        self.partial |= args.len() > 6;
                        if let Some(raw) = args.get(5) {
                            if let Some(text) = caption(raw) {
                                label = text;
                            } else {
                                self.partial = true;
                            }
                        }
                        row = Row::read(b, list, item, args.get(3).copied()).ok();
                        self.partial |= row.is_none();
                        let list = row.and_then(|r| self.layout.list(page.id, r.list));
                        if tooltip.is_none() {
                            tooltip = list.and_then(|(_, tip)| tip.clone());
                        }
                        (field, list.map(|(rect, _)| *rect))
                    }
                    [field, x, y, w, h, ..] if op.starts_with("ui_infield") => {
                        if args.get(5) == Some(&"7") {
                            if let Some(text) = checkbox(op, &args) {
                                label = text;
                            } else {
                                self.partial = true;
                            }
                        }
                        (field, Rect::read(b, [x, y, w, h]))
                    }
                    _ => return Err("invalid input control".into()),
                };
                let name = if op.starts_with("ui_listitem")
                    && expr::quoted(field).is_some_and(|(text, rest)| text.is_empty() && rest.trim().is_empty())
                {
                    String::new()
                } else {
                    name(b, field, matches!(op, "ui_infield{2}" | "ui_infield{3}" | "ui_listitem{2}"))?
                };
                if name == CURRENT_PAGE {
                    return Ok(());
                }
                if self.delegated && !name.is_empty() {
                    // A shared spelling alone does not bind a macro's local,
                    // its own default or a reassigned field to the caller.
                    let input = format!("Input_{name}");
                    let literal = expr::quoted(field).is_some_and(|(key, rest)| rest.trim().is_empty() && key.eq_ignore_ascii_case(&name));
                    if !(literal || field.trim().eq_ignore_ascii_case(&name))
                        || self.unknown_page
                        || self.replaced.as_ref().is_none_or(|keys| keys.contains(&name))
                        || !b.vars.get(&name).is_some_and(|v| v == &input || v == &format!("({input} / 1000)"))
                    {
                        return Err("unbound delegated field".into());
                    }
                }
                if self.unknown_page {
                    page = Page::default();
                } else {
                    self.layout.visit(&page)?;
                }
                let quoted = caption(field).is_some_and(|s| s.eq_ignore_ascii_case(&name));
                let literal = !self.unknown_page && b.guard.is_none() && quoted;
                if literal
                    && self.controls.is_none()
                    && op == "ui_infield{3}"
                    && args.get(5) == Some(&"8")
                    && let Some(selection) = Selection::read(b, &name, page.id, &args)
                {
                    self.selections.push(selection);
                }
                let control = format!("Input_{name}");
                let selector = b.shared.limits.as_ref().is_some_and(|s| s.profile && s.choices.contains_key(&control));
                // UI_INFIELD{4} accepts the parameter name as a string
                // expression. Keep its page and guard only when the resolved
                // name still binds the caller's own selector.
                let plain = op == "ui_infield" && args.len() == 5;
                let profile_guard = || b.guard.as_deref().is_some_and(|g| super::cases::mentions_profile(&b.shared, g));
                let direct = !self.unknown_page
                    && (plain && quoted && (b.guard.is_none() || profile_guard())
                        || selector
                            && (op == "ui_infield{4}" || op == "ui_infield{3}" && (quoted || field.trim().eq_ignore_ascii_case(&name)))
                            && b.vars.get(&name) == Some(&control));
                self.partial |= rect.is_none();
                self.fields.push(Field {
                    name,
                    page,
                    direct,
                    guard: b.guard.clone(),
                    rect,
                    row,
                    tooltip,
                    caption: label,
                    group: String::new(),
                });
            }
            _ if op.starts_with("ui_") => self.partial = true,
            _ => {}
        }
        Ok(())
    }

    pub(in crate::convert) fn concealed(&self, b: &Builder, key: &str) -> bool {
        !self.partial && self.condition(b, key, true).is_ok_and(|test| test == "1") && !self.fields.iter().any(|f| f.name == key)
    }

    pub(in crate::convert) fn unrestricted(&self, b: &Builder, key: &str) -> bool {
        !self.partial && [false, true].into_iter().all(|hide| self.condition(b, key, hide).is_ok_and(|test| test == "0"))
    }

    /// Resolve labels with this combination's settled library values.
    /// A repeated control may have different captions on different pages.
    /// Keep a parameter title when no unique caption can be proved.
    pub(in crate::convert) fn panel(
        &self,
        b: &Builder,
        library: &mut openarchistudio_oas::model_options::Library,
        source: &source::Scripts,
        lists: &BTreeMap<String, lists::List>,
    ) {
        library.title.clone_from(&self.layout.dialog);
        let ambiguous = ambiguous_captions(&self.fields);
        let mut controls = BTreeMap::new();
        for c in self.fields.iter().filter(|c| !c.name.is_empty() && c.guard.is_none()) {
            let caption = if c.direct && ambiguous.contains(&(c.page.id, &c.group, &c.caption)) { "" } else { c.caption.as_str() };
            let group = if c.group.is_empty() && c.page.title != library.title { c.page.title.as_str() } else { c.group.as_str() };
            let info = (caption, group);
            let current = controls.entry(c.name.as_str()).or_insert(Some(info));
            if *current != Some(info) {
                *current = None
            }
        }
        for f in &mut library.fields {
            let key = f.name.to_lowercase();
            if !source.names.contains(&key) || source.fields.get(&key).is_some_and(|&(kind, _)| kind != f.kind) {
                continue;
            }
            if let Some(title) = source.titles.get(&key) {
                f.label.clone_from(&title.text);
                f.group.clone_from(&title.heading);
                f.hidden |= title.hidden;
            }
            if let Some(Some((caption, group))) = controls.get(key.as_str()) {
                if !caption.is_empty() {
                    f.label = source::line(caption);
                }
                if !group.is_empty() {
                    f.group = source::line(group);
                }
            }
            if let Some(controls) = &self.controls {
                controls.apply(f, &key, lists.get(&key));
            }
            f.hidden |= self.condition(b, &key, true).is_ok_and(|s| s == "1");
            f.locked |= !self.condition(b, &key, false).is_ok_and(|s| s == "0");
        }
    }

    pub(super) fn condition(&self, b: &Builder, key: &str, hide: bool) -> Result<String> {
        let mut state = "0".to_owned();
        if self.direct.as_ref().is_some_and(|names| !names.contains(key)) {
            return Ok(state);
        }
        for rule in self.rules.iter().filter(|r| r.hide == hide && r.names.contains(key) != r.except) {
            state = match (rule.unlock, &rule.guard, state.as_str()) {
                (true, None, _) | (true, _, "0") => "0".into(),
                (false, None, _) | (false, _, "1") => "1".into(),
                (true, Some(test), "1") => flow::negated(test),
                (true, Some(test), _) => b.shared.keep(format!("and({state},not({test}))"))?,
                (false, Some(test), "0") => test.clone(),
                (false, Some(test), _) if *test == state => state,
                (false, Some(test), _) => b.shared.keep(format!("or({state},{test})"))?,
            };
        }
        Ok(state)
    }

    /// The controls may use inputs that the geometry alone did not read. Add those after
    /// the geometry, never displacing one of its inputs. Keep the two kinds of usage separate.
    pub(in crate::convert) fn apply(
        mut self,
        b: &Builder,
        def: &mut Value,
        sizes: [(&str, &str); 3],
        issues: &mut Vec<String>,
    ) -> Vec<String> {
        if self.rules.is_empty() && self.fields.is_empty() && !self.partial {
            return Vec::new();
        }
        let Some(params) = def.get_mut("parameters").and_then(Value::as_array_mut) else { return Vec::new() };
        // Empty names are list headings and separators, never missing inputs.
        self.fields.retain(|f| !f.name.is_empty());
        // A drawing of the controls can distinguish two fields with the same
        // text by their positions or icons. The editor reflows them into one
        // column. Leave ambiguous captions to the parameter's own title.
        let ambiguous = ambiguous_captions(&self.fields);
        let mut fields = Inputs {
            // The wall thickness already became a local when the opening was hosted.
            available: b.data["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["name"] != super::super::host::WALL)
                .filter_map(|p| Some((p["name"].as_str()?, p)))
                .collect(),
            present: params.iter().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect(),
            added: Vec::new(),
        };
        let mut index = 0;
        while index < params.len() && index < MAX_INPUTS {
            let i = index;
            index += 1;
            let Some(label) = params[i]["name"].as_str() else { continue };
            let Some(key) = sizes
                .iter()
                .find(|(_, own)| *own == label)
                .map(|(raw, _)| raw.to_lowercase())
                .or_else(|| label.strip_prefix("Input_").map(str::to_owned))
            else {
                continue;
            };
            if !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || !params[i]["formula"].is_null() {
                continue;
            }
            // Only direct, nominal dimensions belong to the standard size
            // controls. An opening's ObjectZ and its internal sizes do not.
            let mut standard =
                matches!(label, "Width" | "Height" | "Depth") && params[i]["kind"] == "length" && params[i]["reporting"] != true;
            let mut about = json!({"id":key});
            for (hide, property) in [(false, "locked"), (true, "hidden")] {
                let condition = self.condition(b, &key, hide).and_then(|expr| fields.bind(b, &expr, params, true));
                match condition {
                    Ok(test) if test != "0" => about[property] = json!(test),
                    Ok(_) => {}
                    Err(_) => {
                        self.partial = true;
                        standard = false;
                    }
                }
            }
            let mut controls = Vec::new();
            for (order, field) in self.fields.iter().enumerate().filter(|(_, f)| f.name == key) {
                standard = false;
                let page = &field.page;
                let mut control = json!({"page":page.id,"parent":page.parent,"title":page.title});
                if !field.caption.is_empty() && (!field.direct || !ambiguous.contains(&(page.id, &field.group, &field.caption))) {
                    control["caption"] = json!(field.caption);
                }
                if let Some(tip) = field.tooltip.as_ref().filter(|tip| !tip.is_empty()) {
                    control["tooltip"] = json!(tip);
                }
                if !field.group.is_empty() {
                    control["group"] = json!(field.group);
                }
                if let Some(test) = &field.guard {
                    let Ok(test) = fields.bind(b, test, params, !self.delegated) else {
                        self.partial = true;
                        continue;
                    };
                    control["show"] = json!(test);
                }
                if !controls.iter().any(|old: &Value| {
                    ["page", "parent", "title", "caption", "group", "tooltip", "show"].iter().all(|&key| old[key] == control[key])
                }) {
                    if controls.len() >= 32 {
                        self.partial = true;
                        break;
                    }
                    control["order"] = json!(order);
                    controls.push(control);
                }
            }
            // HIDEPARAMETER removes the ordinary row. A standard size can
            // still be edited outside the list (page zero), subject to LOCK.
            // Keep conditional hiding and authored fields in charge of their
            // own visibility, even when a field's guard could not be bound.
            if standard && about["hidden"] == "1" {
                controls.push(json!({"page":0}));
            }
            if !controls.is_empty() {
                about["controls"] = json!(controls);
            }
            if about.as_object().is_some_and(|map| map.len() > 1) {
                params[i]["input"] = about;
            }
        }
        let omitted = self
            .fields
            .iter()
            .filter(|f| {
                let size = sizes.iter().find(|(raw, _)| raw.eq_ignore_ascii_case(&f.name));
                let input = size.map_or_else(|| format!("Input_{}", f.name), |(_, name)| (*name).to_owned());
                !fields.present.contains(&input)
            })
            .count();
        if omitted != 0 {
            issues.push(format!("{omitted} controls refer to inputs outside the editable parameter set."));
        }
        if self.partial {
            issues.push("some input rules or custom controls could not be transferred".into());
        }
        fields.added
    }
}

struct Inputs<'a> {
    available: BTreeMap<&'a str, &'a Value>,
    present: BTreeSet<String>,
    added: Vec<String>,
}

impl Inputs<'_> {
    fn bind(&mut self, b: &Builder, formula: &str, params: &mut Vec<Value>, add: bool) -> Result<String> {
        if matches!(formula, "0" | "1") {
            return Ok(formula.to_owned());
        }
        // The metadata pass has its own local numbering. A Value_1 from that pass
        // must never bind to a Value_1 already emitted by the drawing.
        let mut expanded = String::new();
        expand(&b.shared.list.borrow(), formula, usize::MAX, 0, &mut expanded)?;
        let mut depth = 0_usize;
        for c in expanded.chars() {
            if c == '(' {
                depth += 1;
                if depth > 32 {
                    return Err("input condition nesting limit".into());
                }
            } else if c == ')' {
                depth = depth.saturating_sub(1);
            }
        }
        let missing: BTreeSet<_> = words(&expanded)
            .filter(|word| !self.present.contains(*word) && (word.starts_with("Input_") || self.available.contains_key(*word)))
            .collect();
        if (!add && !missing.is_empty())
            || self.present.len() + missing.len() > MAX_INPUTS
            || missing.iter().any(|name| !self.available.contains_key(*name))
        {
            return Err("unavailable input".into());
        }
        for name in missing {
            params.push(self.available[name].clone());
            self.present.insert(name.to_owned());
            self.added.push(name.to_owned());
        }
        Ok(expanded)
    }
}

pub(super) fn expand(locals: &[(String, String)], formula: &str, before: usize, depth: usize, out: &mut String) -> Result<()> {
    if depth > 24 {
        return Err("input condition nesting limit".into());
    }
    for piece in formula.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_') {
        let word = piece.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if let Some(index) = word.strip_prefix("Value_").and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) {
            let (_, expr) = locals.get(index).filter(|_| index < before).ok_or("invalid input expression")?;
            out.push('(');
            expand(locals, expr, index, depth + 1, out)?;
            out.push(')');
            out.push_str(&piece[word.len()..]);
        } else {
            out.push_str(piece);
        }
        if out.len() > 900 {
            return Err("input condition too long".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delegated(master: &str, panel: &str, rules: &str) -> (Value, Vec<String>) {
        let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
        let catalog = Catalog { entries: vec![entry("Panel.gsm")], ..Catalog::default() };
        let loaded = Loaded::default();
        let mut caller = source::Scripts::default();
        let mut b = Builder::new();
        for key in ["reach", "gap", "lift"] {
            caller.scalar(key, "length", 800.).unwrap();
            b.input(&format!("Input_{key}"), "length", json!(800)).unwrap();
            b.vars.insert(key.into(), format!("(Input_{key} / 1000)"));
        }
        for key in ["fixed", "unused"] {
            caller.scalar(key, "yesno", 1.).unwrap();
            b.input(&format!("Input_{key}"), "yesno", json!(true)).unwrap();
            b.vars.insert(key.into(), format!("Input_{key}"));
        }
        let mut def = b.data.clone();
        def["parameters"].as_array_mut().unwrap().truncate(4);
        let mut called = caller.clone();
        called.by_role.insert("UISC".into(), panel.into());
        loaded.macros.borrow_mut().insert(("panel".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
        caller.by_role.insert("1DSC".into(), master.into());
        caller.by_role.insert("VLSC".into(), rules.into());
        let (_, access) = lists::told(&catalog, &loaded, &entry("Main.gsm"), &caller, &mut b, lists::Mode::Dialog);
        let mut issues = Vec::new();
        let sizes = [("A", "Width"), ("B", "Depth"), ("ZZYZX", "Height")];
        assert!(access.apply(&b, &mut def, sizes, &mut issues).is_empty());
        assert_eq!(def["parameters"].as_array().unwrap().len(), 4);
        (def, issues)
    }

    #[test]
    fn delegated_panels_follow_the_master_call_and_keep_the_original_inputs() {
        let (def, issues) = delegated(
            "if glob_script_type = 4 then call 'Panel' parameters all localKind = 1",
            "ui_page 1,-1,'Section'\nui_infield 'fixed',0,0,80,18\n\
             ui_page 2,1,'Label'\nif fixed then ui_infield{3} 'Reach',0,0,80,18 ui_tooltip 'Width'",
            "",
        );
        let control = &def["parameters"][0]["input"]["controls"][0];
        assert_eq!(control["show"], "Input_fixed", "{issues:?}");
        assert_eq!(control["parent"], 1);
        assert_eq!(control["page"], 2);
        assert_eq!(control["tooltip"], "Width");
        assert_eq!(def["parameters"][3]["input"]["controls"][0]["title"], "Section");
    }

    #[test]
    fn delegated_panels_reject_overrides_reassignments_and_unavailable_guards() {
        let (def, issues) = delegated(
            "if glob_script_type = 4 then call 'Panel' parameters all gap = gap",
            "ui_page 1,-1,'Sizes'\nui_infield 'reach',0,0,80,18\nui_infield 'gap',0,20,80,18\n\
             lift = reach\nui_infield 'lift',0,40,80,18\nif unused then ui_infield 'fixed',0,60,80,18",
            "hideparameter 'reach'\nif fixed then lock 'reach'",
        );
        let reach = &def["parameters"][0]["input"];
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(reach["controls"][0]["title"], "Sizes");
        assert!(def["parameters"].as_array().unwrap()[1..].iter().all(|p| p["input"]["controls"].is_null()));
        assert!(issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn delegated_panels_never_mix_calls_or_claim_an_unforwarded_field() {
        for master in ["call 'Panel' parameters reach = reach", "call 'Panel' parameters all\ncall 'Panel' parameters all"] {
            let (def, issues) = delegated(master, "ui_page 1,-1,'Sizes'\nui_infield 'reach',0,0,80,18", "");
            assert!(def["parameters"][0]["input"]["controls"].is_null(), "{master}");
            assert!(issues.iter().any(|issue| issue.contains("custom controls")));
        }
    }

    fn panels(ui: &str) -> Conversion {
        panels_at(ui, None)
    }

    fn panels_at(ui: &str, current: Option<f64>) -> Conversion {
        let entry = Entry {
            path: "Panel.gsm".into(),
            part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
            ..Entry::default()
        };
        let mut scripts = source::Scripts::default();
        for key in ["reach", "lift", "gap"] {
            scripts.scalar(key, "length", 800.).unwrap();
        }
        scripts.scalar("fixed", "yesno", 1.).unwrap();
        if let Some(id) = current {
            scripts.scalar(CURRENT_PAGE, "integer", id).unwrap();
        }
        scripts.by_role.insert("2DSC".into(), "line2 0,0,reach,lift\nline2 0,0,gap,0".into());
        scripts.by_role.insert("VLSC".into(), "hideparameter 'reach'\nif fixed then lock 'reach'".into());
        scripts.by_role.insert("UISC".into(), ui.into());
        crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0
    }

    #[test]
    fn input_panels_current_page_reads_parent_and_child_controls_without_exporting_navigation() {
        let ui = "ui_current_page GS_UI_CURRENT_PAGE\n\
                  ui_page 12,-1,'Frame'\n\
                  if gs_ui_current_page = 12 then gosub \"frame\"\n\
                  if gs_ui_current_page = 39 then ui_infield 'gap',0,40,80,18\n\
                  ui_page 39,12,'Bars'\n\
                  if gs_ui_current_page = 39 then gosub \"bars\"\n\
                  end\n\
                  \"frame\":\nui_infield 'reach',0,0,80,18\nreturn\n\
                  \"bars\":\nui_infield{2} gs_ui_current_page,0,0,80,18\n\
                  if fixed then ui_infield{2} lift,0,20,80,18\nreturn";
        for selected in [12., 39.] {
            let result = panels_at(ui, Some(selected));
            let def = result.definition.unwrap();
            let fields = def["parameters"].as_array().unwrap();
            assert!(fields.iter().all(|p| p["name"] != "Input_gs_ui_current_page"));
            let field = |key: &str| &fields.iter().find(|p| p["name"] == key).unwrap()["input"];
            let reach = field("Input_reach");
            assert_eq!(reach["hidden"], "1");
            assert_eq!(reach["locked"], "Input_fixed");
            assert_eq!(reach["controls"][0]["page"], 12, "{:?}", result.issues);
            assert_eq!(reach["controls"][0]["title"], "Frame");
            let child = &field("Input_lift")["controls"][0];
            assert_eq!(child["parent"], 12);
            assert_eq!(child["page"], 39);
            assert_eq!(child["title"], "Frame / Bars");
            assert_eq!(child["show"], "Input_fixed");
            // This field runs while viewing the child, but is on the other page.
            assert!(field("Input_gap")["controls"].is_null());
            assert!(!result.issues.iter().any(|issue| issue.contains("custom controls") || issue.contains("editable parameter set")));
        }
    }

    #[test]
    fn input_panels_current_page_reuses_the_placement_and_the_operation_budget() {
        let mut opening: Opening = serde_json::from_str("{}").unwrap();
        opening.assigned = true;
        opening.reveal_side = Some(true);
        let part = Part { opening: Some(opening), ..Part::default() };
        let entry = Entry { path: "Panel.gsm".into(), part: Some(part), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.scalar(CURRENT_PAGE, "integer", 5.).unwrap();
        scripts.by_role.insert("1DSC".into(), "placed = GLOB_INTGUID <> ''\nselected = gs_ui_current_page".into());
        scripts.by_role.insert(
            "UISC".into(),
            "ui_current_page gs_ui_current_page\nui_page 5,-1,'Frame'\n\
             if selected = 5 then ui_infield 'frame',0,0,80,18\n\
             ui_page 6,5,'Bars'\nif placed and wido_reveal_side and selected = 6 then ui_infield 'bars',0,0,80,18"
                .into(),
        );
        for short in [false, true] {
            let mut b = Builder::new();
            b.vars.insert(CURRENT_PAGE.into(), "5".into());
            if short {
                b.limit = 128;
                for i in 0..b.limit {
                    b.vars.insert(format!("key{i}"), "1".into());
                }
            }
            let (_, access) = lists::told(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, lists::Mode::Dialog);
            assert_eq!(access.partial, short);
            assert_eq!(access.fields.len(), if short { 1 } else { 2 });
            assert_eq!(access.fields[0].name, "frame");
            if !short {
                assert_eq!(access.fields[1].name, "bars");
                assert!(b.unset.borrow().is_empty(), "{:?}", b.unset);
            }
        }
    }

    #[test]
    fn branch_search_placed_profile_bounds_skip_dialog_pages_without_changing_values() {
        let read = |mode| {
            let entry = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
            let mut scripts = source::Scripts::default();
            let mut b = Builder::new();
            scripts.scalar("bars", "integer", 3.).unwrap();
            scripts.scalar(CURRENT_PAGE, "integer", 1.).unwrap();
            b.vars.insert(CURRENT_PAGE.into(), "1".into());
            b.vars.insert("bars".into(), "Input_bars".into());
            b.input("Input_bars", "integer", json!(3)).unwrap();
            scripts.by_role.insert("VLSC".into(), "values 'bars' 2,3,7\nhideparameter 'bars'".into());
            scripts.by_role.insert(
                "UISC".into(),
                "ui_current_page gs_ui_current_page\nui_page 1,-1,'Section'\nui_page 2,1,'Grid'\n\
                  if gs_ui_current_page=2 then ui_infield 'bars',0,0,120,18"
                    .into(),
            );
            let (limits, access) = lists::told(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, mode);
            (limits, access.fields.len(), b.steps)
        };
        let (probe, before, steps) = read(lists::Mode::Bounds);
        let (finalized, fields, full) = read(lists::Mode::Dialog);
        assert_eq!(probe["bars"].items.len(), 3);
        assert_eq!(probe, finalized);
        assert_eq!((before, fields), (0, 1));
        assert!(steps < full);
    }

    #[test]
    fn branch_search_placed_profile_dialog_search_retains_controls_on_both_panels() {
        use crate::convert::InputLimits;
        use openarchistudio_oas::formula::eval;
        let entry = Entry { path: "Grid.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        let mut b = Builder::new();
        let mut limits = InputLimits { profile: true, ..Default::default() };
        for key in ["pattern", "bars", "rails", "common"] {
            scripts.scalar(key, "integer", 2.).unwrap();
            b.input(&format!("Input_{key}"), "integer", json!(2)).unwrap();
            b.vars.insert(key.into(), format!("Input_{key}"));
        }
        limits.choices.insert("Input_pattern".into(), vec![1., 2., 3.]);
        b.shared.use_limits(Some(limits.into()));
        for (key, n) in [(CURRENT_PAGE, 4), ("side", 1)] {
            scripts.scalar(key, "integer", f64::from(n)).unwrap();
            b.vars.insert(key.into(), n.to_string());
        }
        scripts.by_role.insert(
            "VLSC".into(),
            "values 'side' 1,2\nvalues 'pattern' 1,2,3\nhideparameter 'bars','rails','pattern'\nlock 'rails'".into(),
        );
        scripts.by_role.insert(
            "UISC".into(),
            "ui_current_page gs_ui_current_page\nui_page 4,-1,'Panel'\n\
             ui_infield{3} 'side',0,0,120,18,8,'',0,1,20,20,0,0,1,'Left',1,2,'Right',2\n\
             if side = 1 then\n\
             for j=1 to 3\npicked=j\nif pattern=j then j=3\nnext j\n\
             fieldName='pattern'\nui_infield{4} fieldName,0,20,120,18,8,'',0,1,20,20,0,0,1,'A',1,2,'B',2,3,'C',3\n\
             if picked=2 and j=4 then ui_infield 'bars',0,40,120,18\n\
             if pattern=1 then ui_infield 'common',0,60,120,18\n\
             else\nui_infield 'rails',0,20,120,18\n\
             if pattern=3 then ui_infield 'common',0,60,120,18\nendif"
                .into(),
        );
        let mut def = b.data.clone();
        let (_, access) = lists::told(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, lists::Mode::Dialog);
        access.apply(&b, &mut def, [("A", "Width"), ("B", "Depth"), ("ZZYZX", "Height")], &mut Vec::new());
        let fields = def["parameters"].as_array().unwrap();
        let group = |i: usize| &fields[i]["input"]["controls"][0]["group"];
        assert_eq!(group(0), "Left");
        assert_eq!(group(1), "Left");
        assert_eq!(group(2), "Right");
        let common = fields[3]["input"]["controls"].as_array().unwrap();
        assert_eq!(common.len(), 2);
        assert!(common.iter().all(|c| c["group"].is_null()));
        assert_ne!(common[0]["show"], common[1]["show"]);
        assert_eq!(fields[0]["input"]["hidden"], "1");
        assert_eq!(fields[2]["input"]["locked"], "1");
        let visible = fields[1]["input"]["controls"][0]["show"].as_str().unwrap();
        for n in [1., 2., 3.] {
            assert_eq!(eval(visible, &mut |k| (k == "Input_pattern").then_some(n).ok_or_else(String::new)).unwrap(), f64::from(n == 2.));
        }
    }

    #[test]
    fn input_panels_finite_selector_follows_the_original_call_without_switching_the_model() {
        let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
        let catalog = Catalog { entries: vec![entry("Panel.gsm")], ..Catalog::default() };
        for (initial, binding, rules, model, both) in [
            (9, "pick", "", "", true),
            (4, "pick", "", "", true),
            (9, "pick", "lock 'pick'", "", false),
            (9, "pick", "", "block pick,1,1", false),
            (9, "9", "", "", false),
        ] {
            let loaded = Loaded::default();
            let mut caller = source::Scripts::default();
            let mut b = Builder::new();
            for key in ["east", "west"] {
                caller.scalar(key, "integer", 3.).unwrap();
                b.input(&format!("Input_{key}"), "integer", json!(3)).unwrap();
                b.vars.insert(key.into(), format!("Input_{key}"));
            }
            caller.scalar(CURRENT_PAGE, "integer", 2.).unwrap();
            b.vars.insert(CURRENT_PAGE.into(), "2".into());
            caller.scalar("pick", "integer", f64::from(initial)).unwrap();
            b.vars.insert("pick".into(), initial.to_string());
            let mut panel = source::Scripts::default();
            panel.scalar("pick", "integer", 9.).unwrap();
            panel.by_role.insert(
                "UISC".into(),
                "ui_infield{3} 'pick',0,0,120,18,8,'',0,1,20,20,0,0,1,'West',4,2,'East',9\n\
                 if pick = 9 then\nui_outfield 'Columns',0,30,50,18\nui_infield 'east',52,30,60,18\n\
                 else\nui_outfield 'Rows',0,30,50,18\nui_infield 'west',52,30,60,18\nendif"
                    .into(),
            );
            loaded.macros.borrow_mut().insert(("panel".into(), String::new(), String::new()), (0, std::rc::Rc::new(panel)));
            caller.by_role.insert("3DSC".into(), model.into());
            caller.by_role.insert("VLSC".into(), format!("values 'pick' 9,4\nhideparameter 'east','west'\nlock 'west'\n{rules}"));
            caller.by_role.insert(
                "UISC".into(),
                format!(
                    "ui_current_page gs_ui_current_page\nui_page 2,-1,'Outer'\nui_page 3,2,'Panel'\n\
                         if gs_ui_current_page = 3 then call 'Panel' parameters pick={binding}"
                ),
            );
            let mut def = b.data.clone();
            let (_, access) = lists::told(&catalog, &loaded, &entry("Main.gsm"), &caller, &mut b, lists::Mode::Dialog);
            assert_eq!(b.vars.get("pick"), Some(&initial.to_string()));
            assert!(access.apply(&b, &mut def, [("A", "Width"), ("B", "Depth"), ("ZZYZX", "Height")], &mut Vec::new()).is_empty());
            let fields = def["parameters"].as_array().unwrap();
            assert_eq!(fields.len(), 2);
            let east = &fields[0]["input"];
            let west = &fields[1]["input"];
            assert_eq!(east["hidden"], "1");
            assert_eq!(west["hidden"], "1");
            assert_eq!(west["locked"], "1");
            assert_eq!(east["controls"][0]["caption"], "Columns");
            if both {
                assert_eq!(east["controls"][0]["group"], "East");
                assert_eq!(west["controls"][0]["group"], "West");
                assert_eq!(west["controls"][0]["caption"], "Rows");
                assert_eq!(west["controls"][0]["title"], "Outer / Panel");
                assert_eq!(east["controls"][0]["order"], 1);
                assert_eq!(west["controls"][0]["order"], 2);
            } else {
                assert!(west["controls"].is_null());
            }
        }
    }

    #[test]
    fn input_panels_split_inline_tooltips_before_layout_and_keep_list_item_precedence() {
        let ui = "ui_page 1,0,'Plan'\nui_outfield 'Reach',0,50,45,20\n\
                ui_infield 'reach',50,50,90,20 UI_TOOLTIP `Set the depth, or width`\n\
                ui_outfield 'Lift ui_tooltip here',0,20,45,20 ui_tooltip 'Altitude'\nui_infield{2} lift,50,20,90,20\n\
                ui_page 2,0,'List'\nui_listfield 4,0,0,240,100 ui_tooltip 'Default'\n\
                ui_listitem 1,4,'reach' ui_tooltip 'Custom'\nui_listitem 2,4,'gap'\nui_listitem 3,4,'lift' ui_tooltip userTip";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let controls = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"]["controls"];
        let reach = controls("Input_reach");
        assert_eq!(reach[0]["caption"], "Reach");
        assert_eq!(reach[0]["order"], 1);
        assert_eq!(reach[0]["tooltip"], "Set the depth, or width");
        assert_eq!(reach[1]["tooltip"], "Custom");
        let lift = controls("Input_lift");
        assert_eq!(lift[0]["caption"], "Lift ui_tooltip here");
        assert_eq!(lift[0]["tooltip"], "Altitude");
        assert!(lift[1]["tooltip"].is_null());
        assert_eq!(controls("Input_gap")[0]["tooltip"], "Default");
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_use_the_caption_common_to_both_checkbox_states() {
        let ui = "ui_page 1,0,'Sizes'\nui_outfield 'Other',0,0,50,18\n\
                  ui_infield{3} 'fixed',50,0,100,18,\n7,'',0,0,0,0,0,0,\n'',`Preserve width`,0,\n'',`Preserve width`,1\n\
                  ui_page 2,0,'Advanced'\nui_infield{4} 'fixed',50,0,100,18,7,'',2,1,16,16,0,0,0,'Up',1,1,'Down',0";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let field = &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_fixed").unwrap()["input"];
        assert_eq!(field["controls"][0]["caption"], "Preserve width");
        assert!(field["controls"][1]["caption"].is_null());
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_list_items_follow_ids_and_keep_group_captions_and_rules() {
        let ui = "ui_page 1,0,'Panel'\nui_listfield 4,0,0,240,100\n\
                ui_listitem 7,4,'lift'\nui_listitem 4,4,'reach',1,'','Length'\n\
                ui_listitem 2,4,'',0,'','Dimensions'\nui_listitem{2} 3,4,gap,1,'','Interval'\n\
                ui_listitem 5,4,''";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let field = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"];
        let reach = field("Input_reach");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["controls"][0]["caption"], "Length");
        assert_eq!(reach["controls"][0]["group"], "Dimensions");
        assert_eq!(reach["controls"][0]["order"], 1);
        let gap = &field("Input_gap")["controls"][0];
        assert_eq!(gap["group"], "Dimensions");
        assert_eq!(gap["caption"], "Interval");
        assert_eq!(gap["order"], 0);
        let lift = &field("Input_lift")["controls"][0];
        assert!(lift["group"].is_null());
        assert_eq!(lift["order"], 2);
        assert!(!result.issues.iter().any(|issue| issue.contains("controls refer") || issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_dynamic_item_order_does_not_drop_unrelated_captions() {
        let result = panels(
            "ui_page 1,0,'Plan'\nui_listfield 4,0,0,240,100\nui_listitem gap,4,'lift'\n\
                          ui_outfield 'Depth',0,120,45,20\nui_infield 'reach',50,120,100,20 ui_tooltip 'Depth in plan'",
        );
        let def = result.definition.unwrap();
        let reach = def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_reach").unwrap();
        assert_eq!(reach["input"]["controls"][0]["caption"], "Depth");
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_duplicate_list_ids_and_conditional_headers_cannot_change_a_label() {
        let ui = "ui_page 1,0,'Panel'\nui_listfield 4,0,0,240,100\n\
                ui_listitem 2,4,'',0,'','Dimensions'\nui_listitem 2,4,'',0,'','Other'\n\
                ui_listitem 3,4,'lift',1\nui_listfield 5,0,130,240,100\n\
                if fixed then ui_listitem 1,5,'',0,'','Conditional'\nui_listitem 3,5,'gap',1";
        let result = panels(ui);
        let def = result.definition.unwrap();
        for key in ["Input_lift", "Input_gap"] {
            let row = &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"]["controls"][0];
            assert_eq!(row["title"], "Panel");
            assert!(row["group"].is_null());
        }
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn input_panels_root_parent_keeps_hierarchy_and_access_rules() {
        let result = panels(
            "root = -1\nui_page 10,root,'Dimensions'\nui_infield 'reach',100,20,80,18\n\
             ui_page 11,10,'Limits'\nui_infield 'lift',100,60,80,18\n\
             ui_page 12,-1,'More'\nui_infield 'gap',100,40,90,18",
        );
        let def = result.definition.unwrap();
        let field = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"];
        let reach = field("Input_reach");
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(reach["controls"][0]["page"], 10, "{:?}", result.issues);
        assert_eq!(reach["controls"][0]["parent"], 0);
        assert_eq!(reach["controls"][0]["title"], "Dimensions");
        let child = &field("Input_lift")["controls"][0];
        assert_eq!(child["parent"], 10);
        assert_eq!(child["title"], "Dimensions / Limits");
        assert_eq!(field("Input_gap")["controls"][0]["title"], "More");
    }

    #[test]
    fn input_panels_root_does_not_accept_invalid_page_numbers_or_parents() {
        for pair in ["-1,0", "7,-2", "7,-1.5", "7,65536"] {
            let result = panels(&format!("ui_page {pair},'Unknown'\nui_infield 'lift',100,20,80,18"));
            let def = result.definition.unwrap();
            let lift = def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_lift").unwrap();
            assert_ne!(lift["input"]["controls"][0]["title"], "Unknown", "{pair}");
            assert!(result.issues.iter().any(|issue| issue.contains("custom controls")), "{pair}");
        }
    }

    #[test]
    fn input_panels_translate_rows_groups_lists_and_pages_without_renaming_inputs() {
        let ui = "ui_page 10,0,'Details'\nui_page 2,10,'Front'\nui_groupbox 'Opening',0,0,200,120\n\
                  ui_infield 'reach',100,60,70,20\nui_outfield 'Reach',10,62,86,16\n\
                  ui_outfield 'Lift',100,20,70,15\nui_infield{2} lift,100,35,70,20\n\
                  ui_page 4,0,'Edges'\nui_listfield 8,0,0,220,190\nui_listitem 1,8,'gap',0\nui_listitem{2} 2,8,lift,0";
        let result = panels(ui);
        let def = result.definition.unwrap();
        let field = |key: &str| &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == key).unwrap()["input"];
        let reach = field("Input_reach");
        assert_eq!(reach["id"], "reach");
        assert_eq!(reach["hidden"], "1");
        assert_eq!(reach["locked"], "Input_fixed");
        assert_eq!(
            reach["controls"][0],
            json!({
                "page":2, "parent":10, "title":"Details / Front", "group":"Opening", "order":1, "caption":"Reach"
            }),
            "{:?}",
            result.issues
        );
        let lift = field("Input_lift");
        assert_eq!(lift["controls"][0]["order"], 0);
        assert_eq!(lift["controls"][0]["caption"], "Lift");
        assert_eq!(lift["controls"][1]["order"], 3);
        assert_eq!(field("Input_gap")["controls"][0]["order"], 2);
        assert_eq!(field("Input_gap")["controls"][0]["title"], "Edges");
    }

    #[test]
    fn input_panels_use_distinct_parameter_titles_when_a_caption_repeats_in_one_group() {
        let result = panels(
            "ui_page 1,0,'Panel'
\n             ui_outfield 'Count',0,0,48,18
ui_infield 'reach',50,0,50,18
\n             ui_outfield 'Count',0,30,48,18
ui_infield 'lift',50,30,50,18
\n             ui_page 2,0,'Edge'
ui_outfield 'Count',0,0,48,18
ui_infield 'gap',50,0,50,18",
        );
        let def = result.definition.unwrap();
        let fields = def["parameters"].as_array().unwrap();
        let row = |name: &str| &fields.iter().find(|p| p["name"] == name).unwrap()["input"]["controls"][0];
        for name in ["Input_reach", "Input_lift"] {
            assert_eq!(row(name)["page"], 1);
            assert!(row(name)["caption"].is_null());
        }
        assert_eq!(row("Input_gap")["caption"], "Count");
    }

    #[test]
    fn input_panels_leave_ambiguous_captions_and_unresolved_positions_unassigned() {
        let result = panels(
            "ui_dialog 'Settings'\nui_outfield 'One',0,0,49,20\nui_outfield 'Two',0,0,48,20\n\
                             ui_infield 'reach',50,0,50,20\nui_infield 'lift',gap,40,50,20",
        );
        let def = result.definition.unwrap();
        let fields = def["parameters"].as_array().unwrap();
        assert_eq!(fields.len(), 4);
        let reach = fields.iter().find(|p| p["name"] == "Input_reach").unwrap();
        let control = &reach["input"]["controls"][0];
        assert_eq!(control["title"], "Settings");
        assert!(control["caption"].is_null());
        assert!(result.issues.iter().any(|issue| issue.contains("custom controls")));
    }

    #[test]
    fn nominal_size_controls_keep_hidden_rows_locks_and_authored_visibility_separate() {
        let part = Part { signature: "WSYM".into(), placeable: true, ..Part::default() };
        let sizes = crate::convert::dimensions(&part);
        let entry = Entry { path: "Pane.gsm".into(), part: Some(part), ..Entry::default() };
        let pane = |rules: &str, panel: &str, calculated: bool| {
            let mut scripts = source::Scripts::default();
            let mut b = Builder::new();
            for (key, name) in [("a", "Width"), ("b", "Height"), ("zzyzx", "ObjectZ"), ("span", "Input_span")] {
                scripts.scalar(key, "length", 800.).unwrap();
                b.input(name, "length", json!(800)).unwrap();
                b.vars.insert(key.into(), format!("({name} / 1000)"));
            }
            scripts.scalar("fixed", "yesno", 0.).unwrap();
            b.input("Input_fixed", "yesno", json!(false)).unwrap();
            b.vars.insert("fixed".into(), "Input_fixed".into());
            scripts.by_role.insert("VLSC".into(), rules.into());
            scripts.by_role.insert("UISC".into(), panel.into());
            let mut def = b.data.clone();
            if calculated {
                def["parameters"][0] = json!({"name":"Width","kind":"length","formula":"Input_span"});
            }
            let (_, access) = lists::told(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, lists::Mode::Dialog);
            access.apply(&b, &mut def, sizes, &mut Vec::new());
            def["parameters"].take()
        };
        let rules = "hideparameter 'A', 'B', 'ZZYZX', 'span'\nif fixed then lock 'B'";
        let fields = pane(rules, "", false);
        for i in [0, 1, 2, 3] {
            let input = &fields[i]["input"];
            assert_eq!(input["hidden"], "1");
            if i < 2 {
                assert_eq!(input["controls"], json!([{"page":0}]));
            } else {
                assert!(input["controls"].is_null());
            }
        }
        assert_eq!(fields[1]["input"]["locked"], "Input_fixed");
        let fields = pane(
            "hideparameter 'A'\nif fixed then hideparameter 'B'",
            "ui_page 1,-1,'Sizes'\nif fixed then ui_infield 'A',0,0,80,18",
            false,
        );
        assert_eq!(fields[0]["input"]["controls"].as_array().unwrap().len(), 1);
        assert_eq!(fields[0]["input"]["controls"][0]["show"], "Input_fixed");
        assert_eq!(fields[1]["input"]["hidden"], "Input_fixed");
        assert!(fields[1]["input"]["controls"].is_null());
        let fields = pane(rules, "", true);
        assert_eq!(fields[0]["formula"], "Input_span");
        assert!(fields[0]["input"].is_null());
        assert!(fields[3]["input"]["controls"].is_null());
    }

    #[test]
    fn input_access_gdl_keeps_a_switch_used_only_by_the_interface() {
        let entry = Entry {
            path: "Rail.gsm".into(),
            part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
            ..Entry::default()
        };
        let mut scripts = source::Scripts::default();
        scripts.scalar("span", "length", 800.).unwrap();
        scripts.scalar("detail", "yesno", 1.).unwrap();
        scripts.by_role.insert("2DSC".into(), "line2 0,0,span,0".into());
        scripts.by_role.insert("VLSC".into(), "hideparameter 'SPAN'".into());
        scripts.by_role.insert("UISC".into(), "ui_page 3, 1, 'Dimensions'\nif detail then ui_infield{2} span, 0, 0, 90, 12".into());
        let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None)));
        let def = result.definition.unwrap();
        let fields = def["parameters"].as_array().unwrap();
        assert_eq!(fields.len(), 2, "{def}");
        let span = &fields.iter().find(|p| p["name"] == "Input_span").unwrap()["input"];
        assert_eq!(span["hidden"], "1");
        assert_eq!(span["controls"][0]["show"], "Input_detail");
        assert_eq!(result.features["parameters"]["usage"]["settings"], json!(["Input_detail"]));
    }

    #[test]
    fn input_access_gdl_resolves_private_locals_and_refuses_cycles_or_excessive_growth() {
        let mut locals = vec![("Value_1".into(), "not(Input_keep)".into())];
        let mut expression = String::new();
        expand(&locals, "and(Value_1,Input_other)", usize::MAX, 0, &mut expression).unwrap();
        assert_eq!(expression, "and((not(Input_keep)),Input_other)");
        for i in 1..16 {
            locals.push((format!("Value_{}", i + 1), format!("or(Value_{i},Value_{i})")));
        }
        assert!(expand(&locals, "Value_16", usize::MAX, 0, &mut String::new()).is_err());
        locals[0].1 = "Value_1".into();
        assert!(expand(&locals, "Value_1", usize::MAX, 0, &mut String::new()).is_err());
    }
}
