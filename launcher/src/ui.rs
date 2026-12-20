//! The window.

use std::{
    f32::consts::TAU,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::Ordering,
    },
    thread,
};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Layout, Pos2, Rect,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, epaint::CubicBezierShape, pos2, vec2,
};

use crate::{
    Result,
    discord::{self, Discord, Version},
    home::{self, Home, Settings},
    launch::{self, Open, Start},
    net::{self, Package, Update},
    win,
};

const LEAF: Color32 = Color32::from_rgb(0x12, 0x27, 0x22);
const SHADE: Color32 = Color32::from_rgb(0x0C, 0x1C, 0x18);
const BED: Color32 = Color32::from_rgb(0x1A, 0x36, 0x2F);
const STEM: Color32 = Color32::from_rgb(0x2C, 0x52, 0x47);
const PETAL: Color32 = Color32::from_rgb(0xF2, 0x69, 0x2E);
const PETAL_LIT: Color32 = Color32::from_rgb(0xFF, 0x82, 0x43);
const POLLEN: Color32 = Color32::from_rgb(0xFF, 0xD2, 0x7A);
const CREAM: Color32 = Color32::from_rgb(0xF7, 0xEE, 0xE0);
const MIST: Color32 = Color32::from_rgb(0xA3, 0xBD, 0xB3);

const SIZE: Vec2 = vec2(760.0, 500.0);
const SIDE: f32 = 250.0;

pub fn show(home: Home, settings: Settings, discord: Option<Discord>, fresh: bool) -> Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/rustcordia.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(SIZE).with_resizable(false).with_maximize_button(false).with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("Rustcordia", options, Box::new(move |cc| {
        dress(&cc.egui_ctx);
        Ok(Box::new(Window::new(home, settings, discord, fresh, &cc.egui_ctx)))
    }))
    .map_err(|err| format!("Rustcordia couldn't open its window: {err}\n\nYou can still start Discord with: rustcordia.exe --").into())
}

fn dress(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, data) in [
        ("text", include_bytes!("../assets/Bricolage-Text.ttf").as_slice()),
        ("title", include_bytes!("../assets/Bricolage-Title.ttf").as_slice()),
    ] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let with = |first: &str| std::iter::once(first.to_owned()).chain(fallback.clone()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, with("text"));
    fonts.families.insert(FontFamily::Name("title".into()), with("title"));
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals.panel_fill = LEAF;
        style.visuals.window_fill = BED;
        style.visuals.window_stroke = Stroke::new(1.0, STEM);
        style.visuals.override_text_color = Some(CREAM);
        style.visuals.selection.bg_fill = PETAL;
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = vec2(8.0, 8.0);
    });
}

fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}

/// What the worker threads tell the window.
#[derive(Default)]
struct Shared {
    /// The job under way, how far along it is, and whether it can be stopped.
    job: Option<(String, Option<f32>, bool)>,
    /// How the last job ended, and whether well.
    news: Option<(String, bool)>,
    discords: Option<Vec<Discord>>,
    pick: Option<Discord>,
    package: Option<Package>,
    close: bool,
}

struct Window {
    home: Home,
    settings: Settings,
    discords: Vec<Discord>,
    picked: Option<Discord>,
    package: Option<Package>,
    shared: Arc<Mutex<Shared>>,
    /// A start that would close an open Discord, waiting for a yes.
    confirm: Option<Start>,
    confirm_uninstall: bool,
}

