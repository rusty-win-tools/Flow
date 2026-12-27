use crate::{Change, Device, Dialog, Flow, audio::Level};
use pulse_ui::{self as p, egui::*};

fn slider(ui: &mut Ui, level: Level, peak: Option<u8>, width: f32) -> Option<Change> {
    let mut change = None;
    ui.horizontal(|ui| {
        let mut volume = level.volume;
        if ui
            .add_sized(
                [88., p::CONTROL],
                Button::new(if level.muted { "Unmute" } else { "Mute" }).selected(level.muted),
            )
            .clicked()
        {
            change = Some(Change::Mute(!level.muted));
        }
        ui.spacing_mut().slider_width = (width - 232.).max(80.);
        let r = ui.add(
            Slider::new(&mut volume, 0..=100)
                .show_value(false)
                .trailing_fill(true),
        );
        if r.changed() {
            change = Some(Change::Volume(volume));
        }
        ui.add_sized(
            [50., p::CONTROL],
            Label::new(RichText::new(format!("{volume}%")).font(p::bold(p::BODY))),
        );
        ui.add_sized(
            [62., p::CONTROL],
            Label::new(
                RichText::new(peak.map_or_else(|| "Idle".into(), |v| format!("Pk {v}%")))
                    .size(p::CAPTION),
            ),
        );
    });
    change
}

