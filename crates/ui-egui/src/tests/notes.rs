//! Text written where it goes: the Text tool's click opens a note on the canvas, typing writes it, Shift+Enter breaks a
//! line, Enter finishes; a double click on a note rewrites it, its selected part or its paragraph formatted from the Text Formatting
//! palette and the ruler; Properties and the Info Box set whole notes, their font from a list of fonts alone.

use super::*;

fn text_tool(h: &mut Harness<BimApp>) {
    // The toolbox has a second Document button. Use the main menu here.
    h.get_all_by_label("Document").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    h.run();
    h.get_by_role_and_label(Role::Button, "Text").scroll_to_me();
    h.run();
    pick(h, Role::Button, "Text");
}

fn typed(h: &mut Harness<BimApp>, s: &str) {
    h.event(Event::Text(s.into()));
    h.run();
}

fn chord(h: &mut Harness<BimApp>, modifiers: Modifiers, k: Key) {
    h.key_press_modifiers(modifiers, k);
    h.run();
}

fn note(h: &Harness<BimApp>, id: Id) -> openarchistudio_core::model::Note {
    match h.state().session.model.elements.get(id) {
        Some(Element::Text(n)) => n.clone(),
        e => panic!("{id} is {e:?}"),
    }
}

#[test]
fn a_click_of_the_text_tool_opens_a_note_on_the_canvas_where_typing_writes_it_and_enter_finishes_it() {
    let mut h = app(BOX);
    text_tool(&mut h);
    click(&mut h, P2(2000.0, 2000.0));
    assert!(h.state().note_edit.is_some(), "{}", h.state().status.text);
    // The tool's shortcuts are letters it takes as text now: WA is no wall.
    typed(&mut h, "WA ");
    typed(&mut h, "Árvíztűrő");
    chord(&mut h, Modifiers::SHIFT, Key::Enter);
    typed(&mut h, "Жx");
    key(&mut h, Key::Backspace);
    assert_eq!(h.state().tool, Tool::Text);
    assert!(ids(&h, "text").is_empty(), "nothing is made until it's finished");
    key(&mut h, Key::Enter);
    let notes = ids(&h, "text");
    assert_eq!(notes.len(), 1, "{}", h.state().status.text);
    let n = note(&h, notes[0]);
    assert_eq!((n.text.as_str(), n.at, n.type_name.as_str()), ("WA Árvíztűrő\nЖ", P2(2000.0, 2000.0), "2.5mm"));
    assert!(h.state().note_edit.is_none() && h.state().tool == Tool::Text && ids(&h, "wall").len() == 4);
    // One step undoes it all.
    chord(&mut h, Modifiers::COMMAND, Key::Z);
    assert!(ids(&h, "text").is_empty());
}

#[test]
fn a_click_outside_the_note_finishes_it_and_an_empty_one_makes_nothing() {
    let mut h = app(BOX);
    text_tool(&mut h);
    click(&mut h, P2(1000.0, 1000.0));
    click(&mut h, P2(6000.0, 5000.0));
    assert!(ids(&h, "text").is_empty(), "an empty note is no note");
    // That click opened another; written in, a click away makes it.
    typed(&mut h, "Hall");
    click(&mut h, P2(1000.0, 1000.0));
    let notes = ids(&h, "text");
    assert_eq!(notes.len(), 1, "{} {:?}", h.state().status.text, h.state().note_edit);
    assert_eq!(note(&h, notes[0]).at, P2(6000.0, 5000.0));
}

/// A plan with one note `text` in it, opened for writing: its harness and its id.
fn writing(text: &str) -> (Harness<'static, BimApp>, Id) {
    let script = format!("{BOX}\ntext {}", json!({"text": text, "at": [2000, 3000], "type": "5mm"}));
    let mut h = app_at(&script, 0.05);
    let id = ids(&h, "text")[0];
    double_click(&mut h, P2(2400.0, 2800.0));
    assert_eq!(h.state().note_edit.as_ref().and_then(|e| e.id), Some(id), "{}", h.state().status.text);
    (h, id)
}

fn own(h: &Harness<BimApp>, id: Id) -> openarchistudio_core::text::TextType {
    h.state().session.model.note_lettering(&note(h, id)).into_owned()
}

/// The first `n` characters selected.
fn first(h: &mut Harness<BimApp>, n: usize) {
    chord(h, Modifiers::NONE, Key::Home);
    for _ in 0..n {
        chord(h, Modifiers::SHIFT, Key::ArrowRight);
    }
}

