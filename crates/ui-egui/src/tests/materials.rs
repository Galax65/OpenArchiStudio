//! The Materials window: its three columns, its patterns, its stars, its standard colours and its parameters.

use super::*;

type Build = fn(&str) -> Harness<'static, BimApp>;

fn open_materials(h: &mut Harness<BimApp>) {
    press(h, "Manage");
    press(h, "Materials");
}

/// A folder of this test's own for the favorites and the colours the user keeps, and the app told of it.
fn keep_in(h: &mut Harness<BimApp>, test: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("openarchistudio-ui-materials-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    h.state_mut().favorites_path = Some(folder.join("favorites.json"));
    folder
}

#[test]
fn its_three_columns_stand_side_by_side() {
    let mut h = app(BOX);
    open_materials(&mut h);
    let x = |h: &Harness<BimApp>, role, name: &str| h.get_by_role_and_label(role, name).rect().center().x;
    let list = x(&h, Role::Button, "Duplicate");
    let settings = x(&h, Role::ComboBox, "Surface Foreground Pattern");
    let side = h.get_by_label("Mark").rect().center().x;
    assert!(list < settings && settings < side, "{list} {settings} {side}");
    assert!(h.query_by_label("Material preview").is_some());
}

#[test]
fn each_pattern_is_picked_from_a_list_that_shows_it() {
    use openarchistudio_core::model::Pattern;
    let mut h = app(BOX);
    open_materials(&mut h);
    press(&mut h, "Brick");
    pick(&mut h, Role::ComboBox, "Surface Background Pattern");
    press(&mut h, "Square Grid");
    pick(&mut h, Role::ComboBox, "Cut Background Pattern");
    press(&mut h, "Solid Fill");
    let m = &h.state().session.model.materials["Brick"];
    assert_eq!(m.surface_background.as_ref().map(|l| l.pattern), Some(Pattern::Grid));
    assert_eq!(m.cut_background.as_ref().map(|l| l.pattern), Some(Pattern::Solid));
    // The project's fill patterns are in the list too.
    let name = h.state().session.model.fill_patterns.keys().next().unwrap().clone();
    choose(&mut h, "Surface Foreground Pattern", &name);
    assert_eq!(h.state().session.model.materials["Brick"].surface_pattern.as_ref(), Some(&name));
}

#[test]
fn png_alpha_switch_changes_the_material_and_undo_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mask.png");
    let bytes = openarchistudio_core::render::rgba_png(2, 1, &[0, 0, 0, 0, 255, 0, 0, 255]).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let mut h = app(BOX);
    h.state_mut().run("material", json!({"name":"Brick","texture":{"kind":"image","path":path}}));
    open_materials(&mut h);
    press(&mut h, "Brick");
    let tile = |h: &Harness<BimApp>| h.state().session.model.materials["Brick"].texture.clone().unwrap();
    let before = tile(&h);
    assert!(!before.use_alpha);
    pick(&mut h, Role::CheckBox, "Use PNG transparency");
    assert!(tile(&h).use_alpha);
    h.state_mut().run("undo", json!({}));
    assert_eq!(tile(&h), before);
}

#[test]
fn manage_materials_edits_a_project_with_a_placed_png_and_pdf() {
    use openarchistudio_core::model::Pattern;

    let mut h = app(BOX);
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("site.png");
    let pdf = dir.path().join("plans.pdf");
    let mut source = Session::new();
    let sheet = source.execute("sheet", &json!({})).unwrap()["id"].as_u64().unwrap();
    source.execute("export", &json!({"format": "png", "view": "Level 1", "path": png})).unwrap();
    source.execute("export", &json!({"format": "pdf", "view": sheet, "path": pdf})).unwrap();
    h.state_mut().place_image(&png, false, None);
    h.state_mut().place_image(&pdf, false, None);
    assert_eq!(ids(&h, "image").len(), 2);

    open_materials(&mut h);
    press(&mut h, "Brick");
    choose(&mut h, "Surface Background Pattern", "Square Grid");
    let state = h.state();
    assert!(!state.status.error, "{}", state.status.text);
    assert_eq!(state.session.model.materials["Brick"].surface_background.as_ref().map(|l| l.pattern), Some(Pattern::Grid));
}