impl Flow {
    fn level(&mut self, ui: &mut Ui, device: &Device) {
        let t = self.shell.t;
        if let Some(level) = device.level {
            if let Some(change) = slider(ui, level, device.peak, ui.available_width()) {
                self.set(device, None, change);
            }
            if let Some(peak) = device.peak {
                p::meter(
                    ui,
                    t,
                    f32::from(peak) / 100.,
                    if peak >= 96 { t.danger } else { t.accent },
                );
            }
        } else {
            ui.label(p::small(t, "Volume control is not exposed by this device."));
        }
    }
    pub fn mixer(&mut self, ui: &mut Ui, device: &Device, devices: &[Device]) {
        let t = self.shell.t;
        p::panel(ui, t, |ui| {
            ui.horizontal(|ui| {
                ui.label(p::section("Output"));
                ComboBox::from_id_salt("output")
                    .width((ui.available_width() - 140.).max(150.))
                    .truncate()
                    .selected_text(&device.name)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.chosen, None, "Follow Windows default");
                        for d in devices.iter().filter(|d| !d.input) {
                            ui.selectable_value(&mut self.chosen, Some(d.id.clone()), &d.name);
                        }
                    })
                    .response
                    .on_hover_text(
                        "Choose which mix to view. Change Windows defaults under Outputs.",
                    );
                p::badge(
                    ui,
                    t,
                    if device.default {
                        "Default"
                    } else {
                        "Monitoring"
                    },
                );
            });
            self.level(ui, device);
        });
        ui.horizontal(|ui| {
            ui.label(p::section("Applications"));
            p::badge(ui, t, &format!("{}", device.apps.len()));
            p::search(
                ui,
                &mut self.search,
                "Find app   Ctrl+F",
                ui.available_width() - 168.,
            );
            ui.checkbox(&mut self.active_only, "Active only");
        });
        if !device.mix_loaded {
            ui.label(p::small(
                t,
                "Waiting for audio sessions. Refresh if the output is unavailable.",
            ));
            return;
        }
        let mut query = p::TextFilter::new(self.search.trim());
        let visible: Vec<_> = device
            .apps
            .iter()
            .filter(|a| (!self.active_only || a.active > 0) && query.matches(&a.name))
            .collect();
        if visible.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e995}",
                "No matching audio sessions",
                "Play audio on this output or change the filters. New sessions appear automatically.",
            );
            return;
        }
        ScrollArea::vertical()
            .id_salt(&device.id)
            .auto_shrink([false; 2])
            .show_rows(ui, 102., visible.len(), |ui, range| {
                for i in range {
                    let app = visible[i];
                    ui.push_id(&app.key, |ui| {
                        let (rect, r) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 102.), Sense::hover());
                        ui.painter().rect_filled(rect, p::CARD, t.panel);
                        let inner = rect.shrink2(vec2(p::INSET, 10.));
                        let label = Rect::from_min_size(inner.min, vec2(inner.width() * 0.48, 24.));
                        p::text(ui, label, &app.name, p::bold(p::BODY), t.ink, Align::Min);
                        let detail = format!(
                            "{}/{} active{}{}",
                            app.active,
                            app.count,
                            if app.mixed { "   /   Mixed levels" } else { "" },
                            if app.level.muted { "   /   Muted" } else { "" }
                        );
                        p::text(
                            ui,
                            Rect::from_min_max(
                                pos2(label.right(), label.top()),
                                pos2(inner.right(), label.bottom()),
                            ),
                            &detail,
                            FontId::proportional(p::CAPTION),
                            if app.active > 0 { t.accent } else { t.sub },
                            Align::Max,
                        );
                        let controls =
                            Rect::from_min_max(pos2(inner.left(), label.bottom() + 4.), inner.max);
                        ui.scope_builder(UiBuilder::new().max_rect(controls), |ui| {
                            if let Some(change) = slider(ui, app.level, app.peak, inner.width()) {
                                self.set(device, Some(&app.key), change);
                            }
                        });
                        let bar = Rect::from_min_size(
                            pos2(inner.left(), rect.bottom() - 13.),
                            vec2(inner.width(), 4.),
                        );
                        ui.painter().rect_filled(bar, 2, t.line);
                        if let Some(peak) = app.peak
                            && peak > 0
                        {
                            ui.painter().rect_filled(
                                Rect::from_min_size(
                                    bar.min,
                                    vec2(bar.width() * f32::from(peak) / 100., 4.),
                                ),
                                2,
                                t.accent,
                            );
                        }
                        r.on_hover_text(&app.key);
                    });
                }
            });
    }
    pub fn endpoints(&mut self, ui: &mut Ui, devices: &[Device]) {
        let t = self.shell.t;
        let input = self.page == 2;
        let mut entries = devices.iter().filter(|d| d.input == input).peekable();
        if entries.peek().is_none() {
            p::empty(
                ui,
                t,
                "\u{e74f}",
                "No active devices",
                "Connect a device or check Windows Sound settings.",
            );
            return;
        }
        ui.label(p::small(
            t,
            "Default covers general sound and media. Calls is the Windows communications role.",
        ));
        ScrollArea::vertical().id_salt(input).show(ui, |ui| {
            for d in entries {
                ui.push_id(&d.id, |ui| {
                    p::panel(ui, t, |ui| {
                        ui.add(Label::new(p::section(&d.name)).wrap());
                        self.level(ui, d);
                        ui.horizontal_wrapped(|ui| {
                            for (role, set, calls) in
                                [("Default", d.default, false), ("Calls", d.calls, true)]
                            {
                                if set {
                                    p::badge(ui, t, role);
                                } else if ui
                                    .button(if calls {
                                        "Use for calls"
                                    } else {
                                        "Make default"
                                    })
                                    .clicked()
                                {
                                    self.dialog =
                                        Some(Dialog::Switch(d.id.clone(), d.name.clone(), calls));
                                }
                            }
                            if !input && ui.button("View mix").clicked() {
                                self.chosen = Some(d.id.clone());
                                self.page = 0;
                            }
                        });
                        if !d.channels.is_empty() {
                            ui.collapsing(format!("Channels ({})", d.channels.len()), |ui| {
                                for (i, &value) in d.channels.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let name = match (d.channels.len(), i) {
                                            (2, 0) => "Left".to_owned(),
                                            (2, 1) => "Right".to_owned(),
                                            _ => format!("Channel {}", i + 1),
                                        };
                                        ui.add_sized([100., p::CONTROL], Label::new(name));
                                        let mut volume = value;
                                        ui.spacing_mut().slider_width = ui.available_width() - 96.;
                                        if ui
                                            .add(Slider::new(&mut volume, 0..=100).suffix("%"))
                                            .changed()
                                        {
                                            self.set(d, None, Change::Channel(i as u32, volume));
                                        }
                                    });
                                }
                            });
                        }
                    });
                });
            }
        });
    }
    pub fn profiles(&mut self, ui: &mut Ui, devices: &[Device]) {
        let t = self.shell.t;
        if self.profiles.is_empty() {
            p::empty(
                ui,
                t,
                "\u{e8f1}",
                "Save a mix for later",
                "Set levels in Mixer, then save a profile for this output. Applying a profile only affects matching open apps.",
            );
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            for (name, profile) in &self.profiles {
                let available = devices.iter().any(|d| d.id == profile.device);
                p::panel(ui, t, |ui| {
                    ui.label(p::section(name));
                    ui.label(format!(
                        "{}   /   {}%   /   {} apps",
                        profile.name,
                        profile.master.volume,
                        profile.apps.len()
                    ));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                available,
                                Button::new(if available {
                                    "Apply mix"
                                } else {
                                    "Device offline"
                                }),
                            )
                            .clicked()
                        {
                            self.dialog = Some(Dialog::Apply(name.clone()));
                        }
                        if ui.button("Remove").clicked() {
                            self.dialog = Some(Dialog::Remove(name.clone()));
                        }
                    });
                });
            }
        });
    }
}
