//! The start page, which the window opens on when it is given no project: New, Open and the sample house, the recent files as tiles with a picture of
//! each (its 3D view, drawn on a thread of its own), and along the bottom the version and update status. The
//! quick access bar's Home brings it back over a project, which it leaves as it was.

use openarchistudio_i18n::msg;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use egui::epaint::{Mesh, Shadow};
use egui::{
    Align, Align2, Color32, ColorImage, Context, CornerRadius, FontId, Frame, Layout, OpenUrl, Panel, Rect, Response, RichText, ScrollArea,
    Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use openarchistudio_core::model::Model;
use openarchistudio_core::view3d::{AZIMUTH, ELEVATION, Scene};
use openarchistudio_update::State;

use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::style::{self, pal};
use crate::{BimApp, Pending};

/// A tile's picture, px (drawn at twice that, for sharp screens).
const THUMB: [u32; 2] = [232, 136];
/// A project file bigger than this gets no picture: drawing one would hold the thread too long.
const MAX_THUMB_FILE: u64 = 32 << 20;
const TILE: f32 = 232.0;
const GAP: f32 = 18.0;

/// What a tile shows above its name.
enum Thumb {
    Drawing,
    Ready(TextureHandle),
    /// No picture: not a project, not there, or nothing in it to see.
    None,
}

struct Pictures {
    images: Receiver<(PathBuf, Option<ColorImage>)>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// The start page's state: whether it's up, and the pictures of the recent files.
#[derive(Default)]
pub struct Home {
    pub shown: bool,
    /// Whether it was brought up over a project, which Back goes back to.
    pub over: bool,
    thumbs: HashMap<PathBuf, Thumb>,
    drawn: Option<Pictures>,
    /// Whether each recent file is there and when it last changed, asked of the disk on a thread every [`FACTS_EVERY`]: a
    /// tile that asked as it was drawn held the window still while a network share was busy.
    facts: HashMap<PathBuf, Fact>,
    looking: Option<Receiver<Vec<(PathBuf, Fact)>>>,
    looked: Option<Instant>,
}

/// What the start page says of a recent file: whether it is there, and when it last changed.
#[derive(Clone, Copy, Debug)]
struct Fact {
    found: bool,
    changed: Option<SystemTime>,
}

/// How often the start page asks again whether its files are there.
const FACTS_EVERY: Duration = Duration::from_secs(5);

impl Home {
    /// Whether every tile's picture has been drawn, or found not to be (tests wait for it).
    #[cfg(test)]
    pub fn settled(&self) -> bool {
        self.drawn.is_none() && self.looked.is_some() && self.looking.is_none()
    }

    /// Whether the start page has found `path` there; none before it has asked.
    #[cfg(test)]
    pub fn found(&self, path: &Path) -> Option<bool> {
        self.facts.get(path).map(|f| f.found)
    }

    /// Keep finished textures. Unfinished tiles are eligible again if the user
    /// returns to the start page, including after a cancelled or failed open.
    pub(crate) fn cancel_pictures(&mut self) {
        if self.drawn.take().is_some() {
            self.thumbs.retain(|_, t| !matches!(t, Thumb::Drawing));
        }
    }

    /// The page put away, keeping its pictures for when it comes back.
    pub(crate) fn put_away(&mut self) -> Home {
        self.cancel_pictures();
        Home {
            shown: false,
            over: false,
            thumbs: std::mem::take(&mut self.thumbs),
            drawn: None,
            facts: std::mem::take(&mut self.facts),
            looking: self.looking.take(),
            looked: self.looked.take(),
        }
    }

    /// Whether `path`'s tile has a picture.
    #[cfg(test)]
    pub fn has_picture(&self, path: &Path) -> bool {
        matches!(self.thumbs.get(path), Some(Thumb::Ready(_)))
    }
}

/// The picture of a project file's 3D view, RGBA; none for a file that isn't a project, can't be read, or holds nothing to see.
fn picture(path: &Path, cancel: &AtomicBool) -> Option<ColorImage> {
    let cancelled = || cancel.load(Ordering::Relaxed);
    if cancelled() {
        return None;
    }
    let is_project = openarchistudio_core::files::is_project(path);
    let meta = std::fs::metadata(path).ok()?;
    if !is_project || !meta.is_file() || meta.len() > MAX_THUMB_FILE {
        return None;
    }
    // A project is zipped (`project_file.rs`): its JSON is held to the same size, which is what says how long its picture takes.
    let text = openarchistudio_core::project_file::unpack(std::fs::read(path).ok()?, MAX_THUMB_FILE).ok()?;
    if cancelled() {
        return None;
    }
    std::panic::catch_unwind(|| {
        let m = Model::from_json(&text).ok()?;
        drop(text);
        let scene = Scene::new_cancellable(&m, &cancelled)?;
        let [w, h] = THUMB.map(|s| s * 2);
        let image = scene.render_cancellable(&scene.fit(AZIMUTH, ELEVATION, w, h), &[], &cancelled)?;
        // Levels alone are nothing to see.
        let seen =
            (0..h).step_by(6).any(|y| (0..w).step_by(6).any(|x| image.pick(x as f64, y as f64).is_some_and(|id| m.level(id).is_none())));
        if !seen {
            return None;
        }
        Some(ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba))
    })
    .ok()
    .flatten()
}

/// The arrow back to the project, at the page's top left.
fn back(ui: &mut Ui) -> Response {
    let label = t("Back");
    let font = FontId::proportional(14.0);
    let text = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal().text).size();
    let (rect, r) = ui.allocate_exact_size(vec2(text.x + 46.0, 32.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let fill = if r.hovered() { pal().hover_fill } else { pal().surface };
    ui.painter().rect(rect, 6.0, fill, Stroke::new(1.0, pal().border), StrokeKind::Inside);
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(18.0, 18.0));
    icons::paint(ui.painter(), Icon::Back, icon, pal().text);
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, label, font, pal().text);
    let cmd = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    r.on_hover_text(tf("Back to the project ({}D)", &[cmd]))
}

