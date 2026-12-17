//! Read and validate before presenting an import. Only the final selection
//! crosses the editor's undo boundary.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Reply = Result<(Vec<Row>, Value), String>;
type Views = Result<(Vec<Piece>, Vec<Mark>), String>;

struct Row {
    label: String,
    path: String,
    search: String,
    status: String,
    notes: Vec<String>,
    issue: bool,
    placements: u64,
    definition: Option<Arc<Value>>,
    exists: bool,
    selected: bool,
}

impl Row {
    fn selectable(&self, partial: bool, snapshots: bool, update: bool) -> bool {
        self.definition.is_some()
            && (!self.exists || update)
            && (self.status == "converted" || (partial && self.status == "partial") || (snapshots && self.status == "static"))
    }
    fn badge(&self) -> &'static str {
        t(match self.status.as_str() {
            "converted" => msg!("Ready to import"),
            "partial" => msg!("Partial transfer"),
            "static" => msg!("Static geometry"),
            "dependency" => msg!("Library dependency"),
            _ => msg!("Requires review"),
        })
    }
}

#[derive(Default)]
pub(super) struct Panel {
    result: Option<Receiver<Reply>>,
    files: Option<Files>,
    evaluated: Value,
    cancelled: Arc<AtomicBool>,
    rows: Vec<Row>,
    coverage: String,
    dependencies: usize,
    materials: Arc<Value>,
    pending: Option<(usize, Receiver<Views>)>,
    preview: Option<(usize, Views)>,
    active: usize,
    query: String,
    update: bool,
    partial: bool,
    snapshots: bool,
    problems: bool,
    model: bool,
    error: Option<String>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

enum Source {
    Starter,
    Files(engine::ObjectReader, Files),
}

#[derive(Clone)]
struct Files {
    paths: Vec<PathBuf>,
    scale: u32,
    role: Option<&'static str>,
    sizes: [(bool, f64); 3],
}

impl Files {
    fn settings(&self) -> Value {
        let mut settings = json!({"scale":self.scale});
        if let Some(role) = self.role {
            settings["role"] = json!(role);
        }
        for (k, (use_size, mm)) in ["A", "B", "ZZYZX"].into_iter().zip(self.sizes) {
            if use_size {
                settings["sizes_mm"][k] = json!(mm);
            }
        }
        settings
    }

    fn controls(&mut self, ui: &mut Ui) {
        let scripts = self.paths.iter().filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("gdl"))).count();
        let external = scripts > 0
            || self.paths.iter().any(|p| {
                p.extension().is_none_or(|s| ["xml", "lcf", "gsm", "libpack", "pln", "hsf"].iter().any(|ext| s.eq_ignore_ascii_case(ext)))
            });
        if !external {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Scale"));
            ui.add(egui::DragValue::new(&mut self.scale).range(1..=100_000).prefix("1:"));
            if scripts == 1 {
                ui.label("GDL");
                ui.selectable_value(&mut self.role, None, t("Automatic"));
                ui.selectable_value(&mut self.role, Some("2d"), t("Plan"));
                ui.selectable_value(&mut self.role, Some("3d"), "3D");
                for (key, (enable, mm)) in ["A", "B", "ZZYZX"].into_iter().zip(&mut self.sizes) {
                    ui.checkbox(enable, key);
                    if *enable {
                        ui.add(egui::DragValue::new(mm).range(0.01..=1_000_000.).suffix(" mm"));
                    }
                }
            }
        });
    }
}

