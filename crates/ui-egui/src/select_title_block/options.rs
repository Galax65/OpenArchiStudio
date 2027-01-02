//! Model View Options. Keep the edits local until OK in the owning dialog.
use super::*;
use openarchistudio_core::ids::Guid;
use openarchistudio_core::model_options::{Book, Combination, Field, Usage, Uses};
use serde_json::Value;

pub(super) struct Editor {
    book: Book,
    current: Option<Guid>,
    search: String,
    new_name: Option<String>,
    error: Option<String>,
    target: Target,
    readers: Option<Uses>,
    linked_views: Option<std::collections::BTreeMap<Guid, Vec<Id>>>,
    revision: u64,
    samples: samples::Samples,
}
enum Target {
    View(Id),
    Window(Value),
}

fn label(set: &Combination) -> &str {
    if set.name.is_empty() { t("Custom") } else { &set.name }
}

fn ordered(book: &Book) -> Vec<(Guid, &Combination)> {
    let mut list = book.sets.iter().map(|(id, set)| (*id, set)).collect::<Vec<_>>();
    list.sort_by(|a, b| label(a.1).cmp(label(b.1)));
    list
}
fn caption_for(book: &Book, key: Option<Guid>, model: bool) -> &str {
    let working = if model { book.model } else { book.plan };
    key.or(working).and_then(|id| book.sets.get(&id)).map_or_else(|| t("Default"), label)
}
pub(super) fn combo(ui: &mut egui::Ui, book: &Book, key: &mut Option<Guid>, model: bool, width: f32) {
    crate::dropdown::sized(ui, "mvo-list", width).selected_text(caption_for(book, *key, model)).show_ui(ui, |ui| {
        ui.selectable_value(key, None, t(msg!("Use working window settings")));
        for (id, set) in ordered(book) {
            if !set.name.is_empty() || Some(id) == *key {
                ui.push_id(id, |ui| ui.selectable_value(key, Some(id), label(set)));
            }
        }
    });
}

fn readers(ui: &mut egui::Ui, uses: &[Usage]) {
    use crate::icons::{Icon, paint};
    use openarchistudio_core::object::Category;
    let (r, response) = ui.allocate_exact_size(egui::vec2(36., 18.), egui::Sense::hover());
    if uses.is_empty() || !ui.is_rect_visible(r) {
        return;
    }
    let kind = |c| match c {
        Category::Door => (Icon::Door, crate::lang::tc("category-plural", "Doors")),
        Category::Window => (Icon::Window, crate::lang::tc("category-plural", "Windows")),
        _ => (Icon::Component, t("Objects")),
    };
    let (icon, name) = kind(uses[0].category);
    let common = uses.iter().all(|u| kind(u.category).0 == icon);
    let ink = if ui.is_enabled() { crate::pal().text } else { ui.visuals().weak_text_color() };
    let at = |i| egui::Rect::from_min_size(r.min + egui::vec2(i, 1.), egui::vec2(16., 16.));
    paint(ui.painter(), if common { icon } else { Icon::Component }, at(0.), ink);
    let plan = uses.iter().any(|u| u.plan);
    let model = uses.iter().any(|u| !u.plan);
    if plan != model {
        paint(ui.painter(), if plan { Icon::Plan } else { Icon::View3D }, at(19.), controls::blue(ui));
    } else {
        for (i, sym) in [Icon::Plan, Icon::View3D].into_iter().enumerate() {
            paint(
                ui.painter(),
                sym,
                egui::Rect::from_min_size(r.min + egui::vec2(22., 9. * i as f32), egui::vec2(9., 9.)),
                controls::blue(ui),
            );
        }
    }
    response.on_hover_ui(|ui| {
        if common {
            ui.label(name);
        } else {
            for group in [Category::Door, Category::Window, Category::Generic] {
                let (candidate, label) = kind(group);
                if uses.iter().any(|u| kind(u.category).0 == candidate) {
                    ui.label(label);
                }
            }
        }
        if plan {
            ui.label(t("Plan"));
        }
        if model {
            ui.label(t("3D"));
        }
    });
}

