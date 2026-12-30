#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod media;
mod playback;
mod policy;
mod views;
use audio::{Change, Command, Device, Profile, View, Worker};
use pulse_ui::{self as p, eframe, egui::*, native};
use std::{collections::BTreeMap, fs, sync::Arc};

const PLAYBACK: usize = 4;
const PAGES: [(&str, &str); 5] = [
    ("\u{e995}", "Mixer"),
    ("\u{e767}", "Outputs"),
    ("\u{e720}", "Inputs"),
    ("\u{e8f1}", "Profiles"),
    ("\u{e768}", "Playback"),
];
enum Dialog {
    Save(String, Profile),
    Remove(String),
    Apply(String),
    Switch(String, String, bool),
}
struct Flow {
    shell: p::Shell,
    page: usize,
    worker: Worker,
    playback: Option<playback::Page>,
    devices: Arc<Vec<Device>>,
    observing: Option<View>,
    hotkey: Option<native::Hotkey>,
    chosen: Option<String>,
    search: String,
    active_only: bool,
    dialog: Option<Dialog>,
    profiles: BTreeMap<String, Profile>,
    loaded: bool,
}
impl Flow {
    fn new(cc: &eframe::CreationContext<'_>, mut shell: p::Shell) -> Self {
        let hotkey = native::Hotkey::register(
            &cc.egui_ctx,
            native::window(cc),
            native::MOD_CONTROL | native::MOD_ALT,
            b'M' as u32,
        )
        .ok();
        let profiles = match fs::read(shell.dir.join("profiles.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                shell.notice("Could not read saved profiles.");
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Self {
            shell,
            hotkey,
            page: 0,
            worker: Worker::start(&cc.egui_ctx),
            playback: None,
            devices: Arc::default(),
            observing: None,
            chosen: None,
            search: String::new(),
            active_only: false,
            dialog: None,
            profiles,
            loaded: false,
        }
    }
    fn command(&mut self, cmd: Command) {
        if self.worker.send.try_send(cmd).is_err() {
            self.shell
                .notice("Audio service busy or disconnected. Refresh to reconnect.");
        }
    }
    fn set(&mut self, device: &Device, app: Option<&str>, change: Change) {
        self.command(Command::Set {
            device: device.id.clone(),
            app: app.map(str::to_owned),
            change,
        });
    }
    fn save(&mut self, profiles: BTreeMap<String, Profile>) -> bool {
        match p::save(
            &self.shell.dir.join("profiles.json"),
            serde_json::to_vec(&profiles).unwrap(),
        ) {
            Ok(()) => {
                self.profiles = profiles;
                true
            }
            Err(e) => {
                self.shell.notice(e.to_string());
                false
            }
        }
    }
    fn modal(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let t = self.shell.t;
        let closed = match &mut dialog {
            Dialog::Save(name, profile) => p::dialog(ctx, t, "Save mix", |ui| {
                ui.label(format!(
                    "{}   /   {} applications",
                    profile.name,
                    profile.apps.len()
                ));
                ui.add(
                    TextEdit::singleline(name)
                        .hint_text("Name your mix")
                        .margin(Margin::symmetric(10, 8))
                        .desired_width(f32::INFINITY)
                        .char_limit(50),
                );
                ui.horizontal(|ui| {
                    let exists = self.profiles.contains_key(name.trim());
                    if ui
                        .add_enabled(
                            !name.trim().is_empty() && (exists || self.profiles.len() < 80),
                            Button::new(if exists {
                                "Replace profile"
                            } else {
                                "Save profile"
                            }),
                        )
                        .clicked()
                    {
                        let mut next = self.profiles.clone();
                        next.insert(name.trim().into(), profile.clone());
                        return self.save(next);
                    }
                    ui.button("Cancel").clicked()
                })
                .inner
            }),
            Dialog::Remove(name) => p::dialog(ctx, t, "Remove profile?", |ui| {
                ui.label(format!(
                    "Remove {name} from this PC? Current audio levels will not change."
                ));
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("Remove").color(t.danger)).clicked() {
                        let mut next = self.profiles.clone();
                        next.remove(name.as_str());
                        return self.save(next);
                    }
                    ui.button("Cancel").clicked()
                })
                .inner
            }),
            Dialog::Apply(name) => p::dialog(ctx, t, "Apply saved mix?", |ui| {
                let Some(profile) = self.profiles.get(name.as_str()).cloned() else {
                    return true;
                };
                ui.label(format!(
                    "{name} on {}   /   {}%   /   {}",
                    profile.name,
                    profile.master.volume,
                    if profile.master.muted {
                        "Muted"
                    } else {
                        "Unmuted"
                    }
                ));
                ui.label("Updates the master and matching open apps on this output. Other devices are not changed.");
                ui.horizontal(|ui| {
                    if p::primary(ui, t, "Apply").clicked() {
                        self.command(Command::Set {
                            device: profile.device.clone(),
                            app: None,
                            change: Change::Apply(profile),
                        });
                        return true;
                    }
                    ui.button("Cancel").clicked()
                })
                .inner
            }),
            Dialog::Switch(id, name, calls) => p::dialog(ctx, t, "Change Windows default?", |ui| {
                ui.label(format!(
                    "Use {name} for {}?",
                    if *calls {
                        "communications"
                    } else {
                        "general sound and media"
                    }
                ));
                ui.label(p::small(
                    t,
                    "Some apps keep their existing device until reopened.",
                ));
                ui.horizontal(|ui| {
                    if p::primary(ui, t, "Switch device").clicked() {
                        self.command(Command::Set {
                            device: id.clone(),
                            app: None,
                            change: Change::Default(*calls),
                        });
                        return true;
                    }
                    ui.button("Cancel").clicked()
                })
                .inner
            }),
        };
        if !closed {
            self.dialog = Some(dialog);
        }
    }
    fn sample(&mut self) {
        if let Some(frame) = self.worker.frame.take() {
            self.devices = frame;
            self.loaded = true;
            if self
                .chosen
                .as_ref()
                .is_some_and(|key| !self.devices.iter().any(|d| &d.id == key))
            {
                self.chosen = None;
            }
        }
        if let Some(text) = self.worker.notice.take() {
            self.loaded = true;
            self.shell.notice(text);
        }
    }
    fn observe(&mut self, ctx: &Context) {
        let view = ctx.input(|i| View {
            page: self.page,
            output: self.chosen.clone(),
            focused: i.focused,
            minimized: self.page == PLAYBACK || i.viewport().minimized == Some(true),
        });
        if self.observing.as_ref() != Some(&view) {
            match self.worker.send.try_send(Command::Observe(view.clone())) {
                Ok(()) => self.observing = Some(view),
                Err(std::sync::mpsc::TrySendError::Full(_)) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
                Err(_) => {
                    self.loaded = true;
                    self.observing = Some(view);
                    self.shell
                        .notice("Audio service unavailable. Refresh to reconnect.");
                }
            }
        }
    }
}

