//! The object window's dimensions in the app (slice 7): the tools (Aligned, Radial, Diameter and Angular Dimension, Align), what a click does
//! with them and with the padlocks and EQ toggle of a dimension selected, the label, Create Parameter and the question "Constraints are not
//! satisfied". The picking and the changes are `object::dims`'s; this reaches the document shown and says what was refused in the strip.

use openarchistudio_core::geom::P2;
use openarchistudio_core::object::{DimKind, DimRef, ObjectDimension};
use rune::TextEdit;

use crate::app::App;
use crate::lang::t;
use crate::object::dims::geom::{Clicked, clicked, lock_rect, v};
use crate::object::dims::{AlignLock, Creating, Shown, Tool, pick};
use crate::object::select::{How, Picked, Pt};

/// What a click on the view asked of the dimensions, worked out with the view read and done once it is let go.
enum Act {
    /// Not the dimensions' click.
    Nothing,
    Say(String),
    /// The tool's references so far, and the dimension they made (the click placed it).
    Dimension(Vec<DimRef>, Option<ObjectDimension>),
    AlignFirst(DimRef),
    Align(AlignLock),
    Hit(Clicked, Vec<f64>),
}

impl App {
    /// Whether a plan or an elevation of the document shown is the view, which the dimension tools work in.
    fn object_editing_2d(&self) -> bool {
        self.objects.active_doc().is_some_and(|d| !d.scene.on && !d.sketching())
    }

    /// Aligned Dimension (DI), Radial, Diameter or Angular Dimension (`kind`): the tool in a plan or an elevation; the selection goes.
    pub fn object_dimension_tool(&mut self, kind: DimKind) -> bool {
        self.object_take_tool(Tool::Dimension(kind))
    }

    /// Align (AL): the tool, as Aligned Dimension's.
    pub fn object_align_tool(&mut self) -> bool {
        self.object_take_tool(Tool::Align)
    }

    fn object_take_tool(&mut self, tool: Tool) -> bool {
        if !self.object_editing_2d() {
            return false;
        }
        let Some(doc) = self.objects.active_doc_mut() else { return false };
        doc.tool_down();
        doc.dims.drop_tools();
        doc.selection.clear();
        doc.dims.tool = Some(tool);
        self.object_refresh();
        true
    }

    /// Every dimension tool put down, and Align's padlock given up. False when none was in hand.
    pub fn object_drop_dims(&mut self) -> bool {
        let Some(doc) = self.objects.active_doc_mut() else { return false };
        let held = doc.dims.tool.is_some() || doc.dims.align_lock.is_some() || !doc.dims.picked.is_empty();
        doc.dims.drop_tools();
        if held {
            self.object_refresh();
        }
        held
    }

    /// Brings what the view shown carries of the dimensions (and of the handles) up to date: true when it changed. Each frame, and after a
    /// change.
    pub fn object_refresh(&mut self) -> bool {
        let Some(doc) = self.objects.active_doc_mut() else { return false };
        let dims = Shown::refresh(doc);
        dims | crate::object::handles::Shown::refresh(doc)
    }

    fn object_say(&mut self, said: Option<String>) {
        if let Some(why) = said {
            self.message = Some(why);
        }
    }