#[test]
fn duplicate_makes_a_copy_and_picks_it() {
    let mut h = app(BOX);
    open_materials(&mut h);
    press(&mut h, "Brick");
    press(&mut h, "Duplicate");
    let materials = &h.state().session.model.materials;
    assert_eq!(materials["Brick 2"], materials["Brick"]);
    assert_eq!(h.get_by_label("Name").value().as_deref(), Some("Brick 2"));
}

#[test]
fn a_star_keeps_a_material_in_the_favorites_and_the_list_can_show_them_alone() {
    let mut h = app(BOX);
    let folder = keep_in(&mut h, "star");
    open_materials(&mut h);
    pick(&mut h, Role::CheckBox, "Favorite Concrete");
    let kept = |h: &Harness<BimApp>| {
        openarchistudio_core::favorites::Favorites::read(h.state().favorites_path.as_ref().unwrap()).unwrap().materials
    };
    assert!(kept(&h).contains_key("Concrete"));
    pick(&mut h, Role::CheckBox, "Favorites only");
    assert!(h.query_by_label("Favorite Concrete").is_some());
    assert!(h.query_by_label("Favorite Brick").is_none());
    pick(&mut h, Role::CheckBox, "Favorites only");
    pick(&mut h, Role::CheckBox, "Favorite Concrete");
    assert!(!kept(&h).contains_key("Concrete"));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_standard_colour_is_searched_for_and_makes_a_material() {
    let mut h = app(BOX);
    let folder = keep_in(&mut h, "ral");
    open_materials(&mut h);
    press(&mut h, "New");
    press(&mut h, "Standard Color…");
    assert!(h.query_by_label("Colors are RGB approximations of standard colors.").is_some(), "it says what they are");
    assert!(h.query_by_label_contains("Source: the CIELAB values").is_some(), "it says where the colours are from");
    type_into(&mut h, "Search by code or name", "3020");
    press(&mut h, "RAL 3020 Traffic red");
    press(&mut h, "Create Material");
    let m = &h.state().session.model.materials["RAL 3020 Traffic red"];
    assert_eq!(m.surface, openarchistudio_core::model::Pattern::Solid);
    assert_eq!(m.cut, openarchistudio_core::model::Pattern::Solid);
    assert_eq!((m.surface_color, m.cut_color), (Some(m.color), Some(m.color)));
    assert_eq!(h.get_by_label("Name").value().as_deref(), Some("RAL 3020 Traffic red"));
    assert!(h.query_by_label("Create Material").is_none(), "the window has closed");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_table_of_the_users_own_comes_in_as_a_collection() {
    let mut h = app(BOX);
    let folder = keep_in(&mut h, "csv");
    let file = folder.join("Office.csv");
    std::fs::write(&file, "Code,Name,Colour\n18 E 53,Poppy,#c8102e\n").unwrap();
    open_materials(&mut h);
    press(&mut h, "New");
    press(&mut h, "Standard Color…");
    h.state_mut().import_colors(file);
    h.run();
    type_into(&mut h, "Source", "Our licensed table");
    press(&mut h, "Import");
    assert!(h.query_by_label("Source: Our licensed table").is_some());
    press(&mut h, "Office 18 E 53 Poppy");
    press(&mut h, "Create Material");
    assert_eq!(h.state().session.model.materials["Office 18 E 53 Poppy"].color, [0xc8, 0x10, 0x2e]);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn parameters_are_typed_beside_the_preview_and_new_ones_added_there() {
    let mut h = app(BOX);
    open_materials(&mut h);
    press(&mut h, "Brick");
    type_into(&mut h, "Mark", "M-01");
    key(&mut h, Key::Enter);
    type_into(&mut h, "Cost", "12.5");
    key(&mut h, Key::Enter);
    let held = |h: &Harness<BimApp>, n: &str| h.state().session.model.materials["Brick"].parameters.get(n).cloned();
    assert_eq!(held(&h, "Mark"), Some(json!("M-01")));
    assert_eq!(held(&h, "Cost"), Some(json!(12.5)));
    // Nonsense is said in the window, and nothing changes.
    type_into(&mut h, "Cost", "cheap");
    key(&mut h, Key::Enter);
    assert!(h.state().status.error);
    assert_eq!(held(&h, "Cost"), Some(json!(12.5)));
    // A parameter of the project's, for materials, there to be filled in.
    h.get_by_label("Add Parameter").click_accesskit();
    h.run();
    type_into(&mut h, "Parameter Name", "Fire Rating");
    h.get_by_label("Add").click_accesskit();
    h.run();
    assert_eq!(h.state().session.model.parameters["Fire Rating"].categories, ["material"]);
    type_into(&mut h, "Fire Rating", "A1");
    key(&mut h, Key::Enter);
    assert_eq!(held(&h, "Fire Rating"), Some(json!("A1")));
}

/// A picture for an image fill: a JPEG of 16 by 8 pixels, `gradient`.
const FILL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../formats/testdata/gradient.jpg");

#[test]
fn an_image_fill_takes_the_place_of_a_surfaces_patterns_and_is_sized_there() {
    let mut h = app(BOX);
    let folder = keep_in(&mut h, "image-fill");
    let file = std::path::PathBuf::from(FILL);
    open_materials(&mut h);
    press(&mut h, "Brick");
    assert!(h.query_by_label("Surface Foreground Pattern").is_some());
    h.state_mut().load_fill_image("Brick", false, &file);
    h.run();
    assert!(h.state().session.model.materials["Brick"].surface_image.is_some());
    assert!(h.query_by_label("Surface Foreground Pattern").is_none(), "the patterns make way for it");
    assert!(h.query_by_label("Cut Foreground Pattern").is_some(), "the cut keeps its own");
    assert!(h.query_by_label_contains("gradient (16 × 8 px)").is_some());
    type_into(&mut h, "Surface Image Width", "250");
    key(&mut h, Key::Enter);
    type_into(&mut h, "Surface Image Angle", "45");
    key(&mut h, Key::Enter);
    let fill = h.state().session.model.materials["Brick"].surface_image.clone().unwrap();
    assert_eq!((fill.size[0], fill.angle), (250.0, 45.0));
    // Back to patterns: the picture goes, and the patterns are as they were.
    press(&mut h, "Surface Pattern Fill");
    assert!(h.state().session.model.materials["Brick"].surface_image.is_none());
    assert!(h.query_by_label("Surface Foreground Pattern").is_some());
    // A file that is no picture is said in the window.
    h.state_mut().load_fill_image("Brick", true, &folder.join("favorites.json"));
    h.run();
    assert!(h.state().session.model.materials["Brick"].cut_image.is_none());
    assert!(h.state().status.error);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_columns_fill_the_window_down_to_its_footer() {
    let mut h = app(BOX);
    h.set_size(egui::vec2(1280.0, 1000.0));
    h.run();
    open_materials(&mut h);
    press(&mut h, "Brick");
    h.state_mut().load_fill_image("Brick", false, std::path::Path::new(FILL));
    h.state_mut().load_fill_image("Brick", true, std::path::Path::new(FILL));
    h.run();
    // Both image fills and the texture: all of it shows, the middle column as tall as the window lets it be, so the wheel
    // over it has nothing to scroll.
    let footer = h.get_by_role_and_label(Role::Button, "Favorites…").rect();
    assert!(footer.bottom() > 1000.0 - 60.0, "the window stands as tall as the screen lets it: {footer:?}");
    let last = h.get_by_label("Texture Offset Up").rect();
    assert!(last.bottom() < footer.top(), "the last field {last:?}, the footer {footer:?}");
    h.hover_at(h.get_by_label("Cut Image Width").rect().center());
    h.run();
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
    });
    for _ in 0..10 {
        h.run();
    }
    assert_eq!(h.get_by_label("Texture Offset Up").rect(), last, "it all fits: nothing to scroll");
}

#[test]
fn the_window_fits_a_small_screen() {
    let mut h = app(BOX);
    open_materials(&mut h);
    h.set_size(egui::vec2(1000.0, 640.0));
    h.run();
    let close = h.get_by_role_and_label(Role::Button, "Close").rect();
    assert!(close.right() <= 1000.0 && close.bottom() <= 640.0, "{close:?}");
}

/// What the window looks like, for a person to look at: `OPENARCHISTUDIO_MATERIALS_DUMP=<folder>` writes it, a pattern's list open and
/// the Standard Colors window, in the three looks.
#[test]
fn materials_screenshots() {
    let Ok(folder) = std::env::var("OPENARCHISTUDIO_MATERIALS_DUMP") else { return };
    std::fs::create_dir_all(&folder).unwrap();
    let builds: [(&str, Build); 2] = [("rev", app), ("openarchistudio", openarchistudio)];
    for (profile, build) in builds {
        for (dark, light_canvas, look) in [(false, false, "light"), (true, false, "dark"), (true, true, "dark-ui")] {
            let mut h = build(BOX);
            keep_in(&mut h, &format!("shots-{profile}-{look}"));
            h.state_mut().light_canvas = light_canvas;
            if dark {
                h.ctx.set_theme(egui::Theme::Dark);
            }
            h.run();
            let save = |h: &mut Harness<BimApp>, name: &str| {
                h.run();
                h.render().unwrap().save(std::path::Path::new(&folder).join(format!("materials-{profile}-{name}-{look}.png"))).unwrap();
            };
            open_materials(&mut h);
            press(&mut h, "Brick");
            save(&mut h, "window");
            pick(&mut h, Role::ComboBox, "Surface Background Pattern");
            save(&mut h, "patterns");
            key(&mut h, Key::Escape);
            h.state_mut().load_fill_image("Brick", true, std::path::Path::new(FILL));
            save(&mut h, "image-fill");
            press(&mut h, "New");
            press(&mut h, "Standard Color…");
            type_into(&mut h, "Search by code or name", "red");
            save(&mut h, "colors");
        }
    }
}

#[test]
fn a_material_of_the_project_is_made_a_building_material_and_given_a_priority() {
    let mut h = app(BOX);
    open_materials(&mut h);
    press(&mut h, "Brick");
    assert!(h.query_by_role_and_label(Role::SpinButton, "Intersection priority").is_none(), "a surface has none");
    press(&mut h, "Make Building Material");
    let building = |h: &Harness<BimApp>| h.state().session.model.materials["Brick"].building.clone().unwrap();
    assert_eq!(building(&h).priority, 500);
    // The list says which are building materials, and their priority.
    assert!(h.query_by_label("Brick: building material, priority 500").is_some());
    assert!(h.query_by_label("Brick (Surface): building material, priority 500").is_none());
    let field = h.get_by_role_and_label(Role::SpinButton, "Intersection priority");
    field.focus();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_role_and_label(Role::SpinButton, "Intersection priority").type_text("720");
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(building(&h).priority, 720, "{}", h.state().status.text);
    // Its look is its surface's: one click away.
    press(&mut h, "Brick (Surface)");
    assert!(h.query_by_label("Make Building Material").is_some());
}

#[test]
fn surfaces_opens_a_window_of_that_name_with_the_surfaces_alone() {
    let mut h = app(BOX);
    h.state_mut().run("material", json!({"name": "Brick", "building": {"priority": 700}}));
    let model = h.state().session.model.clone();
    h.state_mut().materials_dialog = Some(crate::materials::MaterialsDialog::surfaces(&model, None));
    h.run();
    assert!(h.query_by_role_and_label(Role::Window, "Surfaces").is_some() || h.query_by_label("Surfaces").is_some());
    assert!(h.query_by_label("Brick").is_none() && h.query_by_label("Brick (Surface)").is_some());
    pick(&mut h, Role::CheckBox, "Surfaces only");
    assert!(h.query_by_label("Brick").is_some() && h.query_by_label("Materials").is_some());
    // Leaving the building materials out picks the surface of the one picked.
    press(&mut h, "Brick");
    pick(&mut h, Role::CheckBox, "Surfaces only");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Name").value().as_deref(), Some("Brick (Surface)"));
}

#[test]
fn building_materials_keeps_a_cut_drawn_in_code_and_shows_each_priority() {
    let mut h = app(BOX);
    h.state_mut().run("material", json!({"name": "Brick", "building": {"priority": 700}}));
    let cut = h.state().session.model.materials["Brick"].cut;
    assert_ne!(cut, openarchistudio_core::model::Pattern::None);
    let model = h.state().session.model.clone();
    h.state_mut().constructions = Some(crate::constructions::Dialog::new(&model).sampled(Some(&"Brick".to_string())));
    h.run();
    assert!(h.query_by_label("700").is_some(), "the number is in the row");
    type_into(&mut h, "Name", "Clay brick");
    press(&mut h, "OK");
    let m = &h.state().session.model.materials["Clay brick"];
    assert_eq!((m.cut, m.building.as_ref().map(|b| b.priority)), (cut, Some(700)));
}

#[test]
fn building_materials_with_none_leads_to_the_projects_materials() {
    let mut h = app(BOX);
    // Imported projects can have a catalogue of surfaces alone.
    h.state_mut().session.model_mut().materials.retain(|_, m| m.building.is_none());
    let model = h.state().session.model.clone();
    h.state_mut().constructions = Some(crate::constructions::Dialog::new(&model));
    h.run();
    press(&mut h, "Choose from Materials…");
    assert!(h.state().constructions.is_none() && h.state().materials_dialog.is_some());
}

#[test]
fn edit_type_tells_building_materials_from_surfaces() {
    let mut h = wide(BOX);
    h.state_mut().run("material", json!({"name": "Brick", "building": {"priority": 700}}));
    let layers = json!([{"function": "structure", "material": "Brick", "thickness": 200},
        {"function": "finish", "material": "Plaster", "thickness": 15}]);
    let id = h.state().session.model.elements.iter().find(|(_, e)| e.category() == "wall").map(|(id, _)| *id).unwrap();
    let wall = h.state().session.model.wall(id).unwrap().type_name.clone();
    h.state_mut().run("type", json!({"category": "wall", "name": wall, "layers": layers}));
    h.state_mut().selection = vec![id];
    h.run();
    press(&mut h, "Edit Type");
    assert!(h.query_by_label("Priority 700").is_some());
    assert!(h.query_by_label("No priority").is_some(), "a surface has none, and the row says so");
}

#[test]
fn building_materials_are_found_by_code_and_by_what_they_are_for() {
    let russian = openarchistudio_core::model::Model::new_in("P", openarchistudio_core::language::Language::Russian);
    let concrete = russian.materials.values().filter_map(|m| m.building.as_ref()).find(|b| b.code == "RC-30").unwrap();
    for query in ["rc-30", "бетон", "светлый монолит"] {
        assert!(crate::constructions::found("Основа", concrete, query), "{query}");
    }
    let mut h = wide(BOX);
    let model = h.state().session.model.clone();
    h.state_mut().constructions = Some(crate::constructions::Dialog::new(&model));
    h.run();
    type_into(&mut h, "Search building materials", "in-20");
    assert!(h.query_by_label("Insulation · rigid foam").is_some(), "by its code");
    assert!(h.query_by_label("Concrete · reinforced").is_none());
    text_field(&h, "Search building materials").focus();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.key_press(Key::Delete);
    h.run();
    assert!(h.query_by_label("Concrete · reinforced").is_some(), "all of them again");
    h.get_by_role_and_label(Role::ComboBox, "Classification").click();
    h.run();
    press(&mut h, "Glazing");
    assert!(h.query_by_label("Glazing · clear pane").is_some() && h.query_by_label("Concrete · reinforced").is_none());
}

#[test]
fn building_materials_shows_whole_names_beside_their_codes() {
    // The longest names are not in English.
    let italian = openarchistudio_core::model::Model::new_in("Casa", openarchistudio_core::language::Language::Italian);
    let long = "Muratura · mattone faccia a vista · MS-10".to_string();
    let mut h = wide(BOX);
    *h.state_mut().session.model_mut() = italian.clone();
    h.state_mut().lang = crate::lang::Lang::Italian;
    // The window takes in the project and the language before the dialog opens.
    h.run();
    h.state_mut().constructions = Some(crate::constructions::Dialog::new(&italian).sampled(Some(&long)));
    h.run();
    let row = h.get_by_label("Muratura · mattone faccia a vista").rect().width();
    let font = egui::TextStyle::Button.resolve(&h.ctx.global_style());
    for (name, m) in italian.materials.iter().filter(|(_, m)| m.building.is_some()) {
        let code = &m.building.as_ref().unwrap().code;
        let short = name.strip_suffix(&format!(" · {code}")).unwrap_or(name);
        let wide = h.ctx.fonts_mut(|f| f.layout_no_wrap(short.into(), font.clone(), egui::Color32::BLACK).size().x);
        assert!(wide + 8.0 <= row, "{short} is {wide} wide, its row {row}");
    }
    let Some(folder) = std::env::var_os("OPENARCHISTUDIO_MATERIALS_DUMP").map(std::path::PathBuf::from) else { return };
    for (theme, look) in [(egui::Theme::Light, "light"), (egui::Theme::Dark, "dark")] {
        h.ctx.set_theme(theme);
        h.run();
        h.render().unwrap().save(folder.join(format!("building-materials-italian-{look}.png"))).unwrap();
    }
}

#[test]
fn edit_type_searches_the_catalogue_for_a_layer() {
    let mut h = wide(BOX);
    let id = h.state().session.model.elements.iter().find(|(_, e)| e.category() == "wall").map(|(id, _)| *id).unwrap();
    let wall = h.state().session.model.wall(id).unwrap().type_name.clone();
    let layers = json!([{"function": "structure", "material": "Brick", "thickness": 200}]);
    h.state_mut().run("type", json!({"category": "wall", "name": wall, "layers": layers}));
    h.state_mut().selection = vec![id];
    h.run();
    press(&mut h, "Edit Type");
    h.get_by_role_and_label(Role::ComboBox, "Material").click();
    h.run();
    type_into(&mut h, "Search materials", "ms-20");
    press(&mut h, "Masonry · hollow block · MS-20  ·  620");
    press(&mut h, "OK");
    assert_eq!(h.state().session.model.types.wall[&wall].layers[0].material, "Masonry · hollow block · MS-20");
}

/// The windows that tell building materials from surfaces, light and dark: `OPENARCHISTUDIO_MATERIALS_DUMP` names the folder.
#[test]
fn pictures_of_the_material_windows() {
    let Some(folder) = std::env::var_os("OPENARCHISTUDIO_MATERIALS_DUMP") else { return };
    let folder = std::path::PathBuf::from(folder);
    for (dark, look) in [(false, "light"), (true, "dark")] {
        let mut h = wide(BOX);
        if dark {
            h.ctx.set_theme(egui::Theme::Dark);
        }
        let shot = |h: &mut Harness<BimApp>, name: &str| {
            h.run();
            h.render().unwrap().save(folder.join(format!("{name}-{look}.png"))).unwrap();
        };
        let mut empty = h.state().session.model.as_ref().clone();
        empty.materials.retain(|_, m| m.building.is_none());
        h.state_mut().constructions = Some(crate::constructions::Dialog::new(&empty));
        shot(&mut h, "building-materials-none");
        h.state_mut().constructions = None;
        for (name, priority) in [("Brick", 700), ("Concrete", 900), ("Insulation", 300)] {
            h.state_mut().run("material", json!({"name": name, "building": {"priority": priority}}));
        }
        let model = h.state().session.model.clone();
        h.state_mut().constructions = Some(crate::constructions::Dialog::new(&model));
        shot(&mut h, "building-materials");
        h.state_mut().constructions =
            Some(crate::constructions::Dialog::new(&model).sampled(Some(&"Concrete · reinforced · RC-10".to_string())));
        shot(&mut h, "building-materials-catalogue");
        h.state_mut().constructions = None;
        open_materials(&mut h);
        press(&mut h, "Brick");
        shot(&mut h, "materials");
        pick(&mut h, Role::CheckBox, "Surfaces only");
        shot(&mut h, "surfaces");
        h.state_mut().materials_dialog = None;
        let id = model.elements.iter().find(|(_, e)| e.category() == "wall").map(|(id, _)| *id).unwrap();
        let wall = model.wall(id).unwrap().type_name.clone();
        let layers = json!([{"function": "structure", "material": "Brick", "thickness": 200},
            {"function": "finish", "material": "Plaster", "thickness": 15}]);
        h.state_mut().run("type", json!({"category": "wall", "name": wall, "layers": layers}));
        h.state_mut().selection = vec![id];
        h.run();
        press(&mut h, "Edit Type");
        shot(&mut h, "edit-type");
        h.get_all_by_role_and_label(Role::ComboBox, "Material").next().unwrap().click();
        shot(&mut h, "edit-type-list");
    }
}