/// How long ago `when` was, in words.
fn ago(when: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(when).unwrap_or(Duration::ZERO).as_secs();
    let (minutes, hours, days) = (secs / 60, secs / 3600, secs / 86_400);
    match () {
        _ if minutes < 1 => t("Just now").to_string(),
        _ if hours < 1 => tf("{} min ago", &[&minutes.to_string()]),
        _ if days < 1 => tf("{} h ago", &[&hours.to_string()]),
        _ if days < 2 => t("Yesterday").to_string(),
        _ if days < 31 => tf("{} days ago", &[&days.to_string()]),
        _ if days < 365 => tf("{} months ago", &[&(days / 30).to_string()]),
        _ => tf("{} years ago", &[&(days / 365).to_string()]),
    }
}

/// What a click on the page asks for, done once it's drawn.
enum Click {
    New,
    Open,
    NewObject,
    OpenObject,
    Pln,
    /// The sample house, as an unsaved project.
    Sample,
    Recent(PathBuf),
    Forget(PathBuf),
    Back,
    Page(String),
    Update,
    Check,
    Restart,
}

impl BimApp {
    /// Open on the start page (the desktop does when it's given no project).
    pub fn show_start_page(&mut self) {
        self.home.shown = true;
    }

    /// Toggle the start page over the project, if there is a project behind it.
    pub(crate) fn toggle_home(&mut self) {
        if !self.home.shown {
            (self.home.shown, self.home.over) = (true, true);
        } else if self.home.over {
            self.home.cancel_pictures();
            self.home.shown = false;
        }
    }