    /// What a click at `at` on the dimensions does, read from the view as it is.
    fn dims_act(&self, at: Pt) -> Act {
        let Some(doc) = self.objects.active_doc() else { return Act::Nothing };
        let (Some(made), Some(drawn)) = (doc.views.current().filter(|_| !doc.scene.on), doc.object_definition()) else {
            return Act::Nothing;
        };
        let p = v(at.0, at.1);
        let screen = |q: P2| {
            let (x, y) = made.lines.view.px(q);
            v(x, y)
        };
        let (which, object, values, st) = (made.which, &made.object, &made.values, &made.staged);
        let shown = &doc.dims.shown;
        // Align's padlock, waiting: it locks what was aligned, whatever tool is in hand.
        if shown.offer_at().is_some_and(|o| lock_rect(o).contains(p)) {
            return Act::Hit(Clicked::AlignLock, Vec::new());
        }
        let q = made.lines.view.mm(at);
        let Some(tool) = doc.dims.tool else {
            let hit = clicked(&shown.marks, &drawn.dimensions, doc.selected_dimension(), shown.offer_at(), &shown.locks, p, &screen);
            return match hit {
                Some(Clicked::Lock(g, i)) => {
                    let lengths = shown.marks.iter().find(|m| drawn.dimensions.get(m.index).is_some_and(|d| d.guid == g));
                    Act::Hit(Clicked::Lock(g, i), lengths.map(|m| m.lengths.clone()).unwrap_or_default())
                }
                Some(hit) => Act::Hit(hit, Vec::new()),
                None => Act::Nothing,
            };
        };
        let plane = made.scene().planes_under(at).first().copied();
        match tool {
            // Pivot's click is `handles.rs`'s.
            Tool::Pivot(_) => Act::Nothing,
            Tool::Dimension(kind) => {
                let under = pick::pick_reference(object, values, st, which, kind, plane, p, &screen);
                let mut refs = doc.dims.picked.clone();
                match pick::dimension_click(object, values, st, which, kind, &mut refs, under, q) {
                    Ok(placed) => Act::Dimension(refs, placed),
                    Err(e) => Act::Say(e),
                }
            }
            Tool::Align => match (pick::reference_at(object, values, st, which, plane, p, &screen), doc.dims.picked.first().copied()) {
                (Some(r), None) => Act::AlignFirst(r),
                (Some(r), Some(a)) if r != a => Act::Align(AlignLock { reference: a, target: r, at: st.from_view(which, q), which }),
                (Some(_), Some(_)) => Act::Say(t("That is the reference: pick what moves onto it.").to_string()),
                // Over a form but on none of its faces: say what of a form Align takes.
                (None, _) => {
                    let form = openarchistudio_core::object::views::form_at(object, values, st, which, q).and_then(|i| object.forms.get(i));
                    Act::Say(
                        match form {
                            Some(f) if !f.mesh.is_empty() => t(
                                "A form made of a mesh has no faces Align can take: pick a reference plane, an extrusion's end or a line of a form.",
                            ),
                            Some(_) => t("Align takes a form's straight edge, a side the view sees edge on, or its end: click on its outline."),
                            None => t("Pick a reference plane, an extrusion's end or a line of a form."),
                        }
                        .to_string(),
                    )
                }
            },
        }
    }

    /// Whether the dimensions take a click at `at` (see `object_dims_click`). Its press must then select nothing: a press that selects what
    /// lies under it lets the dimension go, and its padlock and EQ toggle are gone when the button comes up.
    pub(super) fn object_dims_takes(&self, at: Pt) -> bool {
        at.0.is_finite() && at.1.is_finite() && !matches!(self.dims_act(at), Act::Nothing)
    }

    /// A click at `at` in the plan or elevation shown: what the dimensions take (a dimension tool's pick, Align's, a padlock, the EQ toggle,
    /// a dimension to select) is done. False when the click is none of theirs, which the view picks as usual.
    pub fn object_dims_click(&mut self, at: Pt, how: How) -> bool {
        if !(at.0.is_finite() && at.1.is_finite()) {
            return false;
        }
        let act = self.dims_act(at);
        let Some(doc) = self.objects.active_doc_mut() else { return false };
        let said = match act {
            Act::Nothing => return false,
            Act::Say(why) => Some(why),
            Act::AlignFirst(r) => {
                doc.dims.picked = vec![r];
                None
            }
            Act::Dimension(refs, placed) => {
                doc.dims.picked = refs;
                placed.and_then(|d| doc.add_dimension(d).err().map(|r| r.text()))
            }
            Act::Align(a) => {
                doc.dims.picked.clear();
                doc.align_or_ask(a)
            }
            Act::Hit(hit, lengths) => match hit {
                Clicked::Select(g) => {
                    doc.selection.apply(&[Picked::Dimension(g)], how);
                    None
                }
                Clicked::Lock(g, i) => doc.toggle_lock(g, i, lengths.get(i).copied().unwrap_or(0.0)).err(),
                Clicked::Equal(g) => doc.toggle_equal(g).err(),
                Clicked::Unlock(g) => doc.edit(serde_json::json!({"delete_dimension": [g]})).err(),
                Clicked::AlignLock => match doc.dims.align_lock.take() {
                    Some(a) => doc.lock_alignment(a).err(),
                    None => None,
                },
            },
        };
        self.object_say(said);
        self.object_refresh();
        true
    }

