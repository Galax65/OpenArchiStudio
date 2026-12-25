//! The desktop always opens an Archicad workspace, including with old settings.
use super::*;
use egui::Shape;

#[test]
fn old_profiles_open_with_the_toolbox_and_navigator() {
    let dir = std::env::temp_dir().join(format!("oas-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    for old in ["rev", "openarchistudio"] {
        std::fs::write(&file, json!({"profile":old,"layout":"floating","theme":"dark"}).to_string()).unwrap();
        let mut h = app(BOX);
        h.state_mut().use_settings(file.clone());
        h.run();
        assert!(!h.state().compact, "the layout the file kept");
        assert_eq!(h.state().docking, crate::dock::Docking::default());
        assert_eq!(h.ctx.options(|o| o.theme_preference), egui::ThemePreference::Dark);
    }
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_dir(dir);
}

fn palette_cards(h: &Harness<BimApp>, from: f32, to: f32) -> Vec<egui::Rect> {
    fn walk(s: &Shape, out: &mut Vec<egui::Rect>) {
        match s {
            Shape::Rect(r) if r.fill == crate::style::pal().panel && r.rect.height() > 100.0 => out.push(r.rect),
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    h.output().shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out.retain(|r| r.left() >= from && r.left() < to && r.width() < 500.0);
    out
}

#[test]
fn a_long_value_in_a_views_properties_never_pushes_its_card_past_the_one_under_it() {
    for (mut h, from, to) in [(app(BOX), 900.0, 1280.0), (openarchistudio(BOX), 900.0, 1280.0)] {
        for look in ["plan", "3D"] {
            if look == "3D" {
                shortcut(&mut h, "3D");
            }
            let cards = palette_cards(&h, from, to);
            let [properties, browser] = cards.as_slice() else { panic!("{look}: two cards: {cards:?}") };
            assert_eq!(properties.right(), browser.right(), "{look}: {properties:?} {browser:?}");
        }
    }
}

#[test]
fn find_runs_a_tool_or_opens_a_view_by_what_is_typed_in_both_profiles() {
    for profile in [false, true] {
        let mut h = openarchistudio(BOX);
        h.state_mut().compact = profile;
        h.run();
        let find = |h: &mut Harness<BimApp>, text: &str| {
            h.key_press_modifiers(Modifiers::COMMAND, Key::F);
            h.run();
            assert!(h.state().find.is_some(), "Ctrl+F opens Find ({profile:?})");
            h.event(egui::Event::Text(text.to_string()));
            h.run();
            key(h, Key::Enter);
        };
        find(&mut h, "wall");
        assert!(matches!(h.state().tool, Tool::Wall(_)), "{profile:?}");
        assert!(h.state().find.is_none(), "and closes");
        key(&mut h, Key::Escape);
        key(&mut h, Key::Escape);
        let level_2 = h.state().session.model.levels()[1].0;
        find(&mut h, "plan level 2");
        assert_eq!(h.state().sheet, Sheet::Plan(level_2), "{profile:?}");
    }
    // OpenArchiStudio's title bar has a button for it.
    let mut h = openarchistudio(BOX);
    press(&mut h, "Find");
    assert!(h.state().find.is_some());
    key(&mut h, Key::Escape);
    assert!(h.state().find.is_none(), "Escape closes it");
}