/// List and index references from the views actually retained by the
/// translator. The source may have many more fields than a usable part.
fn view_notes(features: &Value, notes: &mut Vec<String>, search: &mut String) {
    let usage = &features["parameters"]["usage"];
    let mut info = Vec::new();
    if features["initial"]["pieces"] == 0 && features["model"]["forms"].as_u64().unwrap_or_default() > 0 {
        info.push(format!("3D · {} · {}", t("Preview"), t("Missing")));
    }
    if features["initial"]["marks"] == 0 && features["plan"]["symbols"].as_u64().unwrap_or_default() > 0 {
        info.push(format!("{} · {} · {}", t("Plan"), t("Preview"), t("Missing")));
    }
    for (view, label) in [("plan", t("Plan")), ("model", "3D")] {
        if features[view]["interrupted"] == true {
            info.push(format!("{label} · {}", t("Partial transfer")));
        }
        if let Some(fields) = usage[view].as_array().filter(|v| !v.is_empty()) {
            let names = fields.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            search.push(' ');
            search.push_str(&names.to_lowercase());
            info.push(format!("{label} · {} · {names}", t("Editable")));
        }
    }
    for (key, label) in [(&usage["unlinked"], t("Parameters")), (&features["plan"]["omitted"], t("Plan"))] {
        if let Some(n) = key.as_u64().filter(|n| *n > 0) {
            info.push(format!("{label} · {} {n}", t("Excluded")));
        }
    }
    // Keep the summary and the measured host dimensions above the raw diagnostics.
    notes.splice(0..0, info);
}

impl Panel {
    /// One calculation in flight per panel and one cached result. Changing
    /// selection while it runs skips intermediate requests. Closing the
    /// panel drops the receiver, so stale results cannot reach a new scan.
    fn update_preview(&mut self, model: &Arc<Model>, ctx: &Context) {
        if let Some((index, rx)) = &self.pending {
            let result = match rx.try_recv() {
                Ok(views) => views,
                Err(TryRecvError::Disconnected) => Err(t("Library scan interrupted").to_owned()),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(32));
                    return;
                }
            };
            if *index == self.active {
                self.preview = Some((*index, result));
            }
            self.pending = None;
        }
        if self.preview.as_ref().is_some_and(|(index, _)| *index == self.active) {
            return;
        }
        let Some(def) = self.rows.get(self.active).and_then(|row| row.definition.as_ref()) else { return };
        let (def, model, materials) = (Arc::clone(def), Arc::clone(model), Arc::clone(&self.materials));
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let task = std::thread::Builder::new().name("object-preview".into()).spawn(move || {
            // Validate against the same model and package as the scan. Do
            // not retain a second decoded copy of every object in memory.
            let result = openarchistudio_core::files::check_object(&model, &def, &materials).and_then(|f| {
                let Some(variant) = f.types.keys().next() else { return Ok((vec![], vec![])) };
                let values = f.values(variant, &BTreeMap::new())?;
                Ok((f.pieces(&values)?, f.marks(&values)?))
            });
            if tx.send(result).is_ok() {
                wake.request_repaint();
            }
        });
        match task {
            Ok(_) => self.pending = Some((self.active, rx)),
            Err(e) => self.preview = Some((self.active, Err(e.to_string()))),
        }
    }
}

/// Show measured values for each placement group before any preview
/// assumptions. The same definition may be used on several walls.
fn opening_notes(entry: &Value) -> Vec<String> {
    let Some(groups) = entry["opening"]["profiles"].as_array() else { return Vec::new() };
    let mut notes = Vec::new();
    for host in groups.iter().take(16) {
        let kind = if host["kind"] == "window" { t("Window") } else { t("Door") };
        let mut parts = vec![format!("PLN · {kind} × {}", host["placements"])];
        if let (Some(w), Some(h)) = (host["width_mm"].as_f64(), host["height_mm"].as_f64()) {
            parts.push(format!("{w} × {h} {}", t("mm")));
        }
        for (field, label) in [("wall_thickness_mm", t("Wall")), ("sill_mm", t("Sill Height"))] {
            if let Some(mm) = host[field].as_f64() {
                parts.push(format!("{label} {mm} {}", t("mm")));
            }
        }
        notes.push(parts.join(" · "));
    }
    if groups.len() > 16 {
        notes.push(format!("+ {}", groups.len() - 16));
    }
    notes
}

