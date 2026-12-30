//! A benchmark of the real window (`openarchistudio --bench SCENARIO`): a scenario of steps a user takes (open a file, wait for it,
//! zoom and pan the plan, open the 3D view and orbit it, take a screenshot), driven through egui's raw input as the user's
//! wheel and mouse are, with every frame of the window timed. What a headless test measures is the core's work alone; this
//! is what the user waits for: the frames the window shows, on its own thread, with the card, the workers and the
//! compositor as they are.
//!
//! A scenario is a text file, a step a line (`#` begins a comment):
//!
//! ```text
//! open /path/to/tower.arch     open a project, as File > Open does
//! wait 600                     until nothing is being made (the open, a plan, the 3D scene) for a few frames, at most 600 s
//! zoom in 10                   ten notches of the wheel over the middle of the view, a frame apart (`out` the other way)
//! pan 400 0 20                 a middle-button drag 400 px right over 20 frames
//! drag 700 0 950 0 60          a primary drag between two plan points in mm over 60 frames
//! drag_ui 720 300 800 300 15   a primary drag in window points, e.g. a dock divider
//! view 3d                      the default 3D view (`view plan` the first plan)
//! orbit 60                     Shift and the middle button dragged 6 px a frame for 60 frames
//! view level Level 2           the plan of the level of that name (`view section`, `view elevation`: the first in id order)
//! hover 200 0 40               the pointer moved 200 px right over 40 frames, no button held: what drafting does between clicks
//! key Ctrl+Shift+G             a key pressed, with its modifiers (`key Escape`, `key W`)
//! text Timber                  text entered into the focused field
//! click                        the primary button pressed and let go where the pointer is
//! idle 2                       two seconds of frames with nothing asked
//! rest 8                       leave repaint scheduling to the application for eight seconds
//! view 100018                  open a specific saved view, sheet or schedule by project id
//! select wall                  every element of a category selected (`select 100003 100004` those ids)
//! action Zoom to Fit           an action of Keyboard Shortcuts done, by its name or its id (`action ui.view.zoom_fit`)
//! click 640 520                a primary click at that point of the window, in points (`rclick` the secondary button)
//! hover 700 500                the pointer moved there, nothing pressed
//! screenshot /tmp/plan.png     the window as it shows now
//! fly_from 0 0 1600 0 9000 1600   enter flight at eye XYZ looking at target XYZ (mm)
//! fly 90 3000 0 0 45 0         frames, total forward/right/up mm and yaw/pitch degrees, at a fixed simulation step
//! land                         leave flight and restore picking
//! quit
//! ```
//!
//! OPENARCHISTUDIO_GPU_PROFILE=1 adds asynchronous GPU timestamps where supported. Samples are tagged at submission.
//! The report (`--bench-out FILE`, JSON) has each step's time, its frames' times (the time between frames, which holds
//! everything the user waits for, and the window's own work in the frame), the memory the process had allocated and the
//! longest frame; a summary goes to standard error as each step ends. A successful wait records the current view, selection,
//! undo depth and unsaved state, plus the time until the first frame in its stable run.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Context, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Vec2, vec2};
use openarchistudio_core::geom::P2;
use serde_json::{Value, json};

use crate::BimApp;

/// How many frames in a row nothing may be in the making for a wait to end.
const SETTLED_FRAMES: u32 = 5;

/// Phase timings for worker jobs, separate from the window and GPU frame times.
pub(crate) fn phases() -> impl FnMut(&str) {
    let enabled = std::env::var("OPENARCHISTUDIO_GPU_PROFILE").is_ok_and(|v| v == "1");
    let mut start = Instant::now();
    move |phase| {
        if enabled {
            eprintln!("profile: {phase} {:.2} ms", start.elapsed().as_secs_f64() * 1000.);
            start = Instant::now();
        }
    }
}