#[test]
fn a_part_of_a_note_is_formatted_by_itself_and_all_of_it_as_its_own_lettering() {
    let (mut h, id) = writing("Bold word");
    assert_eq!(h.state().note_edit.as_ref().unwrap().selected(), "Bold word", "it opens with all of it selected");
    // All of it: the note's own lettering, which its text type hears nothing of.
    chord(&mut h, Modifiers::COMMAND, Key::I);
    choose(&mut h, "Text Font", "IBM Plex Mono");
    first(&mut h, 4);
    chord(&mut h, Modifiers::COMMAND, Key::B);
    press(&mut h, "Superscript");
    key(&mut h, Key::End);
    typed(&mut h, "s");
    key(&mut h, Key::Enter);
    let n = note(&h, id);
    let runs = |n: &openarchistudio_core::model::Note| n.runs.iter().map(|r| (r.from, r.to, r.bold, r.script)).collect::<Vec<_>>();
    assert_eq!(n.text, "Bold words");
    assert_eq!(runs(&n), [(0, 4, Some(true), Some(openarchistudio_core::text::Script::Super))]);
    assert_eq!((own(&h, id).font.as_str(), own(&h, id).italic, own(&h, id).size), ("IBM Plex Mono", true, 5.0));
    assert!(!h.state().session.model.text_types["5mm"].italic && n.type_name == "5mm");
    // One step undoes it all.
    chord(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!((note(&h, id).text.as_str(), note(&h, id).lettering), ("Bold word", None));
}

#[test]
fn what_is_asked_for_with_nothing_selected_is_how_the_next_words_are_typed() {
    let (mut h, id) = writing("ab");
    key(&mut h, Key::End);
    chord(&mut h, Modifiers::COMMAND, Key::U);
    typed(&mut h, "c");
    typed(&mut h, "d");
    key(&mut h, Key::Enter);
    let n = note(&h, id);
    assert_eq!((n.text.as_str(), n.runs.len(), n.runs[0].from, n.runs[0].to, n.runs[0].underline), ("abcd", 1, 2, 4, Some(true)));
}

#[test]
fn each_paragraph_has_its_alignment_leading_and_indents_by_the_palette_and_by_the_ruler() {
    let (mut h, id) = writing("one\ntwo");
    chord(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, "Align right");
    press(&mut h, "Indents and Tabs");
    type_role(&mut h, Role::SpinButton, "Left indent", "4");
    // The ruler stands over the note: a press on it puts a tab stop, and a drag moves the marker of the block's width.
    let e = h.state().note_edit.clone().unwrap();
    assert_eq!(e.paragraph().left, 4.0);
    h.get_by_label("Finish").click();
    h.run();
    let n = note(&h, id);
    assert_eq!(n.align, openarchistudio_core::object::Align::Left, "the first paragraph stays");
    let last = n.runs.last().unwrap();
    assert_eq!((n.runs.len(), last.from, last.to, last.align), (1, 4, 7, Some(openarchistudio_core::object::Align::Right)));
    assert_eq!(last.paragraph.as_ref().map(|p| p.left), Some(4.0));
}

#[test]
fn the_ruler_puts_tab_stops_and_sets_the_width_the_lines_wrap_to() {
    let (mut h, id) = writing("one two three four");
    // Pixels a mm of paper, at 1:100. The ruler lies over the note's box.
    let zero = h.state().screen(P2(2000.0, 3000.0));
    let k = (h.state().screen(P2(3000.0, 3000.0)).x - zero.x) / 10.0;
    let level = h.state().note_edit.as_ref().and_then(|e| e.ruler).expect("a ruler over the note");
    let zero = egui::pos2(zero.x, level);
    click_at(&mut h, zero + egui::vec2(10.0 * k, 12.0));
    assert_eq!(h.state().note_edit.as_ref().unwrap().paragraph().tabs, [10.0], "{}", h.state().status.text);
    // The width's marker is at the block's right end, in the ruler's upper half.
    let width = {
        let s = h.state();
        let e = s.note_edit.as_ref().unwrap();
        openarchistudio_core::render::note_layout(&s.session.model, &e.draft()).width as f32
    };
    let from = zero + egui::vec2(width * k, 4.0);
    drag_screen(&mut h, from, zero + egui::vec2(20.0 * k, 4.0), PointerButton::Primary);
    key(&mut h, Key::Enter);
    let n = note(&h, id);
    assert_eq!((n.alignment_width, n.wrap), (Some(20.0), true));
    assert!(openarchistudio_core::render::note_layout(&h.state().session.model, &n).lines.len() > 1);
}

#[test]
fn properties_of_a_text_show_its_own_font_and_settings_and_the_list_of_fonts_holds_fonts_alone() {
    let script = format!("{BOX}\ntext {{\"text\": \"Note\", \"at\": [2000, 3000]}}\ntext {{\"text\": \"Other\", \"at\": [2000, 1500]}}");
    let mut h = app(&script);
    let [id, other] = ids(&h, "text")[..] else { panic!("two notes") };
    click(&mut h, P2(2100.0, 2950.0));
    assert_eq!(h.state().selection, vec![id]);
    assert!(h.query_by_label("Type Selector").is_none(), "a text has no type to pick");
    assert!(h.query_by_label("Override Formatting").is_none());
    list_field(&h, "Text Font").click_accesskit();
    h.run();
    let types = &h.state().session.model.text_types;
    assert!(types.keys().all(|name| h.query_by_label(name).is_none()), "no text type is in the list");
    assert!(h.query_by_label("IBM Plex Sans").is_some());
    h.get_by_label("IBM Plex Sans").click_accesskit();
    h.run();
    key(&mut h, Key::Escape);
    h.state_mut().selection = vec![id];
    h.run();
    pick(&mut h, Role::CheckBox, "Frame");
    pick(&mut h, Role::CheckBox, "Always readable");
    let n = note(&h, id);
    assert_eq!((own(&h, id).font.as_str(), own(&h, id).border, n.readable), ("IBM Plex Sans", true, true), "{}", h.state().status.text);
    assert_eq!(own(&h, other), h.state().session.model.text_types["2.5mm"], "the other keeps its own");
    // Another anchor point holds the block where it is.
    let was = n.at;
    pick(&mut h, Role::RadioButton, "Anchor: bottom right");
    let n = note(&h, id);
    assert_eq!(n.anchor, openarchistudio_core::model::TextAnchor::BottomRight);
    assert!(n.at.0 > was.0 && n.at.1 < was.1, "{:?}", n.at);
}

#[test]
fn the_text_tool_writes_as_its_settings_are_till_they_are_changed() {
    let mut h = app(BOX);
    text_tool(&mut h);
    press(&mut h, "Bold (Ctrl+B)");
    pick(&mut h, Role::CheckBox, "Opaque");
    assert!(h.state().session.model.text_types.values().all(|t| !t.bold));
    for at in [P2(2000.0, 2000.0), P2(5000.0, 4000.0)] {
        click(&mut h, at);
        typed(&mut h, "Hall");
        key(&mut h, Key::Enter);
        // What was just made is selected: its settings would be shown, not the tool's.
        h.state_mut().selection.clear();
        h.run();
    }
    let notes = ids(&h, "text");
    assert_eq!(notes.len(), 2, "{}", h.state().status.text);
    for id in notes {
        assert!(own(&h, id).bold && own(&h, id).background == Some(0));
    }
}

/// The text editor, the settings of a note and the pens, light and dark: `OPENARCHISTUDIO_NOTES_DUMP` names the folder.
#[test]
fn pictures_of_the_text_editor() {
    let Some(folder) = std::env::var_os("OPENARCHISTUDIO_NOTES_DUMP") else { return };
    let folder = std::path::PathBuf::from(folder);
    for (dark, look) in [(false, "light"), (true, "dark")] {
        let (mut h, id) = writing("Living room\none two three");
        if dark {
            h.ctx.set_theme(egui::Theme::Dark);
        }
        h.run();
        press(&mut h, "Indents and Tabs");
        h.render().unwrap().save(folder.join(format!("editor-{look}.png"))).unwrap();
        press(&mut h, "Text pen: Pen palette");
        h.run();
        h.render().unwrap().save(folder.join(format!("pens-{look}.png"))).unwrap();
        key(&mut h, Key::Escape);
        key(&mut h, Key::Enter);
        h.state_mut().selection = vec![id];
        h.run();
        h.render().unwrap().save(folder.join(format!("note-{look}.png"))).unwrap();
        list_field(&h, "Text Font").click_accesskit();
        h.run();
        h.render().unwrap().save(folder.join(format!("fonts-{look}.png"))).unwrap();
        if look == "light" {
            let mut h = app(BOX);
            text_tool(&mut h);
            click(&mut h, P2(1000.0, 1000.0));
            h.render().unwrap().save(folder.join("empty.png")).unwrap();
        }
    }
}
