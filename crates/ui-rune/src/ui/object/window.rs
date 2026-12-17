//! The object window: the strip of documents on top (the project first), the ribbon, the document's bar of actions (its history, its file,
//! the project, closing: Revit's quick access toolbar), the views, then what only a mode needs (the Options Bar of the tool in hand, a
//! selected dimension's label, the sketch's bars, an adaptive object's Options Bar) and the canvas with the Properties column. A button runs
//! one method of `App`; Save and Save As ask the system's dialog and run the same method with the path it answers, as the project's do
//! (`topbar.rs`). Over the canvas the common case (no tool, no sketch) stacks 346 points (strip 36, ribbon 36 + 202, bar 36, views 36), so a
//! window 800 points high leaves it 454 (`ui/object/tests.rs` adds the rows up).

use rune::tok::{self, Theme, type_};
use rune::{El, FileDialogOptions, Key, KeyEvent, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app::App;
use crate::lang::t;
use crate::object::views::label;
use crate::object::{DocId, ObjectDoc};

use super::{adaptive, ask, canvas, controls, dialog, dims, handles, panel, scene, sketch, tools};

pub(super) const HEIGHT: f32 = 36.0;

pub(super) fn button(key: String, label: String, lit: bool, th: &Theme, on_press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let label_key = format!("{key}-label");
    el().key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .px(12.0)
        .h(26.0)
        .center()
        .radius(6.0)
        .fill(if lit { th.control_off } else { th.control_track })
        .child(text(label).key(label_key).font(type_::LABEL).color(th.text))
        .on_press_tx(on_press)
}

/// Save writes to the document's file when it has one; else it asks where, as Save As does.
pub(super) fn save(s: &mut App, tx: &mut Tx, id: DocId) {
    if s.object_has_file(id) {
        s.save_object(id);
    } else {
        save_as(s, tx, id);
    }
}

/// Save As: the system's dialog asks where, and the method the answer runs saves there.
fn save_as(s: &App, tx: &mut Tx, id: DocId) {
    let name = s.objects.get(id).map(ObjectDoc::name).unwrap_or_default();
    let options = FileDialogOptions {
        title: t("Save As").to_string(),
        file_name: Some(openarchistudio_core::files::file_name(&name, openarchistudio_core::files::OBJECT)),
        ..Default::default()
    }
    .filter(t("OpenArchiStudio object"), &[openarchistudio_core::files::OBJECT]);
    tx.save_file(options, move |s: &mut App, answer, _| match answer {
        Ok(Some(path)) => {
            s.save_object_to(id, path);
        }
        Ok(None) => {}
        Err(why) => s.message = Some(why.to_string()),
    });
}

/// The project's tab and one for each open document, the one shown lit; what the last command refused is said at the right.
fn strip(s: &App, th: &Theme) -> El {
    let mut tabs = row().key("object-strip").w_full().h(HEIGHT).px(10.0).gap(6.0).center_y().fill(th.card).child(button(
        "object-project".into(),
        t("Project").to_string(),
        false,
        th,
        |s: &mut App, _: &mut Tx| s.show_project(),
    ));
    for doc in s.objects.docs() {
        let id = doc.id;
        let label = if doc.unsaved() { format!("{} *", doc.name()) } else { doc.name() };
        let lit = s.objects.active == Some(id);
        tabs = tabs.child(button(format!("object-tab-{}", id.0), label, lit, th, move |s: &mut App, _: &mut Tx| {
            s.show_object(id);
        }));
    }
    tabs = tabs.child(el().grow(1.0));
    match &s.message {
        Some(why) => tabs.child(text(why.clone()).key("object-message").font(type_::LABEL).color(th.text_secondary).truncate()),
        None => tabs,
    }
}

/// The document's own actions: its history, its file, the Favorites, the project, closing.
fn bar(doc: &ObjectDoc, th: &Theme) -> El {
    let id = doc.id;
    row()
        .key("object-bar")
        .w_full()
        .h(HEIGHT)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .fill(th.card)
        .child(button("object-undo".into(), t("Undo").to_string(), false, th, |s: &mut App, _: &mut Tx| {
            s.object_undo();
        }))
        .child(button("object-redo".into(), t("Redo").to_string(), false, th, |s: &mut App, _: &mut Tx| {
            s.object_redo();
        }))
        .child(button("object-save".into(), t("Save").to_string(), false, th, move |s: &mut App, tx: &mut Tx| save(s, tx, id)))
        .child(button("object-save-as".into(), t("Save As").to_string(), false, th, move |s: &mut App, tx: &mut Tx| save_as(s, tx, id)))
        .child(button("object-favorites".into(), t("Add to Favorites").to_string(), false, th, move |s: &mut App, _: &mut Tx| {
            s.add_object_to_favorites(id);
        }))
        .child(button("object-load".into(), t("Load into Project").to_string(), false, th, move |s: &mut App, _: &mut Tx| {
            s.load_object(id, false);
        }))
        .child(button(
            "object-load-close".into(),
            t("Load into Project and Close").to_string(),
            false,
            th,
            move |s: &mut App, _: &mut Tx| {
                s.load_object(id, true);
            },
        ))
        .child(button("object-close".into(), t("Close Object").to_string(), false, th, move |s: &mut App, _: &mut Tx| {
            s.close_object(id);
        }))
}

/// The document's views, one button each (the shown one lit), and the zoom commands.
fn views_bar(doc: &ObjectDoc, th: &Theme) -> El {
    let mut bar = row().key("object-views").w_full().h(HEIGHT).px(10.0).gap(8.0).center_y().fill(th.card);
    for (i, which) in openarchistudio_core::object::views::Which::ALL.into_iter().enumerate() {
        bar = bar.child(button(
            format!("object-view-{i}"),
            t(label(which)).to_string(),
            doc.views.shown == which && !doc.scene.on,
            th,
            move |s: &mut App, _: &mut Tx| {
                s.object_show(which);
            },
        ));
    }
    // {3D}, the seventh view: the object staged, seen by a camera of its own.
    bar = bar.child(button("object-view-3d".into(), t("{3D}").to_string(), doc.scene.on, th, |s: &mut App, _: &mut Tx| {
        s.object_show_3d();
    }));
    // What Temporary Hide/Isolate says while it hides something, over every tab of the ribbon.
    bar.child(el().grow(1.0))
        .children(controls::note(doc, th))
        .child(button("object-fit".into(), t("Zoom to Fit").to_string(), false, th, |s: &mut App, _: &mut Tx| s.object_fit()))
        .child(button("object-previous".into(), t("Previous Pan/Zoom").to_string(), false, th, |s: &mut App, _: &mut Tx| {
            s.object_previous_zoom();
        }))
}

/// The view shown, {3D} or a plan or an elevation, with the frames it wears.
fn shown(s: &App, doc: &ObjectDoc, th: &Theme) -> El {
    // While a form is sketched the canvas is the sketch's (slice 8): the same view, with the pointer taken over. An adaptive object's {3D}
    // is its modelling view (slice 9); a sketch is never open there.
    let view = if doc.sketch.open() {
        sketch::view(doc, th)
    } else if doc.modelling() {
        adaptive::canvas(doc, th)
    } else if doc.scene.on {
        scene::canvas(doc, th)
    } else {
        canvas::canvas(doc, th)
    };
    view.children(controls::frames(doc))
        .children(tools::layers(s, doc))
        .children(dims::overlay(s, doc))
        .children(handles::overlay(doc))
        .children(handles::reading(doc))
}

/// The window while an object document is shown (`ui::view` calls it then).
pub fn view(s: &App) -> El {
    let th = tok::theme(s.dark());
    let Some(doc) = s.objects.active_doc() else { return col().key("object-root").w_full().h_full().fill(th.bg) };
    let mut dialogs = Vec::new();
    let kit = Kit::neutral(s.dark());
    ask::layers(s, &kit, &mut dialogs);
    dialog::layers(s, &kit, &mut dialogs);
    panel::layers(s, &kit, &mut dialogs);
    dims::layers(s, &kit, &mut dialogs);
    col()
        .key("object-root")
        .w_full()
        .h_full()
        .fill(th.bg)
        .child(strip(s, &th))
        .child(panel::ribbon(s, doc, &th, &kit, &mut dialogs))
        .child(bar(doc, &th))
        .child(views_bar(doc, &th))
        .children(tools::bar(s, doc, &th))
        .children(dims::bar(doc, &th))
        .children(sketch::bars(s, &th, &kit))
        .children(adaptive::bar(doc, &th, &kit))
        .child(row().grow(1.0).min_h(0.0).child(shown(s, doc, &th)).child(panel::panel(s, doc, &th)))
        .children(dialogs)
}

/// A key while an object document is the window's: Ctrl+S saves (Ctrl+Shift+S asks where), the rest is the document's (`App::object_key`).
pub fn on_key(s: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    let dims_dialog = s.objects.active_doc().is_some_and(|d| d.dims.creating.is_some() || d.dims.unsatisfied.is_some());
    let asking = s.objects.asking.is_some()
        || s.objects.closing.is_some()
        || s.object_dialog_open()
        || s.object_assoc_active()
        || dims_dialog
        || s.dialogs.any();
    if key.mods.cmd && matches!(key.key, Key::Command('s')) && !asking {
        if let Some(id) = s.objects.active {
            if key.mods.shift { save_as(s, tx, id) } else { save(s, tx, id) }
        }
        return true;
    }
    // Ctrl+C, Ctrl+X and Ctrl+V reach the system clipboard, which a handler can't: the window's `Tx` does.
    if !asking && tools::clipboard_key(s, key, tx) {
        return true;
    }
    s.object_key(key)
}