/// One step of a scenario.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Open(PathBuf),
    Wait(Duration),
    Zoom {
        notches: u32,
        inward: bool,
    },
    Pan {
        dx: f32,
        dy: f32,
        frames: u32,
    },
    DragUi {
        from: Pos2,
        to: Pos2,
        frames: u32,
    },
    Drag {
        from: P2,
        to: P2,
        frames: u32,
    },
    View3d,
    ViewPlan,
    /// The plan of the level of this name.
    ViewLevel(String),
    ViewId(u64),
    /// The first section (or elevation, with `true`) in id order.
    ViewSection(bool),
    Orbit(u32),
    FlyFrom {
        eye: [f64; 3],
        target: [f64; 3],
    },
    Fly {
        frames: u32,
        travel: [f64; 3],
        yaw: f64,
        pitch: f64,
    },
    Land,
    /// The pointer moved by `dx`, `dy` over `frames` frames, no button held.
    Hover {
        dx: f32,
        dy: f32,
        frames: u32,
    },
    /// A key pressed and let go, with its modifiers.
    Key(egui::Key, Modifiers),
    Tap(Modifiers),
    Text(String),
    /// The primary button pressed and let go where the pointer is.
    Click,
    Idle(Duration),
    Rest(Duration),
    /// Every element of a category, or these ids.
    Select(String),
    /// An action of Keyboard Shortcuts, by its id.
    Action(crate::shortcuts::ActionId),
    /// A click at this point of the view, with the secondary button or not.
    ClickAt {
        at: Pos2,
        secondary: bool,
    },
    /// The pointer moved to this point of the view.
    HoverAt(Pos2),
    Screenshot(PathBuf),
    /// A command run as the window runs one, by its id and its parameters: an edit, whose views the next `wait` waits for.
    Command(String, Value),
    Quit,
}

/// A scenario read from its text: an error names the line that isn't a step.
pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(w, r)| (w, r.trim()));
        let bad = |why: &str| format!("line {}: `{line}`: {why}", n + 1);
        let numbers = |want: usize| -> Result<Vec<f64>, String> {
            let v: Vec<f64> = rest.split_whitespace().map(str::parse).collect::<Result<_, _>>().map_err(|_| bad("numbers expected"))?;
            if v.len() != want || v.iter().any(|x| !x.is_finite() || x.abs() > 1e6) {
                return Err(bad(&format!("{want} numbers expected")));
            }
            Ok(v)
        };
        let count = |x: f64| -> Result<u32, String> {
            if (1.0..=100_000.0).contains(&x) && x.fract() == 0.0 { Ok(x as u32) } else { Err(bad("a count from 1 to 100000 expected")) }
        };
        let seconds = |x: f64| -> Result<Duration, String> {
            if (0.0..=86_400.0).contains(&x) { Ok(Duration::from_secs_f64(x)) } else { Err(bad("seconds from 0 to 86400 expected")) }
        };
        out.push(match word {
            "open" if !rest.is_empty() => Step::Open(PathBuf::from(rest)),
            "screenshot" if !rest.is_empty() => Step::Screenshot(PathBuf::from(rest)),
            "wait" if rest.is_empty() => Step::Wait(Duration::from_secs(3600)),
            "wait" => Step::Wait(seconds(numbers(1)?[0])?),
            "idle" => Step::Idle(seconds(numbers(1)?[0])?),
            "rest" => Step::Rest(seconds(numbers(1)?[0])?),
            "zoom" => {
                let (way, n) = rest.split_once(char::is_whitespace).map_or((rest, "1"), |(w, n)| (w, n.trim()));
                let inward = match way {
                    "in" => true,
                    "out" => false,
                    _ => return Err(bad("`zoom in N` or `zoom out N`")),
                };
                Step::Zoom { notches: count(n.parse().map_err(|_| bad("a count expected"))?)?, inward }
            }
            "drag_ui" => {
                let v = numbers(5)?;
                Step::DragUi {
                    from: Pos2::new(v[0] as f32, v[1] as f32),
                    to: Pos2::new(v[2] as f32, v[3] as f32),
                    frames: count(v[4])?,
                }
            }
            "drag" => {
                let v = numbers(5)?;
                Step::Drag { from: P2(v[0], v[1]), to: P2(v[2], v[3]), frames: count(v[4])? }
            }
            "pan" => {
                let v = numbers(3)?;
                Step::Pan { dx: v[0] as f32, dy: v[1] as f32, frames: count(v[2])? }
            }
            "orbit" => Step::Orbit(count(numbers(1)?[0])?),
            "fly_from" => {
                let v = numbers(6)?;
                let (eye, target) = ([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
                if eye == target { return Err(bad("eye and target must differ")); }
                Step::FlyFrom { eye, target }
            }
            "fly" => {
                let v = numbers(6)?;
                Step::Fly { frames: count(v[0])?, travel: [v[1], v[2], v[3]], yaw: v[4], pitch: v[5] }
            }
            "land" if rest.is_empty() => Step::Land,
            "view" if rest == "3d" => Step::View3d,
            "view" if rest == "plan" => Step::ViewPlan,
            "view" if rest == "section" => Step::ViewSection(false),
            "view" if rest == "elevation" => Step::ViewSection(true),
            "view" if rest.starts_with("level ") => Step::ViewLevel(rest["level ".len()..].trim().to_string()),
            "view" => Step::ViewId(rest.parse().map_err(|_| bad("a view id expected"))?),
            "hover" if rest.split_whitespace().count() != 2 => {
                let v = numbers(3)?;
                Step::Hover { dx: v[0] as f32, dy: v[1] as f32, frames: count(v[2])? }
            }
            "key" if matches!(rest, "Ctrl" | "Ctrl+Alt") => Step::Tap(Modifiers { ctrl:true, command:true, alt:rest=="Ctrl+Alt", ..Modifiers::NONE }),
            "key" if !rest.is_empty() => {
                let Ok(c) = crate::shortcuts::parse_binding(rest) else {
                    return Err(bad("a key such as Escape, W or Ctrl+G expected"));
                };
                let modifiers = Modifiers { ctrl: c.ctrl, command: c.ctrl, shift: c.shift, alt: c.alt, mac_cmd: c.meta };
                Step::Key(c.key, modifiers)
            }
            "text" if !rest.is_empty() => Step::Text(rest.to_string()),
            "click" if rest.is_empty() => Step::Click,
            "command" if !rest.is_empty() => {
                let (id, params) = rest.split_once(char::is_whitespace).map_or((rest, "{}"), |(id, p)| (id, p.trim()));
                let params: Value = serde_json::from_str(params).map_err(|e| bad(&format!("its parameters aren't JSON: {e}")))?;
                Step::Command(id.to_string(), params)
            }
            "quit" if rest.is_empty() => Step::Quit,
            "select" if !rest.is_empty() => Step::Select(rest.to_string()),
            "hover" => {
                let v = numbers(2)?;
                Step::HoverAt(Pos2::new(v[0] as f32, v[1] as f32))
            }
            "click" | "rclick" => {
                let v = numbers(2)?;
                Step::ClickAt { at: Pos2::new(v[0] as f32, v[1] as f32), secondary: word == "rclick" }
            }
            "action" if !rest.is_empty() => {
                Step::Action(crate::shortcuts::resolve_action(rest).ok_or_else(|| bad("an action of Keyboard Shortcuts expected"))?)
            }
            _ => {
                return Err(bad(
                    "not a step: open, wait, zoom, pan, drag, drag_ui, view, orbit, fly_from, fly, land, hover, key, text, action, click, rclick, select, idle, rest, screenshot, command or quit",
                ));
            }
        });
    }
    Ok(out)
}

