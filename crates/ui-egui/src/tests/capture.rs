//! Pictures of the window for agents (`capture.rs`), asked for over the control port as an agent asks: the main window, its
//! parts by name, a dialog, and a window of the app's own, which is drawn on a card of the test's.

use super::control::{ask, controlled, request};
use super::*;
use eframe::egui_wgpu::{RenderState, RendererOptions};
use egui::{Context, ImmediateViewport, RawInput, Rect, ViewportId, ViewportInfo};
use std::cell::RefCell;

/// A picture as it came: its size, and its pixels row by row.
struct Picture {
    size: [usize; 2],
    pixels: Vec<[u8; 4]>,
}

impl Picture {
    fn of(reply: &Value) -> Picture {
        let bytes = openarchistudio_core::texture::unbase64(reply["pngBase64"].as_str().unwrap()).unwrap();
        let image = image::load_from_memory(&bytes).unwrap().to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        assert_eq!((json!(size[0]), json!(size[1])), (reply["width"].clone(), reply["height"].clone()));
        Picture { size, pixels: image.pixels().map(|p| p.0).collect() }
    }

    fn cut(&self, x: usize, y: usize, w: usize, h: usize) -> Vec<[u8; 4]> {
        self.pixels.chunks(self.size[0]).skip(y).take(h).flat_map(|row| row[x..x + w].to_vec()).collect()
    }

    fn colours(&self) -> usize {
        self.pixels.iter().collect::<std::collections::HashSet<_>>().len()
    }
}

/// The pictures an agent gets for each of `shots`, or the errors.
fn shoot(h: &mut Harness<BimApp>, shots: &[Value]) -> Vec<Value> {
    let lines = shots.iter().map(|shot| {
        let mut body = shot.clone();
        body["op"] = json!("screenshot");
        request(h, body)
    });
    let lines = lines.collect();
    ask(h, lines)
}

fn one(reply: &Value) -> &Value {
    let pictures = reply["ok"]["pictures"].as_array().unwrap_or_else(|| panic!("no pictures: {reply}"));
    assert_eq!(pictures.len(), 1);
    &pictures[0]
}

fn windows(h: &mut Harness<BimApp>) -> Value {
    let line = request(h, json!({"op": "windows"}));
    ask(h, vec![line]).remove(0)["ok"].clone()
}

fn part<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["parts"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap_or_else(|| panic!("no {name} in {list}"))
}

fn rect(part: &Value) -> [usize; 4] {
    let n = |i: usize| part["rect"][i].as_f64().unwrap() as usize;
    [n(0), n(1), n(2), n(3)]
}

#[test]
fn an_agent_sees_the_window_whole_and_each_part_it_lists_as_it_stands_in_it() {
    let (mut h, _file) = controlled("capture-parts");
    let list = windows(&mut h);
    assert_eq!((&list["windows"], &list["pixels_per_point"]), (&json!(1), &json!(1.0)));
    let kinds: Vec<(&str, &str)> =
        list["parts"].as_array().unwrap().iter().map(|p| (p["kind"].as_str().unwrap(), p["name"].as_str().unwrap())).collect();
    for expected in [
        ("window", "window"),
        ("bar", "title bar"),
        ("bar", "toolbars"),
        ("bar", "status bar"),
        ("palette", "Properties"),
        ("palette", "Project Browser"),
        ("view", "Level 1"),
    ] {
        assert!(kinds.contains(&expected), "{expected:?} in {kinds:?}");
    }
    assert_eq!(part(&list, "Level 1")["active"], json!(true));
    let names = ["title bar", "toolbars", "status bar", "Properties", "Project Browser", "Level 1"];
    let shots: Vec<Value> = std::iter::once(json!({})).chain(names.iter().map(|n| json!({"of": n}))).collect();
    let replies = shoot(&mut h, &shots);
    let whole = Picture::of(one(&replies[0]));
    assert_eq!(whole.size, [1280, 800]);
    assert!(whole.colours() > 50, "the window is drawn: {} colours", whole.colours());
    for (name, reply) in names.iter().zip(&replies[1..]) {
        assert_eq!(one(reply)["name"], json!(name));
        let picture = Picture::of(one(reply));
        let [x, y, w, height] = rect(part(&list, name));
        assert_eq!(picture.size, [w, height], "{name}");
        assert!(picture.pixels == whole.cut(x, y, w, height), "{name} is what the window shows there");
    }
}