fn prepare(source: Source, m: &Model, cancel: &AtomicBool) -> Reply {
    let mut report = match source {
        Source::Starter => openarchistudio_core::files::starter_collection(m)?,
        Source::Files(reader, files) => {
            openarchistudio_core::pln::source_report(reader, &files.paths, &files.settings(), &|| cancel.load(Ordering::Relaxed))?
        }
    };
    let materials = report.get_mut("materials").map(Value::take).unwrap_or_default();
    let entries = report["entries"].as_array_mut().ok_or("missing library entries")?;
    let mut rows = Vec::new();
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let path = entry["path"].as_str().unwrap_or_default().to_owned();
        let mut label = entry["name"].as_str().or_else(|| path.rsplit('/').next()).unwrap_or_default().to_owned();
        let validation = entry.get("definition").is_some().then(|| openarchistudio_core::files::check_library_entry(m, entry, &materials));
        let mut status = entry["status"].as_str().unwrap_or_default().to_owned();
        let mut notes: Vec<String> =
            entry["issues"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect();
        let mut issue = !notes.is_empty() || matches!(status.as_str(), "partial" | "static" | "unsupported");
        let mut header = opening_notes(entry);
        let mut definition = entry.get_mut("definition").map(Value::take);
        if definition.is_some()
            && let Some(feat) = entry.get("features").filter(|v| v.is_object())
        {
            header.insert(
                0,
                format!(
                    "{} · {}     {} · {}     3D · {}",
                    t("Parameters"),
                    feat["parameters"]["editable"],
                    t("Plan"),
                    feat["initial"].get("marks").unwrap_or(&feat["plan"]["symbols"]),
                    feat["initial"].get("pieces").unwrap_or(&feat["model"]["forms"])
                ),
            );
        }
        let placements = entry["placements"].as_u64().unwrap_or_default();
        if placements > 0 {
            notes.push(format!("PLN · {placements} {}", t(msg!("Linked objects"))));
        }
        let mut exists = false;
        if let Some(validation) = validation {
            let checked = (|| -> Result<(), String> {
                let f = validation?;
                let key = m
                    .objects
                    .iter()
                    .find(|(_, old)| !f.library_id.is_empty() && f.library_id == old.library_id)
                    .map(|(key, _)| key.as_str())
                    .unwrap_or(&label);
                if let Some(old) = m.objects.get(key) {
                    if old.library_id != f.library_id {
                        return Err(format!("Name conflict: {key}"));
                    }
                    exists = true;
                    let count = m.elements.values().filter(|e| e.object_ref().is_some_and(|(k, _)| k == key)).count();
                    if old.same_object_content(&f) {
                        notes.push(t(msg!("The same revision is already installed")).into());
                    } else {
                        issue = true;
                        for v in f.types.keys().filter(|v| !old.types.contains_key(*v)) {
                            notes.push(format!("+ {} · {v}", t(msg!("Variant"))));
                        }
                        for v in old.types.keys().filter(|v| !f.types.contains_key(*v)) {
                            notes.push(format!("{} · {v}", t(msg!("Project variant retained"))));
                        }
                    }
                    notes.push(format!("{} → {} · {count} {}", old.types.len(), f.types.len(), t(msg!("Linked objects"))));
                }
                label = f.display_name(&label, crate::lang::get().code()).to_owned();
                Ok(())
            })();
            if let Err(e) = checked {
                notes.push(e);
                issue = true;
                status = "unsupported".to_owned();
                definition = None;
            }
        }
        let mut search = format!("{label} {path} {}", entry["name"]).to_lowercase();
        if definition.is_some() {
            view_notes(&entry["features"], &mut notes, &mut search);
        }
        notes.splice(0..0, header);
        let definition = definition.map(Arc::new);
        rows.push(Row { label, path, search, status, notes, issue, placements, definition, exists, selected: false });
    }
    rows.sort_by_key(|r| {
        (
            match r.status.as_str() {
                "converted" => 0,
                "partial" => 1,
                "static" => 2,
                "unsupported" => 3,
                _ => 3,
            },
            std::cmp::Reverse(r.placements),
        )
    });
    Ok((rows, materials))
}