/// A frame as the benchmark saw it.
#[derive(Clone, Copy, Debug)]
struct Frame {
    /// From the start of the frame before to the start of this one: what the user waited for it.
    interval: f64,
    /// What the window's own pass took, by eframe's count (the frame before's).
    cpu: f64,
    /// What the process held in memory, bytes ([`resident`]).
    memory: Option<usize>,
}

/// A step done, for the report.
struct Done {
    /// State observed after a wait, when any previous command has reached the screen.
    settled: Option<Value>,
    /// Time from Open to the first completed window frame showing that project's plan.
    first_plan_ms: Option<f64>,
    step: String,
    seconds: f64,
    frames: Vec<Frame>,
    note: Option<String>,
    /// Frames whose surface wgpu couldn't give during the step (`pacing::surface_failures`): dropped on a swap chain that timed out.
    surface_failures: u64,
}

/// A scenario being run on a window.
pub struct Bench {
    pub(crate) flight: Option<(crate::fly::Keys, egui::Vec2)>,
    gpu: Vec<crate::gpu::timing::Sample>,
    steps: Vec<Step>,
    at: usize,
    /// When the step under way began, its frames, and how far through it is (wheel notches, drag frames).
    began: Instant,
    frames: Vec<Frame>,
    progress: u32,
    settled: u32,
    plan_drawings: usize,
    last_plan: std::sync::Weak<openarchistudio_core::render::Drawing>,
    /// The frame before's start.
    last: Option<Instant>,
    done: Vec<Done>,
    opening_plan: Option<(usize, Instant, std::sync::Weak<openarchistudio_core::model::Model>)>,
    out: Option<PathBuf>,
    /// What the step wants of this frame's input, put in by [`Bench::input`].
    events: Vec<Event>,
    /// Where the pointer is, in points: the middle of the view, once the window is laid out.
    pointer: Option<Pos2>,
    /// A screenshot asked for, to be written where.
    shot: Option<PathBuf>,
    started: Instant,
    /// What measures the process's memory: the core's meter, where the app installed one.
    memory: fn() -> Option<usize>,
    pub(crate) finished: bool,
    /// The count of frames without a surface when the step under way began.
    failures: u64,
}

