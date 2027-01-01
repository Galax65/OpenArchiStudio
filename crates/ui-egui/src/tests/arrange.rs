//! Edit > Align and Edit > Distribute.
use super::*;

const COLUMNS: &str = r#"column {"at": [0, 3000]}
column {"at": [1000, 2000]}
column {"at": [6000, 0]}"#;

fn places(h: &Harness<BimApp>) -> Vec<P2> {
    ids(h, "column").iter().filter_map(|id| Some(h.state().session.model.elements.get(*id)?.column()?.at)).collect()
}

/// Edit > `menu` > `item`: a submenu's label carries its arrow.
fn choose(h: &mut Harness<BimApp>, menu: &str, item: &str) {
    assert!(open_menu(h, "Edit"));
    let at = h.get_by_label(&format!("{menu} ⏵")).rect().center();
    click_at(h, at);
    press(h, item);
    h.run();
}

#[test]
fn the_edit_menu_lines_up_and_spreads_the_selection() {
    let mut h = app(COLUMNS);
    h.state_mut().selection = ids(&h, "column");
    h.run();
    choose(&mut h, "Distribute", "Distribute Along X");
    assert!(places(&h)[1].dist(P2(3000.0, 2000.0)) < 0.01, "{:?} {}", places(&h), h.state().status.text);
    h.state_mut().selection = ids(&h, "column");
    h.run();
    choose(&mut h, "Align", "Align Top");
    assert!(places(&h).iter().all(|p| (p.1 - 3000.0).abs() < 0.01), "{:?}", places(&h));
    assert_eq!(h.state().selection.len(), 3, "still selected, for the next");
}

#[test]
fn a_shortcut_with_one_element_says_what_it_needs() {
    let mut h = app(COLUMNS);
    h.state_mut().selection = vec![ids(&h, "column")[0]];
    assert!(h.state_mut().arrange_action("ui.edit.align_left"));
    assert!(h.state().status.error && h.state().status.text.contains("at least two"), "{}", h.state().status.text);
    assert!(places(&h)[1].dist(P2(1000.0, 2000.0)) < 0.01);
}

/// The two submenus and what they make, light and dark: `OPENARCHISTUDIO_ARRANGE_DUMP` names the folder.
#[test]
fn pictures_of_the_arrange_menus() {
    let Some(folder) = std::env::var_os("OPENARCHISTUDIO_ARRANGE_DUMP") else { return };
    let folder = std::path::PathBuf::from(folder);
    for (dark, look) in [(false, "light"), (true, "dark")] {
        let mut h = app(COLUMNS);
        if dark {
            h.ctx.set_theme(egui::Theme::Dark);
        }
        h.state_mut().selection = ids(&h, "column");
        h.run();
        for menu in ["Align", "Distribute"] {
            assert!(open_menu(&mut h, "Edit"));
            let at = h.get_by_label(&format!("{menu} ⏵")).rect().center();
            click_at(&mut h, at);
            h.render().unwrap().save(folder.join(format!("{menu}-{look}.png"))).unwrap();
            key(&mut h, Key::Escape);
        }
    }
}