/// Count source instances after model validation, independently of any
/// matching definitions already placed in the destination project.
fn placement_summary(rows: &[Row]) -> String {
    let total: u64 = rows.iter().map(|r| r.placements).sum();
    if total == 0 {
        return String::new();
    }
    let mut parts = vec![format!("PLN · {total}")];
    for (status, title) in [
        ("converted", msg!("Ready to import")),
        ("partial", msg!("Partial transfer")),
        ("static", msg!("Static geometry")),
        ("unsupported", msg!("Requires review")),
    ] {
        let count: u64 = rows.iter().filter(|r| r.status == status).map(|r| r.placements).sum();
        if count > 0 {
            parts.push(format!("{} · {count} ({:.1}%)", t(title), 100. * count as f64 / total as f64));
        }
    }
    parts.join("     ")
}

impl BimApp {
    pub(super) fn choose_library(&mut self, ctx: &Context, folder: bool) {
        let dialog = rfd::AsyncFileDialog::new().set_title(t(msg!("Import Object Library")));
        if folder {
            self.ask_folder(ctx, dialog, |app, path| app.read_library(vec![path]));
        } else {
            self.ask_files(
                ctx,
                dialog.add_filter(t(msg!("Object Library")), &["oaslib", "oas", "pln", "gsm", "lcf", "libpack", "xml", "gdl", "bimf"]),
                |app, paths| app.read_library(paths),
            );
        }
    }

    pub(super) fn export_library(&mut self, ctx: &Context, key: &str) {
        use openarchistudio_core::files;
        let name = key.to_owned();
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(t(msg!("Export Objects")))
            .add_filter(t(msg!("Object Library")), &[files::PACKAGE])
            .set_file_name(files::file_name(&name, files::PACKAGE));
        self.ask_file(ctx, dialog, true, move |app, path| match app.exec("object_export", &json!({"objects":[name],"path":path})) {
            Ok(_) => app.status = Status { text: path.display().to_string(), error: false },
            Err(text) => app.status = Status { text, error: true },
        });
    }

    fn read_library(&mut self, paths: Vec<PathBuf>) {
        let Some(reader) = self.session.object_reader else { return };
        if !paths.is_empty() {
            self.preview_library(Source::Files(
                reader,
                Files { paths, scale: 100, role: None, sizes: [(false, 1000.), (false, 600.), (false, 800.)] },
            ));
        }
    }

    pub(super) fn starter_library(&mut self) {
        self.preview_library(Source::Starter);
    }

    fn preview_library(&mut self, source: Source) {
        if self.ac.objects.dialog.is_none() {
            return;
        }
        let mut panel = Panel::default();
        if let Source::Files(_, files) = &source {
            panel.evaluated = files.settings();
            panel.files = Some(files.clone());
        }
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::clone(&panel.cancelled);
        let model = Arc::clone(&self.session.model);
        match std::thread::Builder::new().name("object-library".into()).spawn(move || {
            let answer = prepare(source, &model, &cancel);
            let _ = sender.send(answer);
        }) {
            Ok(_) => panel.result = Some(receiver),
            Err(e) => panel.error = Some(e.to_string()),
        }
        self.ac.objects.import = Some(panel);
    }