impl Bench {
    pub fn new(steps: Vec<Step>, out: Option<PathBuf>) -> Bench {
        let now = Instant::now();
        Bench {
            gpu: Vec::new(),
            steps,
            at: 0,
            began: now,
            frames: Vec::new(),
            progress: 0,
            flight: None,
            settled: 0,
            plan_drawings: 0,
            last_plan: std::sync::Weak::new(),
            last: None,
            done: Vec::new(),
            opening_plan: None,
            out,
            events: Vec::new(),
            pointer: None,
            shot: None,
            started: now,
            memory: resident,
            finished: false,
            failures: crate::pacing::surface_failures(),
        }
    }

    /// The scenario at `path`, with its report to go to `out`.
    pub fn read(path: &Path, out: Option<PathBuf>) -> Result<Bench, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Bench::new(parse(&text).map_err(|e| format!("{}: {e}", path.display()))?, out))
    }

    /// This frame's input: what the step under way does with the wheel and the mouse, and the screenshot it waits for.
    pub(crate) fn input(&mut self, raw: &mut RawInput) {
        if let Some(path) = &self.shot {
            for e in &raw.events {
                // Its own: an agent's comes with what it is waited for by (`capture.rs`).
                if let Event::Screenshot { image, user_data, .. } = e
                    && user_data.data.is_none()
                {
                    let [w, h] = image.size;
                    let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                    let note = match openarchistudio_core::render::rgba_png(w as u32, h as u32, &rgba)
                        .and_then(|png| std::fs::write(path, png).map_err(|e| e.to_string()))
                    {
                        Ok(()) => format!("{} ({w} x {h})", path.display()),
                        Err(e) => format!("not written: {e}"),
                    };
                    self.finish(Some(note));
                    // Encoding belongs to the screenshot, not the next
                    // gesture's first frame interval.
                    self.last = None;
                    break;
                }
            }
        }
        // The script supplies the whole pointer gesture, including release.
        // A background benchmark has no OS focus, unlike a real drag on the
        // canvas. Feed the same focus state to egui without raising the window.
        raw.focused = true;
        raw.events.append(&mut self.events);
    }

    /// Runs the step under way for this frame, on the window, before its pass.
    pub(crate) fn step(&mut self, app: &mut BimApp, ctx: &Context, cpu: f32) {
        self.flight = None;
        if let Some(gpu) = &mut app.card.gpu {
            gpu.profile_step(self.at, &mut self.gpu);
        }
        let now = Instant::now();
        if let Some(last) = self.last {
            let memory = (self.memory)();
            self.frames.push(Frame { interval: (now - last).as_secs_f64(), cpu: f64::from(cpu), memory });
        }
        self.last = Some(now);
        // The previous frame has finished. Loading can span many frames with the
        // previous project still visible. Do not count those, or wait for all workers.
        if let Some((index, start, previous)) = &self.opening_plan
            && !app.opening_busy()
            && !previous.ptr_eq(&std::sync::Arc::downgrade(&app.session.model))
            && let crate::Sheet::Plan(level) = app.sheet
            && (app.canvas.drawing.shows_plan_of(&app.session.model, level) || app.canvas.drawing.shows_plan_of(&app.session.seen(), level))
        {
            self.done[*index].first_plan_ms = Some(now.duration_since(*start).as_secs_f64() * 1000.);
            self.opening_plan = None;
        }
        if let Some(plan) = app.canvas.drawing.shown_drawing()
            && !self.last_plan.ptr_eq(&std::sync::Arc::downgrade(&plan))
        {
            self.last_plan = std::sync::Arc::downgrade(&plan);
            self.plan_drawings += 1;
        }
        // Unlike idle (continuous frame cost), rest measures unsolicited
        // frames. Only wake once at the deadline to advance the scenario.
        if let Some(Step::Rest(duration)) = self.steps.get(self.at)
            && let Some(left) = duration.checked_sub(now - self.began)
            && !left.is_zero()
        {
            ctx.request_repaint_after(left);
            return;
        }
        ctx.request_repaint();
        let centre = ctx.content_rect().center() + vec2(0.0, 40.0);
        let pointer = *self.pointer.get_or_insert(centre);
        let Some(step) = self.steps.get(self.at).cloned() else {
            if !self.finished {
                self.finished = true;
                self.report();
                // A scenario's edits are dropped, as Don't Save drops them: a window left asking whether to save them never quit.
                app.retire_autosave();
                app.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        };
        let elapsed = now - self.began;
        match step {
            Step::Open(path) => {
                let previous = std::sync::Arc::downgrade(&app.session.model);
                let opened = app.open_path(&path);
                self.opening_plan = opened.then_some((self.done.len(), now, previous));
                self.finish(Some(if opened { format!("{} opened", path.display()) } else { format!("{} not opened", path.display()) }));
            }
            Step::Wait(most) => {
                self.settled = if app.settled() { self.settled + 1 } else { 0 };
                if self.settled >= SETTLED_FRAMES {
                    // The extra frames verify readiness. Do not charge the user for them.
                    let tail: f64 = self.frames.iter().rev().take((SETTLED_FRAMES - 1) as usize).map(|f| f.interval).sum();
                    let ready_ms = (elapsed.as_secs_f64() - tail).max(0.0) * 1000.0;
                    self.finish(None);
                    if let Some(done) = self.done.last_mut() {
                        done.settled = Some(json!({
                            "ready_ms": ready_ms,
                            "plan_drawings": self.plan_drawings,
                            "plan_rect": [app.canvas.rect.left(), app.canvas.rect.top(), app.canvas.rect.width(), app.canvas.rect.height()],
                            "view": format!("{:?}", app.sheet),
                            "selected": app.selection.len(),
                            "selected_ids": &app.selection,
                            "undo_depth": app.session.undo_len(),
                            "dirty": app.dirty(),
                        }));
                    }
                } else if elapsed > most {
                    self.finish(Some(format!("still busy after {} s", most.as_secs())));
                }
            }
            Step::Zoom { notches, inward } => {
                self.events.push(Event::PointerMoved(pointer));
                if self.progress < notches {
                    let y = if inward { 1.0 } else { -1.0 };
                    self.events.push(Event::MouseWheel {
                        unit: MouseWheelUnit::Line,
                        delta: vec2(0.0, y),
                        modifiers: Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                    });
                    self.progress += 1;
                } else {
                    self.finish(None);
                }
            }
            Step::DragUi { from, to, frames } => {
                self.drag(from, (to - from) / frames as f32, frames, PointerButton::Primary, Modifiers::NONE);
            }
            Step::Drag { from, to, frames } => {
                let (a, b) = (app.screen(from), app.screen(to));
                self.drag(a, (b - a) / frames as f32, frames, PointerButton::Primary, Modifiers::NONE);
            }
            Step::Pan { dx, dy, frames } => {
                self.drag(pointer, vec2(dx, dy) / frames as f32, frames, PointerButton::Middle, Modifiers::NONE)
            }
            Step::Orbit(frames) => self.drag(pointer, vec2(6.0, 0.0), frames, PointerButton::Middle, Modifiers::SHIFT),
            Step::FlyFrom { eye, target } => {
                if app.orbit.fly.is_none() {
                    app.toggle_fly();
                }
                if let (Some(cam), Some(_)) = (app.orbit.camera, app.orbit.fly) {
                    app.orbit.camera =
                        Some(openarchistudio_core::view3d::Camera::at(eye, target, cam.lens.unwrap_or(35.), cam.width, cam.height));
                    self.events.push(Event::PointerMoved(pointer));
                    self.finish(None);
                } else {
                    self.finish(Some("flight needs a ready 3D view".into()));
                }
            }
            Step::Fly { frames, travel, yaw, pitch } => {
                let Some(fly) = app.orbit.fly else {
                    self.finish(Some("enter flight with fly_from first".into()));
                    return;
                };
                if self.progress < frames {
                    let n = f64::from(frames);
                    let [ahead, aside, rise] = travel.map(|d| d * 60. / (fly.speed * n));
                    let degrees = n * crate::fly::LOOK_DEGREES;
                    self.flight = Some((
                        crate::fly::Keys { ahead, aside, rise, boost: false },
                        vec2((-yaw / degrees) as f32, (pitch / degrees) as f32),
                    ));
                    self.progress += 1;
                } else {
                    self.finish(None);
                }
            }
            Step::Land => {
                if app.orbit.fly.is_some() {
                    app.toggle_fly();
                }
                self.finish(None);
            }
            Step::View3d => {
                app.open_3d(None);
                self.finish(None);
            }
            Step::ViewPlan => {
                app.open_first_plan();
                self.finish(None);
            }
            Step::ViewId(id) => {
                let opened = app.open_project_view(id);
                self.finish((!opened).then(|| format!("no view {id}")));
            }
            Step::ViewLevel(name) => {
                let opened = app.open_level_plan(&name);
                self.finish((!opened).then(|| format!("no level {name}")));
            }
            Step::ViewSection(elevation) => {
                let opened = app.open_first_section(elevation);
                self.finish((!opened).then(|| "no such view".to_string()));
            }
            Step::Hover { dx, dy, frames } => {
                if self.progress < frames {
                    self.progress += 1;
                    let at = pointer + vec2(dx, dy) * (self.progress as f32 / frames as f32);
                    self.events.push(Event::PointerMoved(at));
                } else {
                    self.pointer = Some(pointer + vec2(dx, dy));
                    self.finish(None);
                }
            }
            Step::Tap(modifiers) => {
                self.events.extend([Event::ModifiersChanged(modifiers), Event::ModifiersChanged(Modifiers::NONE)]);
                self.finish(None);
            }
            Step::Key(key, modifiers) => {
                if self.progress > 0 {
                    self.finish(None);
                    return;
                }
                if !modifiers.is_none() {
                    self.events.push(Event::ModifiersChanged(modifiers));
                }
                for pressed in [true, false] {
                    self.events.push(Event::Key { key, pressed, modifiers, repeat: false, physical_key: Some(key) });
                }
                if !modifiers.is_none() {
                    self.events.push(Event::ModifiersChanged(Modifiers::NONE));
                }
                self.progress += 1;
            }
            Step::Text(value) => {
                self.events.push(Event::Text(value));
                self.finish(None);
            }
            Step::Click => {
                if self.progress == 0 {
                    self.events.push(Event::PointerMoved(pointer));
                    self.events.push(Event::PointerButton {
                        pos: pointer,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    });
                    self.progress += 1;
                } else if self.progress == 1 {
                    self.events.push(Event::PointerButton {
                        pos: pointer,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    });
                    self.progress += 1;
                } else {
                    self.finish(None);
                }
            }
            Step::Idle(d) | Step::Rest(d) => {
                if elapsed >= d {
                    self.finish(None);
                }
            }
            Step::Select(what) => {
                let m = &app.session.model;
                let ids: Vec<openarchistudio_core::model::Id> = match what.split_whitespace().map(str::parse).collect::<Result<Vec<_>, _>>()
                {
                    Ok(ids) => ids.into_iter().filter(|id| m.elements.contains_key(id)).collect(),
                    Err(_) => m.elements.iter().filter(|(_, e)| e.category() == what).map(|(id, _)| *id).collect(),
                };
                let note = format!("{} selected", ids.len());
                app.selection = ids;
                self.finish(Some(note));
            }
            Step::HoverAt(at) => {
                self.events.push(Event::PointerMoved(at));
                self.pointer = Some(at);
                self.finish(None);
            }
            Step::ClickAt { at, secondary } => {
                let button = if secondary { PointerButton::Secondary } else { PointerButton::Primary };
                // Over it a frame, pressed the next, let go the one after.
                match self.progress {
                    0 => self.events.push(Event::PointerMoved(at)),
                    1 => self.events.push(Event::PointerButton { pos: at, button, pressed: true, modifiers: Modifiers::NONE }),
                    _ => {
                        self.events.push(Event::PointerButton { pos: at, button, pressed: false, modifiers: Modifiers::NONE });
                        self.pointer = Some(at);
                        self.finish(None);
                        return;
                    }
                }
                self.progress += 1;
            }
            Step::Action(id) => {
                let done = app.execute_action(ctx, &id);
                self.finish((!done).then(|| "nothing to do here".to_string()));
            }
            Step::Screenshot(path) => {
                if self.shot.is_none() {
                    self.shot = Some(path);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                } else if elapsed > Duration::from_secs(10) {
                    self.finish(Some("the window gave no screenshot".into()));
                }
            }
            Step::Command(id, params) => {
                // Include every frame through validation and publication in the command's time.
                if id == "move" {
                    if self.progress == 0 && app.start_edit("move", &params) {
                        self.progress = 1;
                        return;
                    }
                    if self.progress != 0 {
                        if app.moving.is_none() {
                            self.finish(Some(if app.status.error {
                                format!("move failed: {}", app.status.text)
                            } else {
                                "move done".into()
                            }));
                        }
                        return;
                    }
                }
                let note = match app.exec(&id, &params) {
                    Ok(reply) if id == "elements" => format!("{} matching elements", reply["count"]),
                    Ok(reply)
                        if matches!(id.as_str(), "select_instances" | "filter_selection" | "find_select") && reply["ids"].is_array() =>
                    {
                        format!("{} matching ids", reply["ids"].as_array().map_or(0, Vec::len))
                    }
                    Ok(_) => format!("{id} done"),
                    Err(e) => format!("{id} failed: {e}"),
                };
                self.finish(Some(note));
            }
            Step::Quit => {
                self.steps.truncate(self.at);
            }
        }
    }

    /// A primary drag first hovers for a frame so the plan can pick the handle.
    fn drag(&mut self, from: Pos2, by: Vec2, frames: u32, button: PointerButton, modifiers: Modifiers) {
        let primary = button == PointerButton::Primary;
        if primary && self.progress == 0 {
            self.events.push(Event::PointerMoved(from));
            self.progress += 1;
            return;
        }
        let p = self.progress - u32::from(primary);
        let at = |i: u32| from + by * i as f32;
        if p == 0 {
            self.events.push(Event::ModifiersChanged(modifiers));
            self.events.push(Event::PointerMoved(from));
            self.events.push(Event::PointerButton { pos: from, button, pressed: true, modifiers });
        } else if p <= frames {
            self.events.push(Event::PointerMoved(at(p)));
        } else if p == frames + 1 {
            self.events.push(Event::PointerButton { pos: at(frames), button, pressed: false, modifiers });
            self.events.push(Event::ModifiersChanged(Modifiers::NONE));
            if !primary {
                self.finish(None);
                return;
            }
            self.pointer = Some(at(frames));
        } else {
            // Include the frame that applied the primary release.
            self.finish(None);
            return;
        }
        self.progress += 1;
    }

    /// The step under way is done: said, kept for the report, and the next one begins.
    fn finish(&mut self, note: Option<String>) {
        let step = self.steps.get(self.at).map_or_else(String::new, |s| format!("{s:?}"));
        let seconds = self.began.elapsed().as_secs_f64();
        let frames = std::mem::take(&mut self.frames);
        eprintln!("bench: {}", line(&step, seconds, &frames, note.as_deref()));
        let failures = crate::pacing::surface_failures();
        let surface_failures = failures.saturating_sub(std::mem::replace(&mut self.failures, failures));
        self.done.push(Done { step, seconds, frames, note, surface_failures, first_plan_ms: None, settled: None });
        self.at += 1;
        self.began = Instant::now();
        (self.progress, self.settled, self.shot) = (0, 0, None);
    }

    /// The report, written where it was asked to go.
    fn report(&self) {
        let steps: Vec<Value> = self
            .done
            .iter()
            .enumerate()
            .map(|(index, d)| {
                let ms: Vec<f64> = d.frames.iter().map(|f| f.interval * 1000.0).collect();
                let cpu: Vec<f64> = d.frames.iter().map(|f| f.cpu * 1000.0).collect();
                let mut value = json!({
                    "step": d.step,
                    "settled": d.settled,
                    "seconds": d.seconds,
                    "first_plan_ms": d.first_plan_ms,
                    "note": d.note,
                    "frames": ms.len(),
                    "frame_ms": stats(&ms),
                    "cpu_ms": stats(&cpu),
                    "surface_failures": d.surface_failures,
                    "memory_peak_mb": d.frames.iter().filter_map(|f| f.memory).max().map(|b| b as f64 / 1e6),
                    "frame_intervals_ms": ms,
                });
                let samples: Vec<_> = self.gpu.iter().filter(|s| s.step == index).collect();
                if let Some(first) = samples.first() {
                    let summary = |get: fn(&crate::gpu::timing::Sample) -> f64| stats(&samples.iter().map(|s| get(s)).collect::<Vec<_>>());
                    value["render"] = json!({
                        "samples": samples.len(), "groups": first.groups, "instances": first.copies,
                        "indirect_frames": samples.iter().filter(|s| s.indirect).count(),
                        "triangles": summary(|s| s.triangles as f64), "draws": summary(|s| s.draws as f64),
                        "cpu_visibility_ms": summary(|s| s.visible_ms), "cpu_prepare_ms": summary(|s| s.prepared_ms),
                        "cpu_encode_ms": summary(|s| s.encoded_ms), "gpu_ms": summary(|s| s.pre_ms + s.surfaces_ms + s.post_ms),
                        "gpu_pre_ms": summary(|s| s.pre_ms), "gpu_surfaces_ms": summary(|s| s.surfaces_ms),
                        "gpu_post_ms": summary(|s| s.post_ms),
                    });
                }
                value
            })
            .collect();
        let report = json!({
            "seconds": self.started.elapsed().as_secs_f64(),
            "surface_failures": self.done.iter().map(|d| d.surface_failures).sum::<u64>(),
            "steps": steps,
        });
        if let Some(out) = &self.out {
            match serde_json::to_string_pretty(&report) {
                Ok(text) => {
                    if let Err(e) = std::fs::write(out, text) {
                        eprintln!("bench: the report was not written to {}: {e}", out.display());
                    }
                }
                Err(e) => eprintln!("bench: {e}"),
            }
        }
        eprintln!("bench: done in {:.1} s", self.started.elapsed().as_secs_f64());
    }
}

