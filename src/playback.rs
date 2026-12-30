use crate::media::{Action, Row, Worker};
use pulse_ui::{self as p, egui::*};

pub struct Page {
    worker: Worker,
    sessions: Option<Result<Vec<Row>, String>>,
    selected: Option<u64>,
    pending: bool,
    feedback: Option<Result<String, String>>,
}

// Consume before drawing navigation or buttons: egui also treats modified
// Space as a click on the currently focused widget.
pub fn take_shortcut(ctx: &Context) -> Option<Key> {
    ctx.input_mut(|input| {
        if !input.focused {
            return None;
        }
        let mut shortcut = None;
        input.events.retain(|event| {
            if let Event::Key {
                key,
                pressed: true,
                modifiers,
                repeat,
                ..
            } = event
                && matches!(key, Key::Space | Key::ArrowLeft | Key::ArrowRight)
                && modifiers.ctrl
                && !modifiers.alt
                && !modifiers.shift
            {
                if !repeat {
                    shortcut.get_or_insert(*key);
                }
                return false;
            }
            true
        });
        shortcut
    })
}

fn label(value: &str, fallback: &'static str) -> String {
    if value.is_empty() {
        fallback.into()
    } else {
        value.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

impl Page {
    pub fn new(ctx: &Context) -> Self {
        Self {
            worker: Worker::start(ctx),
            sessions: None,
            selected: None,
            pending: false,
            feedback: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, t: p::Palette, shortcut: Option<Key>) {
        if let Some(reply) = self.worker.reply.take() {
            self.pending = false;
            self.feedback = Some(reply);
        }
        if let Some(result) = self.worker.frame.take() {
            if result.is_err() {
                self.pending = false;
                self.selected = None;
            } else if let Ok(rows) = &result
                && self
                    .selected
                    .is_some_and(|id| !rows.iter().any(|row| row.id == id))
            {
                self.selected = None;
                self.feedback = Some(Err(
                    "The selected session ended. Select another player.".into()
                ));
            }
            self.sessions = Some(result);
        }
        p::header(ui, "Playback", |ui| {
            if ui
                .add_enabled(!self.pending, Button::new("Refresh"))
                .clicked()
            {
                *self = Self::new(ui.ctx());
            }
            if self.pending {
                ui.spinner();
            }
        });
        let rows = match &self.sessions {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading Windows media sessions…");
                });
                return;
            }
            Some(Err(error)) => {
                p::empty(
                    ui,
                    t,
                    "\u{e7ba}",
                    "Playback unavailable",
                    &format!(
                        "{error}\nWindows 10 version 1809 or newer is required. Open a player and refresh. Mixer controls remain separate."
                    ),
                );
                return;
            }
            Some(Ok(rows)) if rows.is_empty() => {
                p::empty(
                    ui,
                    t,
                    "\u{e768}",
                    "No media sessions",
                    "Start playback in an app that shares media controls with Windows. Not every app in Mixer does. This list updates automatically.",
                );
                return;
            }
            Some(Ok(rows)) => rows,
        };
        if let Some(row) = rows.iter().find(|r| Some(r.id) == self.selected) {
            let track = &row.track;
            p::panel(ui, t, |ui| {
                ui.horizontal(|ui| {
                    p::badge(ui, t, &format!("#{}   /   {}", row.id, track.status()));
                    let title = label(&track.title, "Untitled media");
                    ui.add(Label::new(p::section(&title)).truncate())
                        .on_hover_text(title);
                });
                let details = [&track.artist, &track.album, &track.subtitle]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(|s| label(s, ""))
                    .collect::<Vec<_>>()
                    .join("   /   ");
                if !details.is_empty() {
                    ui.add(Label::new(details.as_str()).truncate())
                        .on_hover_text(details);
                }
                let source = label(&track.source, "Unknown player");
                ui.add(Label::new(p::small(t, &source)).truncate())
                    .on_hover_text(source);
                if let Some(reason) = track.blocked() {
                    ui.colored_label(t.warning, reason);
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    for (action, key, hint) in [
                        (Action::Previous, Some(Key::ArrowLeft), "Ctrl+Left"),
                        (track.play_pause(), Some(Key::Space), "Ctrl+Space"),
                        (Action::Next, Some(Key::ArrowRight), "Ctrl+Right"),
                        (Action::Stop, None, "Stop this session"),
                    ] {
                        let enabled = !self.pending && track.supports(action);
                        let button = ui
                            .push_id((row.id, action.label()), |ui| {
                                ui.add_enabled(enabled, Button::new(action.label()))
                            })
                            .inner
                            .on_hover_text(hint)
                            .on_disabled_hover_text("Not available for this session right now.");
                        if enabled && (button.clicked() || (shortcut.is_some() && key == shortcut))
                        {
                            self.pending = self.worker.send(row, action);
                            self.feedback = (!self.pending).then(|| {
                                Err("Playback service busy. Refresh and try again.".into())
                            });
                        }
                    }
                });
            });
        } else {
            ui.label("Select a media session to control it. Other players and mixer levels stay unchanged.");
        }
        if let Some(message) = &self.feedback {
            match message {
                Ok(text) => ui.label(p::small(t, text)),
                Err(text) => ui.colored_label(t.warning, text),
            };
        }
        ui.horizontal(|ui| {
            ui.label(p::section("Media sessions"));
            p::badge(ui, t, &rows.len().to_string());
            ui.label(p::small(
                t,
                "All outputs   /   Select a row, not an app group",
            ));
        });
        ScrollArea::vertical().id_salt("players").show(ui, |ui| {
            for row in rows {
                let track = &row.track;
                let source = label(&track.source, "Unknown player");
                let title = label(&track.title, "Untitled media");
                let detail = format!(
                    "{}   /   {}   /   {}{}",
                    track.status(),
                    source,
                    label(&track.artist, "No artist"),
                    if track.blocked().is_some() {
                        "   /   Read only"
                    } else {
                        ""
                    },
                );
                let r = ui
                    .push_id(row.id, |ui| {
                        p::item(
                            ui,
                            t,
                            &format!("#{}   {}", row.id, title),
                            &detail,
                            self.selected == Some(row.id),
                        )
                    })
                    .inner;
                if r.on_hover_text(format!("{title}\n{detail}")).clicked() && !self.pending {
                    self.selected = Some(row.id);
                    self.feedback = None;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_space_is_consumed_once_before_focused_buttons_can_use_it() {
        let ctx = Context::default();
        for (repeat, expected) in [(false, Some(Key::Space)), (true, None)] {
            let input = RawInput {
                focused: true,
                events: vec![Event::Key {
                    key: Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat,
                    modifiers: Modifiers::CTRL,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                assert_eq!(take_shortcut(ctx), expected);
                assert!(!ctx.input(|i| i.key_pressed(Key::Space)));
            });
        }
    }
}