    /// Asks on a thread whether the recent files are there and when they changed, every [`FACTS_EVERY`]; takes the answer.
    fn look_at_files(&mut self, ctx: &Context) {
        if let Some(rx) = &self.home.looking {
            match rx.try_recv() {
                Ok(facts) => {
                    self.home.facts.extend(facts);
                    self.home.looking = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.home.looking = None,
            }
        }
        // A file new to the list is asked of at once; the rest again after a while.
        let unknown = self.recent.paths().iter().any(|p| !self.home.facts.contains_key(p));
        if !unknown && self.home.looked.is_some_and(|t| t.elapsed() < FACTS_EVERY) {
            ctx.request_repaint_after(FACTS_EVERY);
            return;
        }
        let paths: Vec<PathBuf> = self.recent.paths().to_vec();
        let (tx, rx) = channel();
        let wake = ctx.clone();
        let spawned = std::thread::Builder::new().name("start-page-files".into()).spawn(move || {
            let facts = paths
                .into_iter()
                .map(|p| {
                    let meta = std::fs::metadata(&p).ok();
                    let fact = Fact { found: meta.is_some(), changed: meta.and_then(|m| m.modified().ok()) };
                    (p, fact)
                })
                .collect();
            if tx.send(facts).is_ok() {
                wake.request_repaint();
            }
        });
        self.home.looked = Some(Instant::now());
        if spawned.is_ok() {
            self.home.looking = Some(rx);
        }
    }

    /// Draws the pictures not drawn yet on a thread, one file after another; takes what it has finished.
    fn draw_pictures(&mut self, ctx: &Context) {
        if self.home.drawn.is_none() {
            // Opening a recent project already reads its model. Defer the
            // thumbnails until the start page is still needed after the read.
            if self.opening_busy() {
                return;
            }
            let todo: Vec<PathBuf> = self.recent.paths().iter().filter(|p| !self.home.thumbs.contains_key(*p)).cloned().collect();
            if todo.is_empty() {
                return;
            }
            let (tx, rx) = channel();
            let wake = ctx.clone();
            for p in &todo {
                self.home.thumbs.insert(p.clone(), Thumb::Drawing);
            }
            let cancelled = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancelled);
            let spawned = std::thread::Builder::new().name("start-page-pictures".into()).spawn(move || {
                for p in todo {
                    let image = picture(&p, &stop);
                    if stop.load(Ordering::Relaxed) || tx.send((p, image)).is_err() {
                        return;
                    }
                    wake.request_repaint();
                }
            });
            if spawned.is_err() {
                for t in self.home.thumbs.values_mut().filter(|t| matches!(t, Thumb::Drawing)) {
                    *t = Thumb::None;
                }
                return;
            }
            self.home.drawn = Some(Pictures { images: rx, cancelled });
        }
        let Some(Pictures { images: rx, .. }) = &self.home.drawn else { return };
        loop {
            match rx.try_recv() {
                Ok((path, image)) => {
                    let thumb = match image {
                        Some(image) => Thumb::Ready(ctx.load_texture(format!("start-{}", path.display()), image, TextureOptions::LINEAR)),
                        None => Thumb::None,
                    };
                    self.home.thumbs.insert(path, thumb);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.home.drawn = None;
                    // What the thread didn't get to (it stopped) has no picture.
                    for t in self.home.thumbs.values_mut() {
                        if matches!(t, Thumb::Drawing) {
                            *t = Thumb::None;
                        }
                    }
                    break;
                }
            }
        }
    }

