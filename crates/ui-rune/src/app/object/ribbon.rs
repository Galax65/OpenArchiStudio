//! The family window's ribbon on `App` (slice 4; the table is `object/ribbon.rs`, the buttons `ui/object/panel/tabs.rs`): the tab shown,
//! and what a button does. The ribbon is the window's one chrome, so every tool of slices 3 to 9 comes in at `family_tool`: its id is in
//! `ribbon::WIRED` and has an arm here, and the arm calls the method the older row's button called.

use openarchistudio_core::graphics::Detail;
use openarchistudio_core::object::DimKind;
use openarchistudio_core::object::forms::FormKind;

use crate::app::App;
use crate::lang::{t, tf};
use crate::object::adaptive::Draw;
use crate::object::ribbon::{Act, Tab};
use crate::object::scene::Asked;
use crate::object::tools::{Paste, create, modify};

/// The form a Create button of id `id` sketches (`void-` before it for the void kind).
fn form_of(id: &str) -> Option<FormKind> {
    Some(match id {
        "extrusion" => FormKind::Extrusion,
        "blend" => FormKind::Blend,
        "revolve" => FormKind::Revolve,
        "sweep" => FormKind::Sweep,
        "swept-blend" => FormKind::SweptBlend,
        _ => return None,
    })
}

impl App {
    /// A tab of the ribbon clicked.
    pub fn object_ribbon_tab(&mut self, tab: Tab) {
        if let Some(doc) = self.objects.active_doc_mut() {
            doc.ribbon.show(tab);
        }
    }

    /// The button of list `id` pressed: the list drops down, or goes up when it was down.
    pub fn object_ribbon_list(&mut self, id: &'static str) {
        if let Some(doc) = self.objects.active_doc_mut() {
            doc.ribbon.list = if doc.ribbon.list == Some(id) { None } else { Some(id) };
        }
    }

    /// The list that was down goes up: a row of it chosen, or a press outside it.
    pub fn object_ribbon_list_close(&mut self) {
        if let Some(doc) = self.objects.active_doc_mut() {
            doc.ribbon.list = None;
        }
    }

    /// A button of the ribbon pressed; `label` is its words, for what is said of a tool that is not in this window yet. Save and Save As
    /// need the system's file dialog, so the window's own handler answers Save when the document has no file (and Load Family, and the
    /// system clipboard Copy and Cut fill). True when it did something.
    pub fn object_act(&mut self, act: Act, label: &str) -> bool {
        let Some(id) = self.objects.active else { return false };
        match act {
            Act::Select => self.object_escape(),
            Act::Properties => match self.objects.active_doc_mut() {
                Some(doc) => {
                    doc.ribbon.properties = !doc.ribbon.properties;
                    true
                }
                None => false,
            },
            Act::Dialog(kind) => self.open_family_dialog(kind),
            Act::Manage(which) => {
                self.open_family_manage(which);
                true
            }
            Act::Save => self.save_family(id),
            Act::Favorites => self.add_family_to_favorites(id),
            Act::Load { close } => self.load_family(id, close),
            // The ribbon's selection delete leaves a connector or a nested instance alone; the browser's delete takes those.
            Act::Delete => self.object_delete() || self.object_browse_delete(),
            Act::Tool(tool) => self.object_tool(tool, label),
            Act::Never => false,
        }
    }