/// Use our own state marks on library buttons. The project carries the
/// labels and values, not the library author's artwork. Keep the whole
/// label in the accessible button even when the column truncates it.
fn picture_choice(ui: &mut egui::Ui, selected: bool, toggle: bool, text: &str, tip: &str) -> bool {
    let mark = egui::Atom::custom(egui::Id::new("choice-mark"), [24., 16.]);
    let button = egui::Button::selectable(selected, (mark, text, egui::Atom::grow())).truncate();
    let response = ui.add_sized([ui.available_width(), 24.], button);
    if ui.is_rect_visible(response.rect) {
        let centre = response.rect.left_center() + egui::vec2(16., 0.);
        let ink = ui.style().interact(&response).fg_stroke.color;
        let stroke = egui::Stroke::new(1.25, ink);
        let painter = ui.painter();
        if toggle {
            let track = egui::Rect::from_center_size(centre, egui::vec2(22., 12.));
            painter.rect_stroke(track, 6., stroke, egui::StrokeKind::Inside);
            painter.circle_filled(centre + egui::vec2(if selected { 5. } else { -5. }, 0.), 3.5, ink);
        } else {
            painter.circle_stroke(centre, 6., stroke);
            if selected {
                painter.circle_filled(centre, 3.5, ink);
            }
        }
    }
    response
        .on_hover_ui(|ui| {
            ui.label(text);
            if text != tip && !tip.is_empty() {
                ui.weak(tip);
            }
        })
        .clicked()
}

fn control(ui: &mut egui::Ui, f: &mut Field, uses: &[Usage]) -> bool {
    let mut changed = false;
    let n = f.columns.max(1) as usize;
    let array = f.rows != 0;
    for (i, v) in f.values.iter_mut().enumerate() {
        let title = if f.label.is_empty() { &f.name } else { &f.label };
        let name = if !array {
            title.clone()
        } else if f.columns == 0 {
            format!("{} [{}]", title, i + 1)
        } else {
            format!("{} [{}, {}]", title, i / n + 1, i % n + 1)
        };
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                if f.locked {
                    ui.disable();
                }
                use openarchistudio_core::model_options::Control;
                let tip = if f.tooltip.is_empty() { name.as_str() } else { f.tooltip.as_str() };
                readers(ui, uses);
                let label = caption(ui, (ui.available_width() * 0.49).min(314.), &name);
                if !f.tooltip.is_empty() {
                    ui.interact(label, ui.id().with("hint"), egui::Sense::hover()).on_hover_text(tip);
                }
                if matches!(f.control, Some(Control::PictureRadio)) {
                    ui.vertical(|ui| {
                        for option in &f.choices {
                            let selected = option.value == *v;
                            if picture_choice(ui, selected, false, &option.label, tip) && !selected {
                                v.clone_from(&option.value);
                                changed = true;
                            }
                        }
                    });
                    return;
                }
                if let Value::Bool(on) = v
                    && f.control == Some(Control::PictureToggle)
                {
                    if picture_choice(ui, *on, true, if *on { t("On") } else { t("Off") }, tip) {
                        *on = !*on;
                        changed = true;
                    }
                    return;
                }
                if !f.choices.is_empty() {
                    let selected = f.choices.iter().find(|c| c.value == *v).map_or_else(|| v.to_string(), |c| c.label.clone());
                    crate::dropdown::field(ui, "library-choice")
                        .selected_text(&selected)
                        .show_ui(ui, |ui| {
                            for choice in &f.choices {
                                changed |= ui.selectable_value(v, choice.value.clone(), &choice.label).changed();
                            }
                        })
                        .response
                        .on_hover_text(selected);
                    return;
                }
                match v {
                    Value::Bool(b) => {
                        changed |= ui.checkbox(b, "").on_hover_text(tip).changed();
                    }
                    Value::String(s) => {
                        changed |= ui.add(egui::TextEdit::singleline(s).desired_width(ui.available_width() - 3.)).changed();
                    }
                    Value::Number(x) if x.is_i64() => {
                        if let Some(mut value) = x.as_i64()
                            && ui.add(egui::DragValue::new(&mut value).range(i32::MIN as i64..=i32::MAX as i64)).changed()
                        {
                            *v = json!(value);
                            changed = true;
                        }
                    }
                    Value::Number(x) => {
                        let suffix = match f.kind.as_str() {
                            "length" => " mm",
                            "angle" => "°",
                            _ => "",
                        };
                        if let Some(mut value) = x.as_f64()
                            && ui.add(egui::DragValue::new(&mut value).speed(0.1).suffix(suffix)).changed()
                        {
                            *v = json!(value);
                            changed = true;
                        }
                    }
                    _ => {
                        ui.weak("—");
                    }
                }
            });
        });
    }
    changed
}