    /// The whole window while the start page is up.
    pub(crate) fn start_page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.draw_pictures(&ctx);
        self.look_at_files(&ctx);
        let mut click = None;
        let bar = Frame::new().fill(pal().bar).inner_margin(egui::Margin::symmetric(20, 8)).stroke(Stroke::new(1.0, pal().border));
        Panel::bottom("start-footer").frame(bar).show(ui, |ui| self.start_footer(ui, &mut click));
        egui::CentralPanel::default().frame(Frame::NONE.fill(pal().panel)).show(ui, |ui| {
            backdrop(ui);
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let full = ui.available_width();
                let width = (full - 64.0).clamp(320.0, 1180.0);
                let left = ((full - width) / 2.0).max(16.0);
                ui.add_space(36.0);
                if self.home.over {
                    ui.horizontal(|ui| {
                        ui.add_space(left);
                        if back(ui).clicked() {
                            click = Some(Click::Back);
                        }
                    });
                    ui.add_space(14.0);
                }
                ui.horizontal(|ui| {
                    ui.add_space(left);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        self.start_hero(ui);
                        ui.add_space(30.0);
                        let wide = width >= 760.0;
                        if wide {
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(340.0);
                                    self.start_actions(ui, &mut click);
                                });
                                ui.add_space(36.0);
                                ui.vertical(|ui| self.start_recent(ui, &mut click));
                            });
                        } else {
                            self.start_actions(ui, &mut click);
                            ui.add_space(28.0);
                            self.start_recent(ui, &mut click);
                        }
                        ui.add_space(36.0);
                    });
                });
            });
        });
        let Some(click) = click else { return };
        match click {
            Click::New => self.new_project(),
            Click::NewObject => self.new_object_dialog = Some(openarchistudio_core::object::Category::Generic),
            Click::OpenObject => self.open_object(&ctx),
            Click::Open => self.guard(Pending::Open, &ctx),
            Click::Pln => self.pln_dialog(&ctx, false),
            Click::Sample => self.guard(Pending::Sample, &ctx),
            Click::Recent(path) => self.guard(Pending::OpenPath(path), &ctx),
            Click::Forget(path) => {
                self.recent.remove(&path);
                self.home.thumbs.remove(&path);
                self.keep_recent();
            }
            Click::Back => self.toggle_home(),
            Click::Page(url) => ctx.open_url(OpenUrl::new_tab(url)),
            Click::Update => {
                if let Some(u) = self.updates.as_mut() {
                    u.update_now();
                }
            }
            Click::Check => {
                if let Some(u) = self.updates.as_mut() {
                    u.check_now();
                }
            }
            Click::Restart => self.guard(Pending::Update, &ctx),
        }
    }

    /// The logo, the name and what it is.
    fn start_hero(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
            logo(ui, rect);
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("OpenArchiStudio").font(FontId::proportional(34.0)).strong().color(pal().text));
                ui.label(RichText::new(t("Building information modelling, open and free.")).size(15.0).color(pal().muted));
            });
        });
    }

    /// Project actions on the start page.
    fn start_actions(&self, ui: &mut Ui, click: &mut Option<Click>) {
        heading(ui, msg!("Models"));
        let shortcut = |id| self.shortcuts.bindings(id).first().copied().map(crate::shortcuts::display_binding).unwrap_or_default();
        if action(ui, Icon::NewFile, msg!("New Project"), msg!("An empty project to model in."), &shortcut("cmd.new")).clicked() {
            *click = Some(Click::New);
        }
        ui.add_space(10.0);
        let what = if self.revit.is_some() { "OpenArchiStudio, PLN, IFC, Revit" } else { "OpenArchiStudio, PLN, IFC" };
        if action(ui, Icon::Open, msg!("Open…"), what, &shortcut("cmd.open")).clicked() {
            *click = Some(Click::Open);
        }
        ui.add_space(10.0);
        if action(ui, Icon::ImportCad, msg!("Open PLN…"), msg!("Open an Archicad file as a new project."), "").clicked() {
            *click = Some(Click::Pln);
        }
        ui.add_space(10.0);
        if action(ui, Icon::Plan, msg!("Sample Project"), msg!("A small house to look around in."), "").clicked() {
            *click = Some(Click::Sample);
        }
        if self.home.over {
            ui.add_space(10.0);
            let back = tf("Back to {}", &[&self.session.model.name]);
            if action(ui, Icon::Back, &back, msg!("The project stays as you left it."), &shortcut("ui.view.home")).clicked() {
                *click = Some(Click::Back);
            }
        }
        ui.add_space(16.);
        heading(ui, msg!("Objects"));
        ui.horizontal_wrapped(|ui| {
            if ui.button(t(msg!("New Object"))).clicked() {
                *click = Some(Click::NewObject);
            }
            if ui.button(t(msg!("Open Object…"))).clicked() {
                *click = Some(Click::OpenObject);
            }
        });
    }

    /// The recent files, as tiles.
    fn start_recent(&self, ui: &mut Ui, click: &mut Option<Click>) {
        heading(ui, msg!("Recent"));
        let files: Vec<(String, PathBuf)> = self.recent.labels().into_iter().zip(self.recent.paths().iter().cloned()).collect();
        if files.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::hover());
            dashed(ui, rect.shrink(1.0));
            let inner = Rect::from_center_size(rect.center(), vec2(rect.width(), 48.0));
            ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Center)), |ui| {
                ui.label(RichText::new(t("No recent projects yet")).size(15.0).color(pal().text));
                ui.label(RichText::new(t("The projects you open or save show here.")).size(13.0).color(pal().muted));
            });
            return;
        }
        let width = ui.available_width();
        let per_row = (((width + GAP) / (TILE + GAP)).floor() as usize).max(1);
        for row in files.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for (label, path) in row {
                    let r = self.tile(ui, label, path);
                    if r.clicked() {
                        *click = Some(Click::Recent(path.clone()));
                    }
                    r.context_menu(|ui| {
                        if ui.button(t("Open")).clicked() {
                            *click = Some(Click::Recent(path.clone()));
                        }
                        if ui.button(t("Remove from List")).clicked() {
                            *click = Some(Click::Forget(path.clone()));
                        }
                    });
                }
            });
            ui.add_space(GAP);
        }
    }

    /// One recent file: its picture, its name, its folder and when it last changed.
    fn tile(&self, ui: &mut Ui, label: &str, path: &Path) -> Response {
        let thumb_h = THUMB[1] as f32;
        let (rect, r) = ui.allocate_exact_size(vec2(TILE, thumb_h + 62.0), Sense::click());
        let fact = self.home.facts.get(path).copied();
        let missing = fact.is_some_and(|f| !f.found);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let r = r.on_hover_text(path.to_string_lossy());
        let hot = r.hovered() || r.has_focus();
        let rect = if hot { rect.translate(vec2(0.0, -2.0)) } else { rect };
        let p = ui.painter();
        let round = CornerRadius::same(12);
        let shadow = Shadow { offset: [0, if hot { 8 } else { 3 }], blur: if hot { 22 } else { 10 }, spread: 0, color: shade(hot) };
        p.add(shadow.as_shape(rect, round));
        p.rect(
            rect,
            round,
            pal().surface,
            Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { pal().accent } else { pal().border }),
            StrokeKind::Inside,
        );
        // The picture, its top corners rounded with the card's.
        let pic = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(TILE - 2.0, thumb_h));
        let pic_round = CornerRadius { nw: 11, ne: 11, sw: 0, se: 0 };
        match self.home.thumbs.get(path) {
            Some(Thumb::Ready(tex)) => {
                p.rect_filled(pic, pic_round, Color32::WHITE);
                let image = egui::Image::new((tex.id(), pic.size())).corner_radius(pic_round);
                image.paint_at(ui, pic);
            }
            other => {
                let tint = if style::dark() { pal().bar } else { pal().hover_fill };
                p.rect_filled(pic, pic_round, tint);
                let icon = Rect::from_center_size(pic.center() - vec2(0.0, 6.0), vec2(40.0, 40.0));
                let ext = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
                let glyph = if openarchistudio_core::files::is_project(path) { Icon::Plan } else { Icon::Open };
                icons::paint(p, glyph, icon, pal().muted);
                let note = if missing {
                    t("Not found").to_string()
                } else if matches!(other, Some(Thumb::Drawing)) {
                    t("Drawing…").to_string()
                } else {
                    ext
                };
                p.text(pic.center() + vec2(0.0, 30.0), Align2::CENTER_CENTER, note, FontId::proportional(12.0), pal().muted);
            }
        }
        p.line_segment([pic.left_bottom(), pic.right_bottom()], Stroke::new(1.0, pal().border));
        // Its name and where it is.
        let text_at = pos2(rect.left() + 14.0, pic.bottom() + 12.0);
        let name = Path::new(label).file_stem().map_or_else(|| label.to_string(), |s| s.to_string_lossy().into_owned());
        let ink = if missing { pal().muted } else { pal().text };
        let clip = Rect::from_min_max(text_at, pos2(rect.right() - 12.0, rect.bottom()));
        let p = p.with_clip_rect(clip);
        p.text(text_at, Align2::LEFT_TOP, name, FontId::proportional(14.5), ink);
        let when = fact.and_then(|f| f.changed).map(ago);
        let folder = path.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let detail = match when {
            Some(w) if !folder.is_empty() => format!("{folder} · {w}"),
            Some(w) => w,
            None => folder,
        };
        p.text(text_at + vec2(0.0, 22.0), Align2::LEFT_TOP, detail, FontId::proportional(12.0), pal().muted);
        r
    }

    /// Application version, status and updates.
    fn start_footer(&self, ui: &mut Ui, click: &mut Option<Click>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tf("Version {}", &[env!("CARGO_PKG_VERSION")])).color(pal().muted));
            if !self.status.text.is_empty() {
                ui.label(RichText::new("·").color(pal().muted));
                let ink = if self.status.error { pal().error } else { pal().muted };
                ui.label(RichText::new(&self.status.text).color(ink));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.update_status(ui, click));
        });
    }

    /// Whether an update is out, right to left.
    fn update_status(&self, ui: &mut Ui, click: &mut Option<Click>) {
        let Some(u) = self.updates.as_ref() else {
            ui.label(RichText::new(t("This copy doesn't look for updates.")).color(pal().muted));
            return;
        };
        let current = u.current().to_string();
        match u.state() {
            State::Available(release) => {
                let version = release.version.to_string();
                if release.installer.is_some() {
                    if ui.button(RichText::new(t("Update now")).strong()).clicked() {
                        *click = Some(Click::Update);
                    }
                } else if ui.button(t("Download")).clicked() {
                    *click = Some(Click::Page(release.page.clone()));
                }
                pill(ui, &tf("OpenArchiStudio {} is available", &[&version]), pal().accent);
            }
            State::Downloading { release, .. } => {
                ui.spinner();
                ui.label(tf("Downloading OpenArchiStudio {}…", &[&release.version.to_string()]));
            }
            State::Ready { release, .. } => {
                if ui.button(RichText::new(t("Restart and install")).strong()).clicked() {
                    *click = Some(Click::Restart);
                }
                pill(ui, &tf("OpenArchiStudio {} is ready to install", &[&release.version.to_string()]), pal().accent);
            }
            State::Installing { .. } => {
                ui.spinner();
            }
            State::Idle if u.checking() => {
                ui.spinner();
                ui.label(RichText::new(t("Checking for updates…")).color(pal().muted));
            }
            State::Idle if u.up_to_date() => {
                ui.label(RichText::new(tf("OpenArchiStudio {} is up to date", &[&current])).color(pal().muted));
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                icons::paint(ui.painter(), Icon::Check, rect, pal().context);
            }
            State::Idle => {
                if ui.link(t("Check for updates")).clicked() {
                    *click = Some(Click::Check);
                }
            }
        }
    }
}