    pub(super) fn library_import(&mut self, ctx: &Context, mut panel: Panel) {
        if self.ac.objects.dialog.is_none() {
            return;
        }
        if let Some(result) = panel.result.as_ref() {
            let reply = match result.try_recv() {
                Ok(reply) => Some(reply),
                Err(TryRecvError::Disconnected) => Some(Err(t(msg!("Library scan interrupted")).to_owned())),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(60));
                    None
                }
            };
            if let Some(reply) = reply {
                panel.result = None;
                match reply {
                    Ok((mut rows, materials)) => {
                        panel.materials = Arc::new(materials);
                        let before = rows.len();
                        rows.retain(|r| r.status != "dependency");
                        panel.dependencies = before - rows.len();
                        panel.coverage = placement_summary(&rows);
                        panel.rows = rows;
                        if panel.rows.len() == 1 && panel.rows[0].selectable(false, false, false) {
                            panel.rows[0].selected = true;
                        }
                    }
                    Err(e) => panel.error = Some(e),
                }
            }
        }
        let mut close = false;
        let mut apply = false;
        let mut refresh = false;
        let mut stale = false;
        let r = popup::Modal::new(UiId::new("library-import"), t(msg!("Import Object Library"))).width(855.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                if panel.result.is_none()
                    && let Some(files) = &mut panel.files
                {
                    files.controls(ui);
                    stale = files.settings() != panel.evaluated;
                }
                if panel.result.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t(msg!("Reading objects and dependencies…")));
                    });
                } else if !panel.rows.is_empty() {
                    let total = panel.rows.len();
                    let ready = panel.rows.iter().filter(|r| r.status == "converted").count();
                    let partial = panel.rows.iter().filter(|r| r.status == "partial").count();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("{} · {total}", t(msg!("Object Library"))));
                        ui.label(format!("{} · {ready}", t(msg!("Ready to import"))));
                        ui.label(format!("{} · {partial}", t(msg!("Partial transfer"))));
                        let snapshots = panel.rows.iter().filter(|r| r.status == "static").count();
                        if snapshots > 0 {
                            ui.checkbox(&mut panel.snapshots, format!("{} · {snapshots}", t(msg!("Static geometry"))))
                                .on_hover_text(t(msg!("Import fixed geometry at the default dimensions")));
                        }
                    });
                    if !panel.coverage.is_empty() {
                        ui.label(&panel.coverage);
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        controls::search(ui, &mut panel.query, msg!("Search library"), 253.);
                        ui.checkbox(&mut panel.problems, t(msg!("Show issues only")));
                        ui.checkbox(&mut panel.partial, t(msg!("Allow partial transfer")));
                        ui.checkbox(&mut panel.update, t(msg!("Update existing objects")));
                    });
                    let query = panel.query.trim().to_lowercase();
                    let shown = panel
                        .rows
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| (!panel.problems || r.issue) && r.search.contains(&query))
                        .map(|(i, _)| i)
                        .collect::<Vec<_>>();
                    if !shown.contains(&panel.active) {
                        panel.active = shown.first().copied().unwrap_or(usize::MAX)
                    }
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(448.);
                            ui.horizontal(|ui| {
                                if ui.button(t(msg!("Select All"))).clicked() {
                                    for &i in &shown {
                                        let row = &mut panel.rows[i];
                                        row.selected = row.selectable(panel.partial, panel.snapshots, panel.update);
                                    }
                                }
                                if ui.button(t(msg!("Clear selection"))).clicked() {
                                    for row in &mut panel.rows {
                                        row.selected = false;
                                    }
                                }
                                ui.weak(shown.len().to_string());
                            });
                            controls::well().show(ui, |ui| {
                                ScrollArea::vertical().id_salt("library-results").max_height(380.).auto_shrink([false, false]).show_rows(
                                    ui,
                                    23.,
                                    shown.len(),
                                    |ui, range| {
                                        for &i in &shown[range] {
                                            let row = &mut panel.rows[i];
                                            ui.push_id(i, |ui| {
                                                ui.horizontal(|ui| {
                                                    let enabled = row.selectable(panel.partial, panel.snapshots, panel.update);
                                                    if !enabled {
                                                        row.selected = false
                                                    }
                                                    if ui.add_enabled(enabled, egui::Checkbox::without_text(&mut row.selected)).changed() {
                                                        panel.active = i;
                                                    }
                                                    if ui
                                                        .add_sized(
                                                            [240., 22.],
                                                            egui::Button::selectable(panel.active == i, &row.label).truncate(),
                                                        )
                                                        .on_hover_text(&row.path)
                                                        .clicked()
                                                    {
                                                        panel.active = i;
                                                    }
                                                    ui.add(egui::Label::new(row.badge()).truncate());
                                                })
                                            });
                                        }
                                    },
                                );
                            });
                        });
                        controls::divider(ui, 409.);
                        panel.update_preview(&self.session.model, ctx);
                        ui.vertical(|ui| {
                            ui.set_width(355.);
                            if let Some(row) = panel.rows.get(panel.active) {
                                ui.strong(&row.label);
                                ui.add(egui::Label::new(&row.path).truncate()).on_hover_text(&row.path);
                                let views = panel.preview.as_ref().filter(|(index, _)| *index == panel.active).map(|(_, data)| data);
                                if let Some(Ok((pieces, marks))) = views {
                                    let mut show_model = panel.model && !pieces.is_empty();
                                    ui.horizontal(|ui| {
                                        let label = if marks.is_empty() && !pieces.is_empty() { t("Projection") } else { t("Plan") };
                                        if ui.selectable_value(&mut show_model, false, label).clicked() {
                                            panel.model = false;
                                        }
                                        if ui.add_enabled(!pieces.is_empty(), egui::Button::selectable(show_model, "3D")).clicked() {
                                            panel.model = true;
                                            show_model = true;
                                        }
                                    });
                                    preview(
                                        ui,
                                        &self.session.model,
                                        &Preview {
                                            swings: vec![],
                                            front: false,
                                            model: show_model,
                                            hand: false,
                                            mirror: false,
                                            angle: 0.,
                                            appearance: Appearance::default(),
                                        },
                                        pieces,
                                        marks,
                                        183.,
                                        None,
                                    );
                                } else if let Some(Err(e)) = views {
                                    ui.colored_label(pal().error, e);
                                } else if row.definition.is_some() {
                                    ui.allocate_ui(vec2(ui.available_width(), 207.), |ui| {
                                        ui.centered_and_justified(|ui| ui.spinner());
                                    });
                                }
                                ui.strong(row.badge());
                                if row.exists {
                                    ui.label(t(msg!("Already in project")));
                                }
                                ScrollArea::vertical().id_salt(("import-notes", panel.active)).max_height(116.).show(ui, |ui| {
                                    for note in &row.notes {
                                        ui.label(note);
                                    }
                                });
                            }
                        });
                    });
                } else if panel.error.is_none() {
                    ui.label(t(msg!("No library objects found")));
                }
                if panel.dependencies > 0 {
                    ui.weak(format!("{} · {}", t(msg!("Library dependency")), panel.dependencies));
                }
                if let Some(error) = &panel.error {
                    ui.colored_label(pal().error, error);
                }
            });
            popup::footer(ui, |ui| {
                let count = panel.rows.iter().filter(|r| r.selected && r.selectable(panel.partial, panel.snapshots, panel.update)).count();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if stale {
                        refresh = ui.button(t("Refresh")).clicked();
                    } else {
                        apply = ui.add_enabled(count > 0, egui::Button::new(format!("{} · {count}", t(msg!("Import"))))).clicked();
                    }
                    close = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if close || r.should_close() {
            return;
        }
        if refresh
            && let Some(files) = panel.files.take()
            && let Some(reader) = self.session.object_reader
        {
            self.preview_library(Source::Files(reader, files));
            return;
        }
        if apply {
            let selected: Vec<_> = panel
                .rows
                .iter()
                .filter(|r| r.selected && r.selectable(panel.partial, panel.snapshots, panel.update))
                .filter_map(|r| r.definition.as_deref())
                .collect();
            match self.exec("object_load", &json!({"objects":selected,"update":panel.update,"materials":panel.materials.as_ref()})) {
                Ok(result) => {
                    if let Some(d) = self.ac.objects.dialog.as_mut() {
                        d.thumbnails.clear();
                        d.impact = None;
                        if let Some(name) = result["loaded"][0].as_str()
                            && let Some(f) = self.session.model.objects.get(name)
                            && let Some(ty) = f.types.keys().next()
                            && d.ids.is_empty()
                            && match d.category {
                                "door" => f.category == Category::Door,
                                "window" => f.category == Category::Window,
                                _ => !f.category.hosted() && !f.is_paper(),
                            }
                        {
                            d.search.clear();
                            d.folder = None;
                            pick_entry(d, name, ty);
                        }
                    }
                    return;
                }
                Err(e) => panel.error = Some(e),
            }
        }
        self.ac.objects.import = Some(panel);
    }
}

