//! What the document's views wear while they hide anything for now or show the object as placed (slice 3): the frames (Revit's cyan one for
//! Temporary Hide/Isolate, and Preview Visibility's orange one with its name over it) and the note that says what resets them. The Detail
//! Level, Preview Visibility and Temporary Hide/Isolate buttons are the ribbon's View tab (`object/ribbon.rs`).

use openarchistudio_core::render::Rgb;
use rune::tok::{Theme, type_};
use rune::{El, el, text};

use crate::lang::t;
use crate::object::ObjectDoc;
use crate::paint;

/// The project's Temporary Hide/Isolate frame, and Preview Visibility's.
const CYAN: Rgb = Rgb(0, 190, 220);
const ORANGE: Rgb = Rgb(232, 128, 0);

/// What says Temporary Hide/Isolate is in force, beside the views' buttons: none while nothing is hidden for now.
pub fn note(doc: &ObjectDoc, th: &Theme) -> Option<El> {
    doc.scene
        .display
        .temp
        .hides()
        .then(|| text(t("Temporary Hide/Isolate").to_string()).key("object-temp-note").font(type_::LABEL).color(th.text_secondary))
}

/// The frames over a view: the cyan one while it hides anything for now, inside it the orange one while Preview Visibility is on, and the
/// orange one's name.
pub fn frames(doc: &ObjectDoc) -> Vec<El> {
    let display = &doc.scene.display;
    let inset = if display.temp.hides() { -6.0 } else { -3.0 };
    let frame = |key: &'static str, offset: f32, color: Rgb| {
        el().key(key).inert().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).outline(3.0, offset, paint::ink(color, false))
    };
    let mut out = Vec::new();
    if display.temp.hides() {
        out.push(frame("object-frame-temp", -3.0, CYAN));
    }
    if display.preview {
        out.push(frame("object-frame-preview", inset, ORANGE));
        out.push(
            text(t("Preview Visibility").to_string())
                .key("object-banner-preview")
                .font(type_::LABEL)
                .color(paint::ink(ORANGE, false))
                .inert()
                .pin(Some(12.0), Some(40.0), None, None),
        );
    }
    out
}