/// What the process holds in memory now, bytes: its resident set where the system says (Linux), else what it has allocated by the
/// core's meter.
fn resident() -> Option<usize> {
    let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1)?.parse::<usize>().ok());
    pages.map(|p| p * 4096).or_else(openarchistudio_core::memory::used)
}

/// The median, the 95th percentile and the longest of `ms`.
fn stats(ms: &[f64]) -> Value {
    if ms.is_empty() {
        return Value::Null;
    }
    let mut v = ms.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    json!({"median": at(0.5), "p95": at(0.95), "max": at(1.0)})
}

fn line(step: &str, seconds: f64, frames: &[Frame], note: Option<&str>) -> String {
    let mut ms: Vec<f64> = frames.iter().map(|f| f.interval * 1000.0).collect();
    ms.sort_by(f64::total_cmp);
    let pick = |q: f64| ms.get(((ms.len().max(1) - 1) as f64 * q).round() as usize).copied().unwrap_or(0.0);
    let memory = frames.iter().filter_map(|f| f.memory).max().map_or_else(String::new, |b| format!(", {:.0} MB", b as f64 / 1e6));
    let note = note.map_or_else(String::new, |n| format!(" — {n}"));
    format!(
        "{step}: {seconds:.2} s, {} frames, frame median {:.1} ms, p95 {:.1} ms, longest {:.1} ms{memory}{note}",
        frames.len(),
        pick(0.5),
        pick(0.95),
        pick(1.0)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flight_has_a_fixed_path_and_rejects_an_undefined_heading() {
        assert_eq!(
            parse("fly_from -500 0 1700 1000 0 1700\nfly 60 1500 -30 20 -90 15\nland").unwrap(),
            [
                Step::FlyFrom { eye: [-500., 0., 1700.], target: [1000., 0., 1700.] },
                Step::Fly { frames: 60, travel: [1500., -30., 20.], yaw: -90., pitch: 15. },
                Step::Land,
            ]
        );
        for invalid in ["fly 0 1 2 3 4 5", "fly_from 0 0 0 0 0 0", "fly 1 1 0 0 NaN 0"] {
            assert!(parse(invalid).is_err());
        }
    }

    #[test]
    fn a_scenario_reads_its_steps_and_says_which_line_is_not_one() {
        let s = parse("open /a b.arch\n# a comment\nwait 60\nzoom in 3\nzoom out 2\npan 10 -5 4\nview 3d\norbit 9\nidle 1.5\nselect wall\naction Zoom to Fit\nkey W\nkey ctrl+shift+g\nclick 10 20\nrclick 1 2\nhover 5 6\ntext Стул складной\nscreenshot x.png\nquit\n")
            .unwrap();
        assert_eq!(
            s,
            vec![
                Step::Open("/a b.arch".into()),
                Step::Wait(Duration::from_secs(60)),
                Step::Zoom { notches: 3, inward: true },
                Step::Zoom { notches: 2, inward: false },
                Step::Pan { dx: 10.0, dy: -5.0, frames: 4 },
                Step::View3d,
                Step::Orbit(9),
                Step::Idle(Duration::from_secs_f64(1.5)),
                Step::Select("wall".into()),
                Step::Action("ui.view.zoom_fit".into()),
                Step::Key(egui::Key::W, Modifiers::NONE),
                Step::Key(egui::Key::G, Modifiers { ctrl: true, command: true, shift: true, ..Modifiers::NONE }),
                Step::ClickAt { at: Pos2::new(10.0, 20.0), secondary: false },
                Step::ClickAt { at: Pos2::new(1.0, 2.0), secondary: true },
                Step::HoverAt(Pos2::new(5.0, 6.0)),
                Step::Text("Стул складной".into()),
                Step::Screenshot("x.png".into()),
                Step::Quit,
            ]
        );
        assert_eq!(
            parse("command move {\"ids\": [100001], \"by\": [0, 10]}\ncommand undo").unwrap(),
            vec![Step::Command("move".into(), json!({"ids": [100001], "by": [0, 10]})), Step::Command("undo".into(), json!({}))]
        );
        assert_eq!(
            parse("drag_ui 10 20 30 40 6").unwrap(),
            vec![Step::DragUi { from: Pos2::new(10., 20.), to: Pos2::new(30., 40.), frames: 6 }]
        );
        assert_eq!(parse("drag 700 -20 950 0 60").unwrap(), vec![Step::Drag { from: P2(700., -20.), to: P2(950., 0.), frames: 60 }]);
        for bad in [
            "drag 0 0 1 1 0",
            "jump 3",
            "zoom sideways 2",
            "orbit 0",
            "orbit -1",
            "wait forever",
            "pan 1 2",
            "idle 1e9",
            "view 4d",
            "command",
            "command move {",
            "key WA",
            "action Jump",
            "select",
        ] {
            let e = parse(&format!("wait\n{bad}")).unwrap_err();
            assert!(e.starts_with("line 2:"), "{bad}: {e}");
        }
    }
}