impl Window {
    fn new(home: Home, settings: Settings, picked: Option<Discord>, fresh: bool, ctx: &egui::Context) -> Self {
        let window = Self {
            discords: discord::find(&home.local),
            package: net::supported(false),
            shared: Arc::default(),
            confirm: None,
            confirm_uninstall: false,
            home,
            settings,
            picked,
        };
        if fresh {
            window.shared().news = Some(("Installed. Open it from the Start Menu from now on.".into(), true));
        }
        let shared = window.shared.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            lock(&shared).package = net::supported(true);
            ctx.request_repaint();
        });
        window
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    /// Runs `work` off the window's thread. What it returns is the news.
    fn run(&self, ctx: &egui::Context, label: &str, can_stop: bool, work: impl FnOnce(&Home, net::Progress<'_>, &Mutex<Shared>) -> Result<String> + Send + 'static) {
        {
            let mut shared = self.shared();
            if shared.job.is_some() {
                return;
            }
            shared.job = Some((label.to_owned(), None, can_stop));
            shared.news = None;
        }
        launch::STOP.store(false, Ordering::Relaxed);
        let (home, shared, ctx) = (self.home.clone(), self.shared.clone(), ctx.clone());
        thread::spawn(move || {
            let progress = |part: f32| {
                if let Some(job) = &mut lock(&shared).job {
                    job.1 = Some(part);
                }
                ctx.request_repaint();
            };
            let ended = work(&home, &progress, &shared);
            let discords = discord::find(&home.local);
            let mut shared = lock(&shared);
            shared.job = None;
            shared.discords = Some(discords);
            shared.news = Some(match ended {
                Ok(news) => (news, true),
                Err(err) => (err.to_string(), false),
            });
            drop(shared);
            ctx.request_repaint();
        });
    }

    fn start(&mut self, ctx: &egui::Context, start: Start, sure: bool) {
        let Some(discord) = self.picked.clone() else { return };
        if !sure && launch::open_state(&self.home, &discord, start.plugins) == Open::Restart {
            self.confirm = Some(start);
            return;
        }
        self.run(ctx, "Starting Discord...", false, move |home, progress, shared| {
            if start.plugins && home::conf(&discord, "auto_update").as_deref() != Some("false") && launch::open_state(home, &discord, true) != Open::Ready {
                let prerelease = home::conf(&discord, "channel").as_deref() == Some("prerelease");
                // A failed check never stops Discord from opening. A replaced
                // launcher is used from the next start.
                let _ = net::update(home, prerelease, progress);
            }
            launch::go(home, &discord, &start)?;
            lock(shared).close = true;
            Ok("Discord is open.".into())
        });
    }

    fn get_discord(&self, ctx: &egui::Context, package: Package) {
        let label = format!("Getting Discord {}...", package.version);
        self.run(ctx, &label, true, move |home, progress, shared| {
            let standalone = discord::standalone(&home.local);
            if discord::at(&home.local, &standalone).is_some_and(|discord| !win::running(&discord.app).is_empty()) {
                return Err("Quit Discord first, then try again.".into());
            }
            // The mod first, since a new Discord needs the mod made for it.
            let _ = net::update(home, false, &|_| {});
            let root = net::install_discord(home, &package, progress, &launch::STOP)?;
            lock(shared).pick = discord::at(&home.local, &root);
            Ok(format!("Discord {} is ready. Press Start Discord.", package.version))
        });
    }

    fn check(&self, ctx: &egui::Context) {
        let prerelease = self.picked.as_ref().and_then(|discord| home::conf(discord, "channel")).as_deref() == Some("prerelease");
        self.run(ctx, "Checking for updates...", false, move |home, progress, _| {
            Ok(match net::update(home, prerelease, progress)? {
                Update::Current => "You have the newest version.".into(),
                Update::Mod(_) => "Updated. Restart Discord to use it.".into(),
                Update::Launcher => "Updated. Reopen Rustcordia to finish.".into(),
            })
        });
    }

    fn pick(&mut self, discord: Discord) {
        self.settings.discord = Some(discord.root.clone());
        self.picked = Some(discord);
        self.save();
    }

    fn save(&self) {
        if let Err(err) = self.home.save(&self.settings) {
            self.shared().news = Some((format!("Couldn't save your choice: {err}"), false));
        }
    }

    fn supported(&self, discord: &Discord) -> Option<bool> {
        Some(self.package.as_ref()?.supports(discord.version.as_ref()?))
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let (job, news) = {
            let shared = self.shared.clone();
            let mut shared = lock(&shared);
            if shared.close {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if let Some(package) = shared.package.take() {
                self.package = Some(package);
            }
            if let Some(discords) = shared.discords.take() {
                let root = self.picked.as_ref().map(|discord| discord.root.clone());
                self.picked = discords.iter().find(|discord| Some(&discord.root) == root.as_ref()).or(discords.first()).cloned();
                self.discords = discords;
            }
            let pick = shared.pick.take();
            let seen = (shared.job.clone(), shared.news.clone());
            drop(shared);
            if let Some(pick) = pick {
                self.pick(pick);
            }
            seen
        };
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, LEAF);
        let side = Rect::from_min_size(all.min, vec2(SIDE, all.height()));
        self.side(ui, side);
        let main = Rect::from_min_max(pos2(side.right(), all.top()), all.max).shrink2(vec2(30.0, 26.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| self.main(ui, &ctx, job.as_ref(), news.as_ref()));
        self.questions(&ctx);
    }
}

impl Window {
    fn side(&mut self, ui: &mut Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, SHADE);
        // One flower grows past the corner of the panel, behind the name.
        flower(&painter, pos2(rect.left() + 70.0, rect.top() + 92.0), 128.0, -0.25);
        painter.text(pos2(rect.left() + 26.0, rect.top() + 284.0), Align2::LEFT_CENTER, "Rustcordia", title(34.0), CREAM);
        painter.text(pos2(rect.left() + 27.0, rect.top() + 314.0), Align2::LEFT_CENTER, "Plugins for Discord Phoenix", FontId::proportional(14.0), MIST);
        let links = Rect::from_min_max(pos2(rect.left() + 20.0, rect.bottom() - 170.0), pos2(rect.right() - 20.0, rect.bottom() - 16.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(links), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let idle = self.shared().job.is_none();
            if quiet_button(ui, "Open plugins folder", self.picked.is_some()).clicked()
                && let Some(discord) = &self.picked
            {
                let folder = home::plugin_home(discord).join("plugins");
                let _ = std::fs::create_dir_all(&folder);
                win::open(&folder);
            }
            let more = self.home.more_plugins();
            if quiet_button(ui, "More plugins", more.is_dir()).on_hover_text("Install these in Discord, from a file").clicked() {
                win::open(&more);
            }
            if quiet_button(ui, "Check for updates", idle).clicked() {
                self.check(&ui.ctx().clone());
            }
            if quiet_button(ui, "Uninstall", idle).clicked() {
                self.confirm_uninstall = true;
            }
            let version = self.home.mod_version().map_or("Mod not installed".to_owned(), |version| {
                format!("Version {}", version.split('-').next().unwrap_or(&version))
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(version).size(12.0).color(MIST));
            });
        });
    }

    fn main(&mut self, ui: &mut Ui, ctx: &egui::Context, job: Option<&(String, Option<f32>, bool)>, news: Option<&(String, bool)>) {
        let busy = job.is_some();
        ui.label(RichText::new(if self.discords.is_empty() { "Get Discord Phoenix" } else { "Choose a Discord" }).font(title(24.0)));
        ui.add_space(2.0);
        let mut chosen = None;
        egui::ScrollArea::vertical().max_height(188.0).auto_shrink([false, true]).show(ui, |ui| {
            for discord in &self.discords {
                let picked = self.picked.as_ref().is_some_and(|picked| picked.root == discord.root);
                if card(ui, discord, picked, self.supported(discord), !busy).clicked() && !picked {
                    chosen = Some(discord.clone());
                }
            }
        });
        if let Some(discord) = chosen {
            self.pick(discord);
        }
        let works = self.discords.iter().any(|discord| self.supported(discord) == Some(true));
        // Discord's early builds stop working after two weeks, so a newer
        // supported one is worth getting even while the old one still runs.
        let newest = self.package.as_ref().and_then(|package| Version::parse(&package.version));
        let current = self.discords.iter().any(|discord| self.supported(discord) == Some(true) && discord.version == newest);
        if let Some(package) = self.package.clone().filter(|_| !current) {
            let why = if works {
                "A newer supported Discord is out. Old ones expire, so get it soon."
            } else if self.discords.is_empty() {
                "Rustcordia needs Discord's new app, and an account with access to it."
            } else {
                "The mod may not load on the versions you have."
            };
            ui.label(RichText::new(why).size(14.0).color(MIST));
            let label = format!("Get Discord {} ({} MB)", package.version, package.size / 1_000_000);
            if outline_button(ui, &label, !busy).clicked() {
                self.get_discord(ctx, package);
            }
        }
        if works && self.picked.as_ref().is_some_and(|discord| self.supported(discord) == Some(false)) {
            ui.label(RichText::new("The mod may not load on this version. Pick a Supported one.").size(14.0).color(POLLEN));
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let mut skip = self.settings.skip_window;
            if tick(ui, &mut skip, "Skip this window next time") {
                self.settings.skip_window = skip;
                self.save();
            }
            // Always laid out, so ticking the box never moves the buttons.
            let hint = if skip { "To come back, open Rustcordia Launcher from the Start Menu." } else { " " };
            ui.label(RichText::new(hint).size(13.0).color(MIST));
            ui.add_space(4.0);
            let ready = self.picked.is_some() && !busy;
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 52.0), Layout::left_to_right(Align::Center), |ui| {
                if big_button(ui, "Start Discord", ready).clicked() {
                    self.start(ctx, Start { args: Vec::new(), plugins: true }, false);
                }
                ui.add_space(6.0);
                if quiet_button(ui, "Start without plugins", ready).clicked() {
                    self.start(ctx, Start { args: Vec::new(), plugins: false }, false);
                }
            });
            ui.add_space(6.0);
            if let Some((label, part, can_stop)) = job {
                if let Some(part) = part {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                    ui.painter().rect_filled(rect, 3.0, BED);
                    let mut done = rect;
                    done.set_width(rect.width() * part.clamp(0.0, 1.0));
                    ui.painter().rect_filled(done, 3.0, POLLEN);
                }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 24.0), Layout::left_to_right(Align::Center), |ui| {
                    let text = part.map_or(label.clone(), |part| format!("{label} {:.0}%", part * 100.0));
                    ui.label(RichText::new(text).size(14.0));
                    if *can_stop && quiet_button(ui, "Cancel", true).clicked() {
                        launch::STOP.store(true, Ordering::Relaxed);
                    }
                });
            } else if let Some((text, good)) = news {
                ui.label(RichText::new(text).size(14.0).color(if *good { CREAM } else { POLLEN }));
            }
        });
    }

    fn questions(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() {
            let with = self.confirm.as_ref().is_some_and(|start| start.plugins);
            let heading = if with { "Discord is open without the mod" } else { "Discord is open with the mod" };
            match question(ctx, heading, "Restarting it ends any call you're in.", "Restart Discord") {
                Some(true) => {
                    if let Some(start) = self.confirm.take() {
                        self.start(ctx, start, true);
                    }
                }
                Some(false) => self.confirm = None,
                None => {}
            }
        }
        if self.confirm_uninstall {
            match question(ctx, "Uninstall Rustcordia?", "Discord stays, and so do your plugin settings.", "Uninstall") {
                Some(true) => {
                    self.confirm_uninstall = false;
                    match launch::uninstall(&self.home, self.picked.as_ref()) {
                        Ok(()) => {
                            win::inform("Rustcordia is uninstalled. Discord itself wasn't changed.");
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(err) => self.shared().news = Some((err.to_string(), false)),
                    }
                }
                Some(false) => self.confirm_uninstall = false,
                None => {}
            }
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A cordia flower: five wide, notched petals around a pale throat.
fn flower(painter: &egui::Painter, at: Pos2, size: f32, turn: f32) {
    for petal in 0..5 {
        let angle = turn + petal as f32 * TAU / 5.0;
        let (sin, cos) = angle.sin_cos();
        let place = |x: f32, y: f32| at + size * vec2(x * cos - y * sin, x * sin + y * cos);
        let curve = |points: [(f32, f32); 4]| CubicBezierShape::from_points_stroke(points.map(|(x, y)| place(x, y)), false, Color32::TRANSPARENT, Stroke::NONE).flatten(Some(0.2));
        let mut edge = curve([(0.0, -0.1), (-0.5, -0.32), (-0.56, -1.06), (0.0, -0.95)]);
        edge.extend(curve([(0.0, -0.95), (0.56, -1.06), (0.5, -0.32), (0.0, -0.1)]));
        // Each half is convex seen from the middle of the petal, so a fan of
        // triangles from there fills the notch correctly.
        let fill = if petal % 2 == 0 { PETAL } else { PETAL_LIT };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(place(0.0, -0.55), fill);
        for &point in &edge {
            mesh.colored_vertex(point, fill);
        }
        for next in 1..edge.len() as u32 {
            mesh.add_triangle(0, next, next + 1);
        }
        painter.add(Shape::mesh(mesh));
        painter.add(Shape::closed_line(edge, Stroke::new(size * 0.03, SHADE)));
        for vein in [-0.12_f32, 0.0, 0.12] {
            painter.line_segment([place(vein * 0.4, -0.28), place(vein * 1.5, -0.66)], Stroke::new(size * 0.012, SHADE.gamma_multiply(0.45)));
        }
    }
    painter.circle(at, size * 0.17, POLLEN, Stroke::new(size * 0.03, SHADE));
}

fn card(ui: &mut Ui, discord: &Discord, picked: bool, supported: Option<bool>, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 56.0), if enabled { Sense::click() } else { Sense::hover() });
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let name = discord.name.clone();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, picked, &name));
    let lit = enabled && (response.hovered() || response.has_focus());
    let painter = ui.painter();
    let edge = if picked { Stroke::new(2.0, PETAL) } else { Stroke::new(1.0, if lit { MIST } else { STEM }) };
    painter.rect(rect, CornerRadius::same(10), if picked || lit { BED } else { LEAF }, edge, StrokeKind::Inside);
    let dot = pos2(rect.left() + 24.0, rect.center().y);
    painter.circle_stroke(dot, 8.0, Stroke::new(2.0, if picked { PETAL } else { MIST }));
    if picked {
        painter.circle_filled(dot, 4.0, PETAL);
    }
    let version = discord.version.as_ref().map_or("Unknown version".to_owned(), |version| format!("Version {version}"));
    painter.text(pos2(rect.left() + 46.0, rect.center().y - 10.0), Align2::LEFT_CENTER, &discord.name, FontId::proportional(16.0), CREAM);
    painter.text(pos2(rect.left() + 46.0, rect.center().y + 11.0), Align2::LEFT_CENTER, version, FontId::proportional(13.0), MIST);
    let (label, color) = match supported {
        Some(true) => ("Supported", MIST),
        _ => ("Not tested", POLLEN),
    };
    painter.text(pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, label, FontId::proportional(13.0), color);
    response
}

