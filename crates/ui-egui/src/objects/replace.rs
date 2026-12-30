//! Batch replacement from selection settings. Preview the actual transaction
//! against a snapshot, then send one command through the normal editor path.
use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

struct Review {
    sources: BTreeMap<String, usize>,
    transferred: BTreeSet<String>,
    missing: BTreeMap<String, usize>,
}

pub(super) struct Panel {
    snapshot: Arc<Model>,
    ids: Vec<Id>,
    category: Category,
    object: String,
    variant: String,
    search: String,
    pending: Option<Receiver<Result<Review, String>>>,
    review: Option<Review>,
    accept_loss: bool,
    error: Option<String>,
}

impl Panel {
    pub(super) fn open(model: &Arc<Model>, ids: &[Id]) -> Option<Self> {
        if !(2..=10_000).contains(&ids.len()) {
            return None;
        }
        let selection = |id: Id| {
            let e = model.elements.get(id)?;
            match e {
                Element::Component(c) if c.adaptive.is_none() && c.host.is_none() => {}
                Element::Door(_) | Element::Window(_) => {}
                _ => return None,
            }
            let (key, variant) = e.object_ref()?;
            let f = model.objects.get(key)?;
            (!f.is_paper() && f.adaptive.is_none()).then_some((key, variant, f.category))
        };
        let (key, variant, category) = selection(ids[0])?;
        if !ids.iter().all(|id| selection(*id).is_some_and(|(_, _, cat)| cat == category)) {
            return None;
        }
        Some(Self {
            snapshot: Arc::clone(model),
            ids: ids.to_vec(),
            category,
            object: key.to_owned(),
            variant: variant.to_owned(),
            search: String::new(),
            pending: None,
            review: None,
            accept_loss: false,
            error: None,
        })
    }

    fn request(&self, allow_loss: bool) -> Value {
        json!({"ids":self.ids,"object":self.object,"variant":self.variant,"apply":true,"allow_loss":allow_loss})
    }

    fn start(&mut self, ctx: &Context) {
        let (tx, rx) = mpsc::channel();
        let model = Arc::clone(&self.snapshot);
        let args = self.request(true);
        let wake = ctx.clone();
        self.error = None;
        self.review = None;
        self.accept_loss = false;
        match std::thread::Builder::new().name("object-replacement".into()).spawn(move || {
            let mut scratch = Session::new();
            scratch.reset_shared(model, None);
            let result = scratch.execute("object_replace", &args).map(|report| {
                let mut sources = BTreeMap::new();
                let mut transferred = BTreeSet::new();
                let mut missing = BTreeMap::new();
                for row in report["changes"].as_array().into_iter().flatten() {
                    if let Some(name) = row["from"].as_str() {
                        *sources.entry(name.to_owned()).or_default() += 1;
                    }
                    if let Some(values) = row["edit"]["values"].as_object() {
                        transferred.extend(values.keys().cloned());
                    }
                    for field in row["unmapped"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        *missing.entry(field.to_owned()).or_default() += 1;
                    }
                }
                Review { sources, transferred, missing }
            });
            let _ = tx.send(result);
            wake.request_repaint();
        }) {
            Ok(_) => self.pending = Some(rx),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(Ok(review)) => self.review = Some(review),
            Ok(Err(e)) => self.error = Some(e),
            Err(TryRecvError::Disconnected) => self.error = Some(t("Library scan interrupted").to_owned()),
            Err(TryRecvError::Empty) => return,
        }
        self.pending = None;
    }

    fn destination(&mut self, ui: &mut Ui) {
        let objects = &self.snapshot.objects;
        let mut changed = false;
        ui.horizontal(|ui| {
            let object = crate::dropdown::sized(ui, t("Object"), 230.).selected_text(alias(&objects[&self.object], &self.object)).show_ui(
                ui,
                |ui| {
                    ui.add(TextEdit::singleline(&mut self.search).hint_text(t("Search")));
                    let query = self.search.trim().to_lowercase();
                    for (key, f) in objects.iter() {
                        if f.category != self.category || f.adaptive.is_some() || f.is_paper() || !f.matches_name(key, &query) {
                            continue;
                        }
                        let Some(first) = f.types.keys().next() else { continue };
                        if ui.selectable_label(key == &self.object, alias(f, key)).on_hover_text(key).clicked() && key != &self.object {
                            self.object.clone_from(key);
                            self.variant.clone_from(first);
                            changed = true;
                        }
                    }
                },
            );
            object.response.labelled_by(ui.label(t("Object")).id);
            let variant = crate::dropdown::sized(ui, t("Variant"), 176.).selected_text(&self.variant).show_ui(ui, |ui| {
                for name in objects[&self.object].types.keys() {
                    changed |= ui.selectable_value(&mut self.variant, name.clone(), name).changed();
                }
            });
            variant.response.labelled_by(ui.label(t("Variant")).id);
        });
        if changed {
            self.review = None;
            self.accept_loss = false;
            self.error = None;
        }
    }
}

impl BimApp {
    pub(super) fn replace_objects(&mut self, ctx: &Context, mut p: Panel) {
        p.poll();
        let current = Arc::ptr_eq(&p.snapshot, &self.session.model) && p.ids == self.selection;
        let (mut apply, mut cancel) = (false, false);
        let title = format!("{} · {}", t("Replace Objects"), p.ids.len());
        let modal = popup::Modal::new(UiId::new("replace-objects"), title).width(600.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.add_enabled_ui(current && p.pending.is_none(), |ui| p.destination(ui));
                ui.weak(t(msg!(
                    "Switching variants keeps individual overrides. Switching objects also transfers matching dimensions and materials."
                )));
                ui.separator();
                if !current {
                    ui.label(t(msg!("The selection changed. Open settings again.")));
                } else if let Some(review) = &p.review {
                    egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        for (key, count) in &review.sources {
                            ui.label(format!("{count} × {} → {}", alias(&p.snapshot.objects[key], key), p.variant));
                        }
                        if !review.transferred.is_empty() {
                            ui.strong(t(msg!("Transferred parameters")));
                            ui.label(review.transferred.iter().cloned().collect::<Vec<_>>().join(", "));
                        }
                        if !review.missing.is_empty() {
                            ui.strong(t(msg!("Parameters that will be lost")));
                            for (name, count) in &review.missing {
                                ui.label(format!("{name} × {count}"));
                            }
                        }
                    });
                    if !review.missing.is_empty() {
                        ui.checkbox(&mut p.accept_loss, t(msg!("Allow partial transfer")));
                    }
                } else if p.pending.is_some() {
                    ui.spinner();
                }
                if let Some(e) = &p.error {
                    ui.label(e);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add_enabled(current && p.pending.is_none(), egui::Button::new(t("Preview"))).clicked() {
                        p.start(ctx);
                    }
                    let ready = current && p.review.as_ref().is_some_and(|r| r.missing.is_empty() || p.accept_loss);
                    apply = ui.add_enabled(ready, egui::Button::new(t("Replace"))).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if cancel || modal.should_close() {
            return;
        }
        if apply {
            match self.exec("object_replace", &p.request(p.accept_loss)) {
                Ok(_) => return,
                Err(e) => p.error = Some(e),
            }
        }
        self.ac.objects.replacement = Some(p);
    }
}