    /// The selected dimension's label set (`None`: taken off).
    pub fn object_set_label(&mut self, label: Option<String>) {
        let Some(doc) = self.objects.active_doc_mut() else { return };
        let Some(g) = doc.selected_dimension() else { return };
        let said = doc.set_label(g, label).err();
        self.object_say(said);
        self.object_refresh();
    }

    /// Create Parameter for the selected dimension's label: its dialog.
    pub fn object_create_open(&mut self) {
        let Some(doc) = self.objects.active_doc_mut() else { return };
        let Some(dim) = doc.selected_dimension() else { return };
        let mut name = TextEdit::new("");
        name.focused = true;
        doc.dims.creating = Some(Creating { dim, name, instance: false, reporting: false, error: None });
    }

    /// The box of the Create Parameter dialog's name (a scratch one while the dialog is not open).
    pub fn object_create_edit(&mut self) -> &mut TextEdit {
        match self.objects.active_doc_mut() {
            Some(doc) => match doc.dims.creating.as_mut() {
                Some(c) => &mut c.name,
                None => &mut doc.dims.scratch,
            },
            None => &mut self.dialogs.scratch,
        }
    }

    /// Type or Instance, Reporting Parameter, in the Create Parameter dialog.
    pub fn object_create_kind(&mut self, instance: bool) {
        if let Some(c) = self.objects.active_doc_mut().and_then(|d| d.dims.creating.as_mut()) {
            c.instance = instance;
        }
    }

    pub fn object_create_reporting(&mut self) {
        if let Some(c) = self.objects.active_doc_mut().and_then(|d| d.dims.creating.as_mut()) {
            c.reporting = !c.reporting;
        }
    }

    /// OK: the parameter made and given to the dimension as its label; refused, the dialog stays saying why.
    pub fn object_create_ok(&mut self) {
        let Some(doc) = self.objects.active_doc_mut() else { return };
        let Some(c) = doc.dims.creating.take() else { return };
        if let Err(why) = doc.create_label(c.dim, &c.name.text, c.instance, c.reporting) {
            doc.dims.creating = Some(Creating { error: Some(why), ..c });
        }
        self.object_refresh();
    }

    pub fn object_create_cancel(&mut self) {
        if let Some(doc) = self.objects.active_doc_mut() {
            doc.dims.creating = None;
        }
    }

    /// "Constraints are not satisfied" answered: Remove Constraints (`remove`) or Cancel.
    pub fn object_answer_unsatisfied(&mut self, remove: bool) {
        let Some(doc) = self.objects.active_doc_mut() else { return };
        let said = doc.answer_unsatisfied(remove);
        self.object_say(said);
        self.object_refresh();
    }

    /// Plane `g` dragged to `to` along its normal (what a Modify drag does), through its constraints: refused, the words in the strip or the
    /// question asked.
    pub fn object_drag_plane(&mut self, g: openarchistudio_core::ids::Guid, to: f64) {
        let Some(doc) = self.objects.active_doc_mut() else { return };
        let said = doc.drag_plane_or_ask(g, to);
        self.object_say(said);
        self.object_refresh();
    }
}

#[cfg(test)]
mod tests;