    /// A tool by its id: what the older row's button of the same key ran. Load Family needs the system's file dialog, which the window's
    /// handler asks (`ui/object/tools.rs`); a tool with no arm says so in the status bar.
    pub fn object_tool(&mut self, id: &'static str, label: &str) -> bool {
        if let Some(kind) = form_of(id) {
            return self.object_create_form(kind, false);
        }
        if let Some(kind) = id.strip_prefix("void-").and_then(form_of) {
            return self.object_create_form(kind, true);
        }
        if let Some((part, ..)) = create::PARTS.iter().find(|p| p.1 == id) {
            return self.object_add_symbol(*part);
        }
        if let Some((kind, ..)) = create::KINDS.iter().find(|k| k.1 == id) {
            return self.object_add_connector(*kind);
        }
        if let Some(tool) = modify::ALL.iter().find(|t| t.key() == id) {
            return self.object_modify_tool(*tool);
        }
        match id {
            "component" => self.object_component_tool(),
            "ref-plane" => self.object_datum_tool(false),
            "ref-line" => self.object_datum_tool(true),
            "measure" => self.object_measure_tool(),
            "dimension" => self.object_dimension_tool(DimKind::Aligned),
            "angular" => self.object_dimension_tool(DimKind::Angular),
            "radial" => self.object_dimension_tool(DimKind::Radial),
            "diameter" => self.object_dimension_tool(DimKind::Diameter),
            "align" => self.object_align_tool(),
            "pivot" => self.object_pivot_tool(),
            "remove-pivot" => {
                self.object_remove_pivot();
                true
            }
            "edit-form" => self.object_edit_selected_form(),
            "clip-copy" => self.object_copy(false),
            "clip-cut" => self.object_copy(true),
            "clip-paste" => self.object_pasted(None, Paste::Manual),
            "clip-same" => self.object_pasted(None, Paste::SamePlace),
            "clip-view" => self.object_pasted(None, Paste::CurrentView),
            "detail-coarse" | "detail-medium" | "detail-fine" => {
                let detail = match id {
                    "detail-coarse" => Detail::Coarse,
                    "detail-medium" => Detail::Medium,
                    _ => Detail::Fine,
                };
                self.object_detail(detail);
                true
            }
            "preview" => {
                self.object_preview_visibility();
                true
            }
            "hide-element" => self.object_temp(Asked::Hide { category: false }),
            "hide-category" => self.object_temp(Asked::Hide { category: true }),
            "isolate-element" => self.object_temp(Asked::Isolate { category: false }),
            "isolate-category" => self.object_temp(Asked::Isolate { category: true }),
            "temp-reset" => self.object_temp(Asked::Reset),
            "make-adaptive" => self.object_make_adaptive(false),
            "four-point" => self.object_make_adaptive(true),
            "load-family" => false,
            other => self.object_modelling_tool(other).unwrap_or_else(|| {
                self.message = Some(tf("{} is not in this window yet", &[t(label)]));
                false
            }),
        }
    }

    /// A button of an adaptive family's modelling view, by its id; none for an id that is not one of them.
    fn object_modelling_tool(&mut self, id: &str) -> Option<bool> {
        let tool = |app: &mut App, draw: Draw| {
            app.object_adaptive_tool(draw);
            true
        };
        Some(match id {
            "adaptive-modify" => tool(self, Draw::Modify),
            "adaptive-point" => tool(self, Draw::Point),
            "adaptive-line" => tool(self, Draw::Line(Vec::new())),
            "adaptive-move" => tool(self, Draw::Move { from: None, copy: false }),
            "adaptive-copy" => tool(self, Draw::Move { from: None, copy: true }),
            "adaptive-rotate" => self.object_adaptive_rotate(),
            "adaptive-delete" => self.object_adaptive_delete(),
            "adaptive-points" => self.object_adaptive_make(),
            "adaptive-solid" => self.object_adaptive_form(false),
            "adaptive-void" => self.object_adaptive_form(true),
            "adaptive-set" => {
                self.object_adaptive_pick_plane();
                true
            }
            "adaptive-show" => {
                self.object_adaptive_show_plane();
                true
            }
            "adaptive-replay" => self.object_replay_instance(),
            "adaptive-capture" => self.object_capture_placement(),
            "adaptive-apply" => self.object_apply_to_instance(),
            "adaptive-place" => self.object_place_instance(),
            "adaptive-reset" => self.object_reset_placement(),
            _ => return None,
        })
    }
}