enum File {
    Import,
    Export(String),
}
impl Editor {
    fn new(book: &Book, current: Option<Guid>, target: Target) -> Self {
        let mut book = book.clone();
        let current = current.or_else(|| {
            if book.sets.is_empty() {
                let key = Guid::new();
                book.sets.insert(key, Combination { name: t("Default").to_owned(), ..Default::default() });
                Some(key)
            } else {
                ordered(&book).first().map(|(id, _)| *id)
            }
        });
        Self {
            book,
            current,
            search: String::new(),
            new_name: None,
            error: None,
            target,
            readers: None,
            linked_views: None,
            revision: 0,
            samples: Default::default(),
        }
    }
    pub(super) fn for_view(book: &Book, id: Id, current: Option<Guid>) -> Self {
        Self::new(book, current, Target::View(id))
    }
    fn insert(&mut self, set: Combination) -> Result<(), String> {
        if set.name.trim().is_empty() || self.book.sets.values().any(|s| s.name.trim().to_lowercase() == set.name.trim().to_lowercase()) {
            return Err(t(msg!("Enter a unique combination name.")).to_owned());
        }
        let mut book = self.book.clone();
        let key = Guid::new();
        book.sets.insert(key, set);
        book.validate()?;
        self.current = Some(key);
        self.book = book;
        self.search.clear();
        Ok(())
    }
    fn import(&mut self, path: &std::path::Path) -> Result<(), String> {
        use std::io::Read;
        let mut data = Vec::new();
        std::fs::File::open(path).and_then(|f| f.take(8_388_609).read_to_end(&mut data)).map_err(|e| e.to_string())?;
        if data.len() > 8_388_608 {
            return Err(t(msg!("The combination file is too large.")).to_owned());
        }
        let set = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        self.insert(set)
    }
    fn panels(&mut self, ui: &mut egui::Ui, m: &std::sync::Arc<Model>, request: &mut Option<File>) {
        let w = ui.available_width();
        let left = (w * 0.31).clamp(190., 290.);
        let max_height = (ui.ctx().content_rect().height() - 224.).clamp(190., 492.);
        let h = max_height;
        ui.allocate_ui_with_layout(egui::vec2(w, h + 40.), egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.vertical(|ui| {
                ui.set_width(left);
                controls::search(ui, &mut self.search, msg!("Search combinations"), left);
                let query = self.search.to_lowercase();
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ScrollArea::vertical().id_salt("mvo-sets").auto_shrink([false, false]).max_height(h - 85.).show(ui, |ui| {
                        for (id, set) in ordered(&self.book) {
                            if (set.name.is_empty() && Some(id) != self.current) || !label(set).to_lowercase().contains(&query) {
                                continue;
                            }
                            ui.push_id(id, |ui| {
                                let active = Some(id) == self.current;
                                let fill = if active { controls::blue(ui) } else { egui::Color32::TRANSPARENT };
                                let ink = if active { egui::Color32::WHITE } else { crate::pal().text };
                                let text = egui::RichText::new(label(set)).color(ink);
                                let row = egui::Button::new("")
                                    .left_text(text)
                                    .fill(fill)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(0.)
                                    .truncate();
                                if ui.add_sized([ui.available_width(), 23.], row).on_hover_text(label(set)).clicked() {
                                    self.current = Some(id);
                                    self.error = None;
                                }
                            });
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t(msg!("New combination…"))).clicked() {
                        self.new_name = Some(String::new());
                    }
                    if ui.add_enabled(self.current.is_some() && self.book.sets.len() > 1, egui::Button::new(t("Delete"))).clicked()
                        && let Some(key) = self.current
                    {
                        if self.book.in_use(m, key) {
                            self.error = Some(t(msg!("This combination is used by a view.")).to_owned());
                        } else {
                            self.book.sets.remove(&key);
                            self.current = ordered(&self.book).into_iter().find(|(_, s)| !s.name.is_empty()).map(|(id, _)| id);
                            self.error = None;
                        }
                    }
                    if controls::tool(ui, crate::icons::Icon::Open, "Import", false) {
                        *request = Some(File::Import);
                    }
                    if ui.add_enabled_ui(self.current.is_some(), |ui| controls::tool(ui, crate::icons::Icon::Save, "Export", false)).inner
                        && let Some(set) = self.current.and_then(|id| self.book.sets.get(&id))
                    {
                        match serde_json::to_string_pretty(set) {
                            Ok(text) => *request = Some(File::Export(text)),
                            Err(e) => self.error = Some(e.to_string()),
                        }
                    }
                });
                if let Some(name) = &mut self.new_name {
                    ui.add(egui::TextEdit::singleline(name).hint_text(t("Name")).desired_width(left - 12.));
                    let value = name.trim().to_owned();
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!value.is_empty(), egui::Button::new(t("Create"))).clicked() {
                            let mut copy = self.current.and_then(|id| self.book.sets.get(&id).cloned()).unwrap_or_default();
                            copy.name = value;
                            self.error = self.insert(copy).err();
                            if self.error.is_none() {
                                self.new_name = None;
                            }
                        }
                        if ui.button(t("Cancel")).clicked() {
                            self.new_name = None;
                        }
                    });
                }
            });
            let (line, _) = ui.allocate_exact_size(egui::vec2(1., h + 18.), egui::Sense::hover());
            ui.painter().vline(line.center().x, line.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 5.).max(200.));
                let Some(id) = self.current else {
                    ui.weak(t(msg!("Choose or create a combination.")));
                    return;
                };
                let Some(set) = self.book.sets.get_mut(&id) else { return };
                // There may be many more elements than views. Collect the
                // explicit assignments once while the modal owns the edits.
                let linked = self.linked_views.get_or_insert_with(|| {
                    let mut views = std::collections::BTreeMap::<Guid, Vec<Id>>::new();
                    for (&view, element) in m.elements.iter() {
                        if let Some(key) = openarchistudio_core::graphics::graphics_of_element(element).and_then(|g| g.model_options_id) {
                            views.entry(key).or_default().push(view);
                        }
                    }
                    views
                });
                let views = linked.get(&id).map_or(&[][..], Vec::as_slice);
                ui.horizontal(|ui| {
                    ui.strong(t("Name"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!("{}  {}", t("Views"), views.len())).on_hover_ui(|ui| {
                            for &view in views.iter().take(12) {
                                if let Some(name) = m.view_name(view) {
                                    ui.label(m.view_caption(view, name));
                                }
                            }
                            if views.len() > 12 {
                                ui.weak(format!("+{}", views.len() - 12));
                            }
                            if self.book.plan == Some(id) {
                                ui.label(t("Plan"));
                            }
                            if self.book.model == Some(id) {
                                ui.label(t("3D"));
                            }
                        });
                    });
                });
                ui.add(egui::TextEdit::singleline(&mut set.name).desired_width(ui.available_width() - 10.).hint_text(t("Custom")));
                ScrollArea::vertical().id_salt(("mvo-options", id)).auto_shrink([false, false]).max_height(h - 30.).show(ui, |ui| {
                    let initial = (set.construction, set.parts);
                    section(ui, msg!("Construction element options"), true, |ui| {
                        sketch::construction(ui, &mut set.construction);
                    });
                    sketch::parts(ui, &mut set.parts);
                    if initial != (set.construction, set.parts) {
                        self.revision += 1;
                    }
                    for n in 0..set.libraries.len() {
                        let lib = &set.libraries[n];
                        if lib.fields.iter().all(|f| f.hidden) {
                            continue;
                        }
                        ui.push_id(n, |ui| {
                            let lib = &set.libraries[n];
                            let title = [lib.title.as_str(), &lib.name, &lib.guid]
                                .into_iter()
                                .find(|s| !s.is_empty())
                                .unwrap_or_default()
                                .to_owned();
                            section(ui, &title, false, |ui| {
                                let readers = self.readers.get_or_insert_with(|| Uses::of(m));
                                self.samples.show(ui, m, id, set, &set.libraries[n], self.revision);
                                let lib = &mut set.libraries[n];
                                let mut group = String::new();
                                for (index, f) in lib.fields.iter_mut().enumerate().filter(|(_, f)| !f.hidden) {
                                    if f.group != group {
                                        group.clone_from(&f.group);
                                        if !group.is_empty() {
                                            ui.separator();
                                            ui.strong(&group);
                                        }
                                    }
                                    let usage = readers.for_field(&lib.guid, &lib.revision, f);
                                    if ui.push_id(index, |ui| control(ui, f, usage)).inner {
                                        self.revision += 1;
                                        ui.ctx().request_repaint();
                                    }
                                }
                            });
                        });
                    }
                });
            });
        });
        if let Some(e) = &self.error {
            ui.colored_label(crate::pal().error, e);
        }
    }
    fn validate(&self) -> Result<(), String> {
        self.book.validate()?;
        if let Some(id) = self.current {
            let name = self.book.sets[&id].name.trim();
            if !name.is_empty() && self.book.sets.iter().any(|(i, s)| *i != id && s.name.trim().to_lowercase() == name.to_lowercase()) {
                return Err(t(msg!("Enter a unique combination name.")).to_owned());
            }
        }
        Ok(())
    }
}
impl BimApp {
    pub(crate) fn edit_model_options(&mut self, view: Value) {
        let m = &self.session.model;
        let model = view.as_u64().is_none_or(|id| matches!(m.elements.get(id), Some(Element::View3D(_))));
        let book = &m.model_options;
        let current = view
            .as_u64()
            .and_then(|id| openarchistudio_core::graphics::graphics_of(m, id))
            .and_then(|g| g.model_options_id)
            .or(if model { book.model } else { book.plan });
        let editor = Editor::new(book, current, Target::Window(view));
        self.open_select_title_block(None);
        if let Some(dialog) = self.select_title_block.as_mut() {
            dialog.options_editor = Some(editor);
        }
    }