/// A location from a CAD process is a suggestion, never a request to read it.
pub(super) struct Sources {
    discover: engine::ObjectSources,
    result: Option<Receiver<Result<Value, String>>>,
    rows: Vec<(String, PathBuf, bool)>,
    port: u16,
    project: Option<PathBuf>,
    note: String,
}

impl Sources {
    pub(super) fn new(discover: engine::ObjectSources) -> Self {
        let mut panel = Self { discover, result: None, rows: Vec::new(), port: 19723, project: None, note: String::new() };
        panel.start(None);
        panel
    }

    fn start(&mut self, port: Option<u16>) {
        let discover = self.discover;
        self.note.clear();
        self.rows.clear();
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new().name("library-locations".into()).spawn(move || {
            let _ = sender.send(discover(port));
        }) {
            Ok(_) => self.result = Some(receiver),
            Err(e) => self.note = e.to_string(),
        }
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.result else { return };
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Disconnected) => Err(t(msg!("Library scan interrupted")).into()),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
        };
        self.result = None;
        match answer {
            Ok(data) => {
                for row in data["libraries"].as_array().into_iter().flatten() {
                    let Some(path) = row["path"].as_str() else { continue };
                    let name = row["name"].as_str().unwrap_or_default();
                    let label = row["installation"].as_str().map_or_else(|| name.into(), |v| format!("{v} · {name}"));
                    self.rows.push((label, path.into(), false));
                }
                if let Some(v) = data["product"]["version"].as_u64() {
                    self.note = format!("Archicad {v} · {}", data["product"]["languageCode"].as_str().unwrap_or_default())
                }
                if self.rows.is_empty() {
                    self.note = t(msg!("No libraries found. Choose files or a folder.")).into()
                }
            }
            Err(e) => self.note = e,
        }
    }
}