#[test]
fn a_picture_shows_what_the_agent_has_just_done_and_changes_nothing() {
    let (mut h, _file) = controlled("capture-after");
    let lines = vec![
        request(&h, json!({"op": "screenshot", "of": "view"})),
        request(&h, json!({"op": "execute", "command": "wall", "params": {"points": [[1000, 3000], [7000, 3000]]}})),
        request(&h, json!({"op": "screenshot", "of": "view", "wait_ms": 50})),
    ];
    let replies = ask(&mut h, lines);
    let (before, after) = (Picture::of(one(&replies[0])), Picture::of(one(&replies[2])));
    assert_eq!(before.size, after.size);
    assert!(before.pixels != after.pixels, "the new wall is on the picture");
    // A picture is only looking: an agent the user lets only read may take one, and the project stays as it was.
    h.state_mut().agents.edit = false;
    let kept = Arc::clone(&h.state().session.model);
    let line = request(&h, json!({"op": "screenshot", "read_only": true}));
    assert_eq!(Picture::of(one(&ask(&mut h, vec![line])[0])).size, [1280, 800]);
    assert!(Arc::ptr_eq(&kept, &h.state().session.model));
}

#[test]
fn an_area_and_a_size_are_kept_to_and_a_name_nothing_has_is_answered_with_those_there_are() {
    let (mut h, _file) = controlled("capture-area");
    let replies = shoot(
        &mut h,
        &[
            json!({}),
            json!({"area": [100, 50, 200, 120]}),
            json!({"max_size": 320}),
            json!({"of": "nothing of the kind"}),
            json!({"of": "status bar", "area": [0, 5000, 10, 10]}),
            json!({"of": "dialog"}),
        ],
    );
    let whole = Picture::of(one(&replies[0]));
    let area = Picture::of(one(&replies[1]));
    assert_eq!(area.size, [200, 120]);
    assert!(area.pixels == whole.cut(100, 50, 200, 120));
    let small = Picture::of(one(&replies[2]));
    assert_eq!((small.size, &one(&replies[2])["pixels_per_point"]), ([320, 200], &json!(0.25)));
    assert!(small.colours() > 50);
    let unknown = replies[3]["error"].as_str().unwrap();
    assert!(unknown.contains("`nothing of the kind`") && unknown.contains("`Properties`") && unknown.contains("`dialog`"), "{unknown}");
    assert!(replies[4]["error"].as_str().unwrap().contains("outside `status bar`"), "{}", replies[4]);
    assert_eq!(replies[5]["error"], json!("no dialog is open"));
}

#[test]
fn an_open_dialog_is_listed_and_pictured_by_itself_and_is_gone_once_closed() {
    let (mut h, _file) = controlled("capture-dialog");
    let wall = h.state().session.model.elements.iter().find(|(_, e)| e.category() == "wall").map(|(id, _)| *id).unwrap();
    h.state_mut().selection = vec![wall];
    h.state_mut().edit_type();
    h.run();
    let list = windows(&mut h);
    let dialog = part(&list, "Type Properties");
    assert_eq!((&dialog["kind"], &dialog["window"]), (&json!("dialog"), &json!(0)), "the harness draws it in the main window");
    let [x, y, w, height] = rect(dialog);
    let replies = shoot(&mut h, &[json!({}), json!({"of": "dialog"}), json!({"of": "type properties"})]);
    let (whole, front) = (Picture::of(one(&replies[0])), Picture::of(one(&replies[1])));
    assert_eq!(front.size, [w, height]);
    assert!(front.pixels == whole.cut(x, y, w, height));
    assert!(front.pixels == Picture::of(one(&replies[2])).pixels, "by its title, in any case of its letters");
    key(&mut h, Key::Escape);
    assert_eq!(shoot(&mut h, &[json!({"of": "dialog"})])[0]["error"], json!("no dialog is open"));
}

#[test]
fn a_minimized_window_says_so_at_once() {
    let (mut h, _file) = controlled("capture-minimized");
    h.input_mut().viewports.entry(ViewportId::ROOT).or_default().minimized = Some(true);
    let began = std::time::Instant::now();
    let reply = shoot(&mut h, &[json!({})]).remove(0);
    assert!(reply["error"].as_str().unwrap().contains("minimized"), "{reply}");
    assert!(began.elapsed() < std::time::Duration::from_secs(5));
}