    pub(crate) fn model_options_picker(&mut self, ui: &mut egui::Ui) {
        let Some(view) = self.graphic_view() else { return };
        let m = &self.session.model;
        let mut key = self.graphics_shown().model_options_id;
        let before = key;
        let button = crate::icon_button(ui, crate::icons::Icon::ModelGroup, msg!("MVO")).on_hover_text(t(msg!("Model View Options")));
        if button.clicked() {
            self.edit_model_options(view);
            return;
        }
        if !m.model_options.sets.is_empty() {
            combo(ui, &m.model_options, &mut key, self.sheet == Sheet::View3D, (ui.spacing().combo_width - 20.).max(28.));
            if before != key {
                self.run("graphics", json!({"view":view,"model_options":key}));
            }
        }
    }

    pub(in crate::select_title_block) fn model_options_dialog(&mut self, ctx: &Context, mut d: SelectTitleBlock, mut editor: Editor) {
        let (mut ok, mut cancel, mut request) = (false, false, None);
        let title = t(msg!("Model View Options"));
        let r = Modal::new(UiId::new("model-view-options"), title).width((ctx.content_rect().width() - 72.).clamp(470., 1050.)).show(
            ctx,
            |ui| {
                crate::popup::body_salted(ui, "mvo-body", |ui| editor.panels(ui, &self.session.model, &mut request));
                crate::popup::footer(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ok = ui
                            .add_enabled(
                                editor.new_name.is_none() && editor.current.is_some(),
                                egui::Button::new(t("OK")).min_size(egui::vec2(88., 24.)),
                            )
                            .clicked();
                        cancel = ui.add_sized([88., 24.], egui::Button::new(t("Cancel"))).clicked();
                    });
                });
            },
        );
        if cancel || r.should_close() {
            if matches!(editor.target, Target::View(_)) {
                self.select_title_block = Some(d);
            }
            return;
        }
        if ok {
            if let Err(e) = editor.validate() {
                editor.error = Some(e);
            } else {
                match &editor.target {
                    Target::Window(view) => {
                        let mut commands = Vec::new();
                        if editor.book != self.session.model.model_options {
                            commands.push(("model_options", json!({"catalogue":editor.book})));
                        }
                        let assigned = view
                            .as_u64()
                            .or_else(|| self.session.model.default_3d())
                            .and_then(|id| openarchistudio_core::graphics::graphics_of(&self.session.model, id))
                            .and_then(|g| g.model_options_id);
                        if assigned != editor.current {
                            commands.push(("graphics", json!({"view":view,"model_options":editor.current})));
                        }
                        if commands.is_empty() {
                            return;
                        }
                        match self.exec_batch(title, &commands) {
                            Ok(_) => return,
                            Err(e) => editor.error = Some(e),
                        }
                    }
                    Target::View(id) => {
                        if let Some(entry) = d.view_edits.get_mut(id) {
                            entry.options = editor.current;
                            d.options = editor.book;
                        }
                        self.select_title_block = Some(d);
                        return;
                    }
                }
            }
        }
        d.options_editor = Some(editor);
        self.select_title_block = Some(d);
        if let Some(action) = request {
            let save = matches!(&action, File::Export(_));
            let dialog = rfd::AsyncFileDialog::new().add_filter(title, &["json"]);
            self.ask_file(ctx, dialog, save, move |app, path| {
                if let Some(editor) = app.select_title_block.as_mut().and_then(|d| d.options_editor.as_mut()) {
                    editor.error = match action {
                        File::Import => editor.import(&path),
                        File::Export(text) => openarchistudio_core::autosave::atomic_write(&path, &text),
                    }
                    .err();
                }
            });
        }
    }
}
