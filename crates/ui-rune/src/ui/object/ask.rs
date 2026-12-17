//! The questions an object document asks: "Object Already Exists" (a load into a project that has the object, defined otherwise) and "Save
//! changes to {object}?" (closing a document whose changes were not saved or loaded). Modal dialogs over the object window, mounted as
//! absolute children of its root, as the project's are.

use rune::{El, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::app::App;
use crate::lang::{t, tf};
use crate::object::ObjectDoc;
use crate::object::exists::{Asking, Choice, Overwrite};

/// The dialog now open, if one is.
pub fn layers(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if let Some(asked) = &s.objects.asking {
        exists(k, asked, layer);
    } else if let Some(doc) = s.objects.closing.and_then(|id| s.objects.get(id)) {
        closing(k, doc, layer);
    }
}

fn exists(k: &Kit, asked: &Asking, layer: &mut Vec<El>) {
    let choice = |key: &'static str, label: &str, how: Overwrite| {
        Button::new(t(label).to_string())
            .on_press(move |s: &mut App| {
                s.answer_exists(Some(how));
            })
            .build(k)
            .key(key)
            .w_full()
    };
    let body = rune::col()
        .key("object-exists-body")
        .w_full()
        .padding(16.0)
        .gap(10.0)
        .child(
            text(tf("This project already contains a different definition of {}. Which version should it use?", &[asked.name.as_str()]))
                .font(k.ty.ui)
                .color(k.c.text_base)
                .wrap()
                .w_full(),
        )
        .child(choice("object-overwrite", "Overwrite the existing version", Overwrite::Version))
        .child(choice("object-overwrite-values", "Overwrite the existing version and its parameter values", Overwrite::VersionAndValues));
    let footer = row().key("object-exists-footer").w_full().padding(16.0).gap(8.0).justify_end().child(
        Button::new(t("Cancel").to_string())
            .on_press(|s: &mut App| {
                s.answer_exists(None);
            })
            .build(k)
            .key("object-exists-cancel"),
    );
    Dialog::new("object-exists", t("Object Already Exists").to_string())
        .width(520.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| {
            s.answer_exists(None);
        })
        .child(body)
        .child(footer)
        .build(k, layer);
}

fn closing(k: &Kit, doc: &ObjectDoc, layer: &mut Vec<El>) {
    let answer = |key: &'static str, label: &str, choice: Choice, variant: ButtonVariant| {
        Button::new(t(label).to_string())
            .variant(variant)
            .on_press(move |s: &mut App| {
                s.answer_close(choice);
            })
            .build(k)
            .key(key)
    };
    let body = rune::col().key("object-unsaved-body").w_full().padding(16.0).child(
        text(t("Closing this object will discard changes that have not been loaded.").to_string())
            .font(k.ty.ui)
            .color(k.c.text_base)
            .wrap()
            .w_full(),
    );
    let footer = row()
        .key("object-unsaved-footer")
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(answer("object-unsaved-load", "Load into Project and Close", Choice::Load, ButtonVariant::Submit))
        .child(answer("object-unsaved-discard", "Close Without Loading", Choice::Discard, ButtonVariant::default()))
        .child(answer("object-unsaved-cancel", "Cancel", Choice::Cancel, ButtonVariant::default()));
    Dialog::new("object-unsaved", tf("Save changes to {}?", &[doc.name().as_str()]))
        .width(620.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| {
            s.answer_close(Choice::Cancel);
        })
        .child(body)
        .child(footer)
        .build(k, layer);
}
