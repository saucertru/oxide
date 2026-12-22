//! The installer's window.

use super::*;

const SETUP_SIZE: Vec2 = vec2(680.0, 440.0);
const ART: f32 = 260.0;

#[derive(Clone, PartialEq)]
enum Step {
    Welcome,
    Installing(f32),
    Done,
    Failed(String),
}

struct Setup {
    home: Home,
    exe: std::path::PathBuf,
    step: Arc<Mutex<Step>>,
    open: bool,
}

pub fn show(home: Home, exe: std::path::PathBuf) -> Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/oxide.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Oxide Setup")
            .with_inner_size(SETUP_SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native("Oxide Setup", options, Box::new(move |cc| {
        dress(&cc.egui_ctx);
        Ok(Box::new(Setup { home, exe, step: Arc::new(Mutex::new(Step::Welcome)), open: true }))
    }))
    .map_err(|err| format!("The installer couldn't open its window: {err}").into())
}

impl Setup {
    fn begin(&self, ctx: &egui::Context) {
        *self.step.lock().unwrap_or_else(PoisonError::into_inner) = Step::Installing(0.0);
        let (home, exe, step, ctx) = (self.home.clone(), self.exe.clone(), self.step.clone(), ctx.clone());
        thread::spawn(move || {
            let set = |next: Step| {
                *step.lock().unwrap_or_else(PoisonError::into_inner) = next;
                ctx.request_repaint();
            };
            let progress = |part: f32| set(Step::Installing(part));
            match crate::setup::install(&home, &exe, &progress) {
                Ok(()) => set(Step::Done),
                Err(err) => set(Step::Failed(err.to_string())),
            }
        });
    }
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let step = self.step.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, LEAF);

        // The art panel: the logo, whose O fills as the files go in, and the name.
        let art = Rect::from_min_size(all.min, vec2(ART, all.height()));
        let painter = ui.painter_at(art);
        painter.rect_filled(art, 0.0, SHADE);
        let lit = if let Step::Installing(part) = step { part } else { 1.0 };
        bubble(&painter, pos2(art.center().x, art.top() + 124.0), 172.0, lit);
        painter.text(pos2(art.left() + 28.0, art.bottom() - 74.0), Align2::LEFT_CENTER, "Oxide", title(32.0), CREAM);
        painter.text(pos2(art.left() + 29.0, art.bottom() - 46.0), Align2::LEFT_CENTER, "Plugins for Discord Phoenix", FontId::proportional(14.0), MIST);

        let main = Rect::from_min_max(pos2(art.right(), all.top()), all.max).shrink2(vec2(34.0, 34.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(main), |ui| match &step {
            Step::Welcome => {
                ui.label(RichText::new("Install Oxide").font(title(28.0)));
                ui.add_space(4.0);
                for line in [
                    "Adds plugins and themes to Discord Phoenix, Discord's new app. Your account needs access to Phoenix.",
                    "It installs just for you, and Discord's own files aren't changed.",
                ] {
                    ui.label(RichText::new(line).size(15.0).color(MIST));
                }
                ui.add_space(6.0);
                let note = egui::Frame::new().fill(BED).corner_radius(10).inner_margin(egui::Margin::symmetric(14, 10));
                note.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Client mods are against Discord's Terms of Service. Try it on an alt first.").size(14.0).color(POLLEN));
                });
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        if big_button(ui, "Install", true).clicked() {
                            self.begin(&ctx);
                        }
                        ui.add_space(4.0);
                        if quiet_button(ui, "Cancel", true).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Installs to {}", self.home.dir.display())).size(12.0).color(MIST));
                });
            }
            Step::Installing(part) => {
                ui.label(RichText::new("Installing...").font(title(28.0)));
                ui.add_space(18.0);
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
                ui.painter().rect_filled(bar, 5.0, BED);
                let mut done = bar;
                done.set_width(bar.width() * part.clamp(0.02, 1.0));
                ui.painter().rect_filled(done, 5.0, PETAL);
                ui.add_space(6.0);
                let what = if *part < 0.9 { "Unpacking files" } else { "Adding shortcuts" };
                ui.label(RichText::new(format!("{what}  {:.0}%", part * 100.0)).size(14.0).color(MIST));
                ctx.request_repaint();
            }
            Step::Done => {
                ui.label(RichText::new("You're all set").font(title(28.0)));
                ui.add_space(4.0);
                for line in [
                    "Oxide is in your Start Menu and on your desktop.",
                    "Start Discord from it, then open User Settings and look for Oxide Settings.",
                ] {
                    ui.label(RichText::new(line).size(15.0).color(MIST));
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        if big_button(ui, "Finish", true).clicked() {
                            if self.open {
                                let _ = std::process::Command::new(self.home.exe()).arg("--window").spawn();
                            }
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    ui.add_space(6.0);
                    let mut open = self.open;
                    if tick(ui, &mut open, "Open Oxide") {
                        self.open = open;
                    }
                });
            }
            Step::Failed(why) => {
                ui.label(RichText::new("It didn't install").font(title(28.0)));
                ui.add_space(4.0);
                ui.label(RichText::new(why).size(15.0).color(POLLEN));
                ui.label(RichText::new("If an antivirus stopped it, check what it says, then try again.").size(15.0).color(MIST));
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        if big_button(ui, "Try again", true).clicked() {
                            self.begin(&ctx);
                        }
                        ui.add_space(4.0);
                        if quiet_button(ui, "Close", true).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            }
        });
    }
}