/// A section's name, small and spaced, over it.
fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(t(text).to_uppercase()).size(12.0).strong().color(pal().muted).extra_letter_spacing(1.2));
    ui.add_space(10.0);
}

/// A big button: an icon in a disc, a title, what it does and its shortcut.
fn action(ui: &mut Ui, icon: Icon, title: &str, hint: &str, keys: &str) -> Response {
    let title = t(title);
    let hint = t(hint);
    let width = ui.available_width();
    let text_width = (width - 70.0 - 14.0).max(1.0);
    let p = ui.painter();
    let shortcut = p.layout_no_wrap(keys.to_owned(), FontId::monospace(11.0), pal().muted);
    let reserve = if keys.is_empty() { 0.0 } else { shortcut.size().x + 12.0 };
    let heading = p.layout(title.to_owned(), FontId::proportional(15.5), pal().text, (text_width - reserve).max(1.0));
    let detail = p.layout(hint.to_owned(), FontId::proportional(12.0), pal().muted, text_width);
    let detail_y = heading.size().y + 4.0;
    let text_height = detail_y + detail.size().y;
    let (rect, r) = ui.allocate_exact_size(vec2(width, (text_height + 24.0).max(72.0)), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));
    let hot = r.hovered() || r.has_focus();
    let p = ui.painter();
    let round = CornerRadius::same(12);
    let shadow = Shadow { offset: [0, if hot { 6 } else { 2 }], blur: if hot { 18 } else { 8 }, spread: 0, color: shade(hot) };
    p.add(shadow.as_shape(rect, round));
    let fill = if hot { pal().hover_fill } else { pal().surface };
    p.rect(rect, round, fill, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { pal().accent } else { pal().border }), StrokeKind::Inside);
    let disc = pos2(rect.left() + 36.0, rect.center().y);
    p.circle_filled(disc, 21.0, pal().accent.gamma_multiply(if hot { 1.0 } else { 0.14 }));
    icons::paint(p, icon, Rect::from_center_size(disc, vec2(22.0, 22.0)), if hot { Color32::WHITE } else { pal().accent });
    let at = pos2(rect.left() + 70.0, rect.center().y - text_height * 0.5);
    p.galley(at, heading, pal().text);
    p.galley(at + vec2(0.0, detail_y), detail, pal().muted);
    if !keys.is_empty() {
        p.galley(pos2(rect.right() - 14.0 - shortcut.size().x, at.y + 2.0), shortcut, pal().muted);
    }
    r.on_hover_text(hint)
}