impl eframe::App for Flow {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self
            .hotkey
            .as_ref()
            .and_then(native::Hotkey::take)
            .is_some()
        {
            self.page = 0;
            self.observing = None;
        }
        self.sample();
        if self.dialog.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::M))
        {
            self.page = PLAYBACK;
        }
        let playback_key = if self.page == PLAYBACK && self.dialog.is_none() {
            playback::take_shortcut(ctx)
        } else {
            None
        };
        self.shell.nav(
            ctx,
            &mut self.page,
            &PAGES,
            if self.hotkey.is_some() {
                "Ctrl+Alt+M    Mixer"
            } else {
                "Shortcut in use"
            },
        );
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if self.page != PLAYBACK || minimized {
            self.playback = None;
        }
        let devices = self.devices.clone();
        let output = devices
            .iter()
            .filter(|d| !d.input)
            .find(|d| self.chosen.as_ref() == Some(&d.id))
            .or_else(|| devices.iter().find(|d| !d.input && d.default))
            .or_else(|| devices.iter().find(|d| !d.input));
        let t = self.shell.t;
        p::body(t).show(ctx, |ui| {
            if self.page == PLAYBACK {
                if !minimized {
                    self.playback
                        .get_or_insert_with(|| playback::Page::new(ctx))
                        .show(ui, t, playback_key);
                }
                return;
            }
            p::header(ui, PAGES[self.page].1, |ui| {
                if matches!(self.page, 0 | 3)
                    && let Some(d) = output
                    && d.mix_loaded
                    && d.level.is_some()
                    && p::primary(ui, t, "Save mix").clicked()
                {
                    self.dialog = Some(Dialog::Save(String::new(), d.profile().unwrap()));
                }
                if ui.button("Refresh").clicked() {
                    use std::sync::mpsc::TrySendError;
                    match self.worker.send.try_send(Command::Refresh) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            self.shell.notice("Audio service busy. Try again shortly.")
                        }
                        Err(TrySendError::Disconnected(_)) => {
                            self.worker = Worker::start(ctx);
                            self.observing = None;
                            self.loaded = false;
                            ctx.request_repaint();
                        }
                    }
                }
                if matches!(self.page, 1 | 2)
                    && ui.button("Sound settings").clicked()
                    && let Err(e) = std::process::Command::new("explorer.exe")
                        .arg("ms-settings:sound")
                        .spawn()
                {
                    self.shell.notice(e.to_string());
                }
            });
            if !self.loaded {
                ui.spinner();
                return;
            }
            match self.page {
                0 => {
                    if let Some(device) = output {
                        self.mixer(ui, device, &devices);
                    } else {
                        p::empty(
                            ui,
                            t,
                            "\u{e74f}",
                            "No output connected",
                            "Connect speakers or headphones and refresh.",
                        );
                    }
                }
                1 | 2 => self.endpoints(ui, &devices),
                _ => self.profiles(ui, &devices),
            }
        });
        self.modal(ctx);
        self.observe(ctx);
        self.shell.finish(ctx);
    }
}
fn main() {
    p::run("Flow", Flow::new)
}