impl BimApp {
    pub(super) fn source_list(&mut self, ctx: &Context, mut panel: Sources) {
        if self.ac.objects.dialog.is_none() {
            return;
        }
        panel.poll(ctx);
        let mut close = false;
        let mut open = false;
        let r = popup::Modal::new(UiId::new("source-picker"), t(msg!("Find Libraries"))).width(670.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.add_enabled_ui(panel.result.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        if ui.button(t(msg!("Installed libraries"))).clicked() {
                            panel.start(None)
                        }
                        ui.separator();
                        ui.label(t(msg!("Local port")));
                        ui.add(egui::DragValue::new(&mut panel.port).range(19723..=19743));
                        if ui.button(t(msg!("Running Archicad"))).on_hover_text("Tapir · GetLibraries").clicked() {
                            panel.start(Some(panel.port))
                        }
                    });
                });
                if panel.result.is_some() {
                    ui.spinner();
                }
                if !panel.note.is_empty() {
                    ui.label(&panel.note);
                }
                ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                    for (name, path, selected) in &mut panel.rows {
                        ui.checkbox(selected, name.as_str());
                        ui.add(egui::Label::new(path.display().to_string()).truncate()).on_hover_text(path.display().to_string());
                        ui.separator();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(t(msg!("Filter by PLN…"))).clicked() {
                        self.ask_file(ctx, rfd::AsyncFileDialog::new().add_filter("PLN", &["pln"]), false, |app, path| {
                            if let Some(panel) = app.ac.objects.sources.as_mut() {
                                panel.project = Some(path);
                            }
                        });
                    }
                    if let Some(p) = &panel.project {
                        ui.label(p.file_name().unwrap_or_default().to_string_lossy());
                        if ui.small_button("×").clicked() {
                            panel.project = None;
                        }
                    }
                });
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    open = ui.add_enabled(panel.rows.iter().any(|r| r.2), egui::Button::new(t(msg!("Preview")))).clicked();
                    close = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if close || r.should_close() {
            return;
        }
        if open {
            let paths = panel.rows.into_iter().filter_map(|(_, p, selected)| selected.then_some(p)).chain(panel.project).collect();
            self.read_library(paths);
        } else {
            self.ac.objects.sources = Some(panel)
        }
    }
}