/// A rounded label, tinted.
fn pill(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| ui.label(RichText::new(text).color(color).strong()));
}

/// The colour of a card's shadow.
fn shade(hot: bool) -> Color32 {
    let a = match (style::dark(), hot) {
        (true, true) => 140,
        (true, false) => 90,
        (false, true) => 46,
        (false, false) => 18,
    };
    Color32::from_black_alpha(a)
}

/// A soft wash of the accent over the top of the page, and a faint grid, as drawing paper.
fn backdrop(ui: &Ui) {
    let r = ui.max_rect();
    let p = ui.painter();
    let grid = if style::dark() { Color32::from_white_alpha(5) } else { Color32::from_black_alpha(6) };
    let step = 28.0;
    let mut x = r.left();
    while x < r.right() {
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, grid));
        x += step;
    }
    let mut y = r.top();
    while y < r.bottom() {
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, grid));
        y += step;
    }
    let wash = Rect::from_min_size(r.min, vec2(r.width(), 320.0_f32.min(r.height())));
    let top = pal().accent.gamma_multiply(if style::dark() { 0.22 } else { 0.12 });
    let mut mesh = Mesh::default();
    mesh.colored_vertex(wash.left_top(), top);
    mesh.colored_vertex(wash.right_top(), top);
    mesh.colored_vertex(wash.right_bottom(), Color32::TRANSPARENT);
    mesh.colored_vertex(wash.left_bottom(), Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(Shape::mesh(mesh));
}