thread_local! {
    /// The card the windows of this test are drawn on.
    static CARD: RefCell<Option<RenderState>> = const { RefCell::new(None) };
}

/// Each window of the app's own runs its frame inside the main window's, and its letters go to the card, as in eframe.
fn windows_on_the_card(ctx: &Context, viewport: ImmediateViewport<'_>) {
    let ImmediateViewport { ids, builder, mut viewport_ui_cb } = viewport;
    let size = builder.inner_size.unwrap_or(vec2(400.0, 300.0));
    let stands = Rect::from_min_size(builder.position.unwrap_or(Pos2::ZERO), size);
    let mut input = RawInput {
        viewport_id: ids.this,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        focused: true,
        time: Some(ctx.input(|i| i.time)),
        ..RawInput::default()
    };
    let info = ViewportInfo { inner_rect: Some(stands), outer_rect: Some(stands), focused: Some(true), ..ViewportInfo::default() };
    input.viewports.insert(ids.this, info);
    let mut out = ctx.run_ui(input, |ui| viewport_ui_cb(ui));
    CARD.with(|c| {
        if let Some(card) = &*c.borrow() {
            let mut renderer = card.renderer.write();
            for (id, deltas) in &out.textures_delta.set {
                for delta in deltas {
                    renderer.update_texture(&card.device, &card.queue, *id, delta);
                }
            }
        }
    });
    out.textures_delta.clear();
}

#[test]
fn a_dialog_in_a_window_of_its_own_is_drawn_from_its_own_shapes_and_all_gives_every_window() {
    let card = egui_kittest::wgpu::create_render_state(egui_kittest::wgpu::default_wgpu_setup(), RendererOptions::PREDICTABLE);
    let mut s = Session::new();
    s.script(BOX).unwrap();
    s.mark_saved();
    let mut app = BimApp::new(s);
    app.compact = true;
    app.use_graphics_card(&card);
    app.use_control(crate::control::Control::start(0, None).unwrap());
    let mut h = Harness::builder()
        .with_size([1280.0, 800.0])
        .with_max_steps(32)
        .renderer(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(card.clone()))
        .build_ui_state(|ui, app: &mut BimApp| app.show(ui), app);
    h.run();
    CARD.with(|c| *c.borrow_mut() = Some(card));
    Context::set_immediate_viewport_renderer(windows_on_the_card);
    h.ctx.set_embed_viewports(false);
    h.run();
    let wall = h.state().session.model.elements.iter().find(|(_, e)| e.category() == "wall").map(|(id, _)| *id).unwrap();
    h.state_mut().selection = vec![wall];
    h.state_mut().edit_type();
    h.run();
    let list = windows(&mut h);
    let dialog = part(&list, "Type Properties");
    assert_eq!((&dialog["kind"], &dialog["window"], &list["windows"]), (&json!("dialog"), &json!(1), &json!(2)));
    let [_, _, w, height] = rect(dialog);
    let replies = shoot(&mut h, &[json!({"of": "dialog"}), json!({"of": "all"}), json!({"of": "dialog", "max_size": 100})]);
    let own = Picture::of(one(&replies[0]));
    assert!(own.size[0].abs_diff(w) <= 1 && own.size[1].abs_diff(height) <= 1, "{:?} for {w} x {height}", own.size);
    assert!(own.colours() > 20, "its fields and letters are drawn: {} colours", own.colours());
    let ground = h.ctx.global_style().visuals.window_fill.to_array();
    let bare = own.pixels.iter().filter(|p| **p == ground).count();
    assert!(bare * 10 > own.pixels.len(), "on the dialog's ground: {bare} of {}", own.pixels.len());
    let all = replies[1]["ok"]["pictures"].as_array().unwrap();
    assert_eq!(all.iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["window", "Type Properties"]);
    assert_eq!(Picture::of(&all[0]).size, [1280, 800]);
    assert!(Picture::of(&all[1]).pixels == own.pixels);
    assert!(Picture::of(one(&replies[2])).size.iter().max() == Some(&100));
    CARD.with(|c| *c.borrow_mut() = None);
}