fn button(ui: &mut Ui, text: &str, font: FontId, pad: Vec2, enabled: bool, paint: impl FnOnce(&egui::Painter, Rect, bool) -> Color32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, CREAM);
    let (rect, response) = ui.allocate_exact_size(galley.size() + 2.0 * pad, if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let lit = enabled && (response.hovered() || response.has_focus());
    let color = paint(ui.painter(), rect, lit);
    let color = if enabled { color } else { color.gamma_multiply(0.45) };
    ui.painter().galley_with_override_text_color(rect.min + pad, galley, color);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

fn big_button(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    button(ui, text, title(19.0), vec2(26.0, 13.0), enabled, |painter, rect, lit| {
        let fill = if !enabled { BED } else if lit { PETAL_LIT } else { PETAL };
        painter.rect_filled(rect, 12.0, fill);
        if enabled { SHADE } else { CREAM }
    })
}

fn outline_button(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    button(ui, text, FontId::proportional(15.0), vec2(16.0, 9.0), enabled, |painter, rect, lit| {
        painter.rect(rect, 10.0, if lit { BED } else { LEAF }, Stroke::new(1.5, PETAL), StrokeKind::Inside);
        CREAM
    })
}

fn quiet_button(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    button(ui, text, FontId::proportional(14.0), vec2(8.0, 6.0), enabled, |painter, rect, lit| {
        if lit {
            painter.rect_filled(rect, 8.0, BED);
        }
        CREAM
    })
}

/// A tick box. True when it changed.
fn tick(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(14.0), CREAM);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 28.0, 24.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        *on = !*on;
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
    let square = Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), Vec2::splat(18.0));
    let edge = if response.hovered() || response.has_focus() { CREAM } else { MIST };
    ui.painter().rect(square, 5.0, if *on { PETAL } else { LEAF }, Stroke::new(1.5, if *on { PETAL } else { edge }), StrokeKind::Inside);
    if *on {
        let c = square.center();
        ui.painter().add(Shape::line(vec![c + vec2(-4.5, 0.0), c + vec2(-1.0, 3.5), c + vec2(4.5, -3.5)], Stroke::new(2.0, SHADE)));
    }
    let y = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(pos2(rect.left() + 28.0, y), galley, CREAM);
    response.clicked()
}

/// A question over the window: yes, no, or not answered yet.
fn question(ctx: &egui::Context, heading: &str, text: &str, yes: &str) -> Option<bool> {
    let mut answer = None;
    let frame = egui::Frame::new().fill(BED).stroke(Stroke::new(1.0, STEM)).corner_radius(14).inner_margin(24);
    let modal = egui::Modal::new(egui::Id::unique(heading)).frame(frame).show(ctx, |ui| {
        ui.set_width(330.0);
        ui.label(RichText::new(heading).font(title(20.0)));
        ui.label(RichText::new(text).size(14.0).color(MIST));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if big_button(ui, yes, true).clicked() {
                answer = Some(true);
            }
            if quiet_button(ui, "Cancel", true).clicked() {
                answer = Some(false);
            }
        });
    });
    if modal.should_close() && answer.is_none() {
        answer = Some(false);
    }
    answer
}