/// A rectangle's outline, dashed and rounded at its corners.
fn dashed(ui: &Ui, r: Rect) {
    let stroke = Stroke::new(1.5, pal().border);
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    for w in corners.windows(2) {
        ui.painter().extend(Shape::dashed_line(&[w[0], w[1]], stroke, 8.0, 6.0));
    }
}

fn logo(ui: &Ui, r: Rect) {
    let pixels = (r.width() * ui.ctx().pixels_per_point()).round() as u32;
    let key = egui::Id::new(("openarchistudio-logo", pixels));
    let texture = ui.data(|d| d.get_temp::<TextureHandle>(key)).or_else(|| {
        let image = ColorImage::from(icons::app_icon(pixels)?);
        let texture = ui.ctx().load_texture("OpenArchiStudio", image, TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(key, texture.clone()));
        Some(texture)
    });
    if let Some(texture) = texture {
        egui::Image::new((texture.id(), r.size())).paint_at(ui, r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_since_reads_as_words() {
        let now = SystemTime::now();
        assert_eq!(ago(now), "Just now");
        assert_eq!(ago(now - Duration::from_secs(5 * 60)), "5 min ago");
        assert_eq!(ago(now - Duration::from_secs(3 * 3600)), "3 h ago");
        assert_eq!(ago(now - Duration::from_secs(30 * 3600)), "Yesterday");
        assert_eq!(ago(now - Duration::from_secs(9 * 86_400)), "9 days ago");
        assert_eq!(ago(now - Duration::from_secs(70 * 86_400)), "2 months ago");
        assert_eq!(ago(now - Duration::from_secs(800 * 86_400)), "2 years ago");
        assert_eq!(ago(now + Duration::from_secs(60)), "Just now", "a clock that went back");
    }

    #[test]
    fn a_picture_is_drawn_of_a_project_and_of_nothing_else() {
        let dir = std::env::temp_dir().join(format!("openarchistudio-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = openarchistudio_core::engine::Session::new();
        s.execute("wall", &serde_json::json!({"points": [[0, 0], [5000, 0], [5000, 4000]]})).unwrap();
        let project = dir.join("walls.arch");
        s.execute("save", &serde_json::json!({"path": project})).unwrap();
        let cancel = AtomicBool::new(true);
        assert!(picture(&project, &cancel).is_none());
        cancel.store(false, Ordering::Relaxed);
        let picture = |path: &Path| picture(path, &cancel);
        let image = picture(&project).unwrap();
        assert_eq!(image.size, [THUMB[0] as usize * 2, THUMB[1] as usize * 2]);
        let empty = dir.join("empty.arch");
        openarchistudio_core::engine::Session::new().execute("save", &serde_json::json!({"path": empty})).unwrap();
        assert!(picture(&empty).is_none(), "nothing to see");
        let junk = dir.join("junk.arch");
        std::fs::write(&junk, "{ not json").unwrap();
        assert!(picture(&junk).is_none());
        assert!(picture(&dir.join("gone.arch")).is_none());
        // A project of any of its names has one: the new ones, a template, and the old one.
        // Use another stem for the uppercase extension on case-insensitive file systems.
        for name in ["walls.bimc", "walls.bimt", "uppercase.ARCH"] {
            let named = dir.join(name);
            std::fs::copy(&project, &named).unwrap();
            assert!(picture(&named).is_some(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
