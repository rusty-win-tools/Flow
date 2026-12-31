use anyhow::{Context, Result, anyhow, bail, ensure};
use rusty_flow_engine::{
    audio::{Change, Device, Mixer, Profile},
    media::{Action, Row, Worker},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Read},
    path::Path,
    time::Duration,
};

#[derive(Default)]
pub struct Engine {
    session: Option<File>,
    mixer: Option<Mixer>,
    devices: Vec<Device>,
    pin: Option<String>,
    selected: Option<usize>,
    inputs: bool,
    revision: u64,
    profiles: Option<Profiles>,
    playback: Option<(Worker, Vec<Row>)>,
    media_revision: u64,
}

type Profiles = BTreeMap<String, Profile>;
const MAX_PROFILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Adjustment {
    Volume { percent: u8 },
    Mute { muted: bool },
    Channel { channel: usize, percent: u8 },
    Default { calls: bool },
}

fn volume(percent: u8) -> Result<u8> {
    ensure!(percent <= 100, "Volume must be between 0 and 100%.");
    Ok(percent)
}

fn setting(
    device: &Device,
    app: Option<usize>,
    edit: Adjustment,
) -> Result<(Option<&str>, Change)> {
    let key = match app {
        Some(i) => {
            ensure!(
                !device.input && device.mix_loaded,
                "Select an output with a loaded mix."
            );
            Some(
                device
                    .apps
                    .get(i)
                    .context("Application no longer available.")?
                    .key
                    .as_str(),
            )
        }
        None => None,
    };
    let change = match edit {
        Adjustment::Volume { percent } => Change::Volume(volume(percent)?),
        Adjustment::Mute { muted } => Change::Mute(muted),
        Adjustment::Channel { channel, percent } if key.is_none() => {
            ensure!(channel < device.channels.len(), "Channel unavailable.");
            Change::Channel(channel as u32, volume(percent)?)
        }
        Adjustment::Default { calls } if key.is_none() => Change::Default(calls),
        _ => bail!("This operation only applies to devices."),
    };
    Ok((key, change))
}

fn profile_name(name: &str) -> Result<&str> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 50 && !name.chars().any(char::is_control),
        "Enter a profile name of up to 50 characters."
    );
    Ok(name)
}

fn read_profiles(file: &Path) -> Result<Profiles> {
    let mut data = Vec::new();
    match File::open(file) {
        Ok(file) => file.take(MAX_PROFILE_BYTES + 1).read_to_end(&mut data)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Profiles::new()),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        data.len() as u64 <= MAX_PROFILE_BYTES,
        "The profiles file exceeds 16 MiB."
    );
    let profiles: Profiles = serde_json::from_slice(&data)
        .context("Cannot read saved mixes. Your file has not been replaced.")?;
    ensure!(profiles.len() <= 80, "Too many saved profiles.");
    for (name, profile) in &profiles {
        profile_name(name)?;
        volume(profile.master.volume)?;
        for level in profile.apps.values() {
            volume(level.volume)?;
        }
    }
    Ok(profiles)
}

fn matching_profile(device: &Device, profile: &Profile) -> Result<Profile> {
    ensure!(
        !device.input && device.mix_loaded && device.level.is_some() && device.id == profile.device,
        "Select the original output and refresh before applying this mix."
    );
    let mut result = profile.clone();
    result
        .apps
        .retain(|key, _| device.apps.iter().any(|app| app.key == *key));
    Ok(result)
}

fn profile_review(device: &Device, saved: &Profile) -> Result<(Profile, Value)> {
    let result = matching_profile(device, saved)?;
    let apps: Vec<_> = device
        .apps
        .iter()
        .filter_map(|app| {
            let target = result.apps.get(&app.key)?;
            Some(json!({
                "name":app.name, "key":app.key, "current":app.level, "target":target,
                "count":app.count, "mixed":app.mixed
            }))
        })
        .collect();
    let review = json!({
        "output":device.name, "id":device.id, "current":device.level, "target":saved.master,
        "apps":apps, "unavailable":saved.apps.len() - result.apps.len()
    });
    Ok((result, review))
}

fn consent(request: &Value) -> Result<()> {
    ensure!(request["consent"] == true, "Confirm this action first.");
    Ok(())
}

impl Engine {
    fn own_session(&mut self) -> Result<()> {
        if self.session.is_none() {
            let file = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(crate::data_dir()?.join("session.lock"))?;
            file.try_lock()
                .context("Another Flow preview is open. Use its window or close it first.")?;
            self.session = Some(file);
        }
        Ok(())
    }

    fn refresh_devices(&mut self, force: bool) -> Result<bool> {
        let mixer = self
            .mixer
            .as_mut()
            .context("Connect to Windows audio first.")?;
        let (devices, selected) = mixer.read(self.pin.clone(), self.inputs)?;
        if !force && self.devices == devices && self.selected == selected {
            return Ok(false);
        }
        self.devices = devices;
        self.selected = selected;
        self.revision += 1;
        Ok(true)
    }

    fn refresh(&mut self) -> Result<Value> {
        self.refresh_devices(true)?;
        Ok(self.describe_mix())
    }

    fn describe_mix(&self) -> Value {
        let devices: Vec<_> =
            self.devices
                .iter()
                .map(|d| {
                    let apps: Vec<_> = d.apps.iter().map(|a| json!({
                "name": a.name, "key": a.key, "level": a.level, "active": a.active, "count": a.count,
                "mixed": a.mixed, "peak": a.peak
            })).collect();
                    json!({
                        "name": d.name, "id": d.id, "input": d.input, "standard": d.default, "calls": d.calls,
                        "level": d.level, "peak": d.peak, "channels": d.channels,
                        "loaded": d.mix_loaded, "apps": apps
                    })
                })
                .collect();
        json!({
            "devices": devices, "selected": self.selected, "revision": self.revision,
            "pinned": self.pin.is_some(), "inputs": self.inputs
        })
    }

    fn watch(&mut self, request: &Value) -> Result<Value> {
        let details = request["details"] == true;
        let outputs = request["outputs"] == true;
        let inputs = request["inputs"] == true;
        ensure!(
            !inputs || self.inputs && details,
            "Enable input controls on the Devices page before reading input peaks."
        );
        if inputs || outputs {
            consent(request)?;
        }
        let changed = request["rescan"] == true && self.refresh_devices(false)?;
        let state = changed.then(|| self.describe_mix());
        let samples = if inputs || outputs {
            self.mixer
                .as_mut()
                .context("Connect first.")?
                .measure(&self.devices, self.selected, details, outputs, inputs)
                .into_iter()
                .map(|(level, apps)| json!({"level":level,"apps":apps}))
                .collect()
        } else {
            Vec::new()
        };
        Ok(json!({"state":state, "samples":samples}))
    }

    fn selected(&self) -> Result<&Device> {
        self.selected
            .and_then(|i| self.devices.get(i))
            .context("Select a connected output first.")
    }

    fn profiles(&mut self, request: &Value, op: &str) -> Result<Value> {
        self.own_session()?;
        let path = crate::data_dir()?.join("profiles.json");
        let mut profiles = read_profiles(&path)?;
        if op != "profiles" {
            consent(request)?;
            let known = self.profiles.as_ref().context("Reload saved profiles.")?;
            ensure!(
                serde_json::to_vec(&profiles)? == serde_json::to_vec(known)?,
                "Saved profiles changed. Reload and try again."
            );
            let name = profile_name(request["name"].as_str().context("Choose a profile.")?)?;
            match op {
                "viewProfile" => {
                    let profile = profiles.get(name).context("Profile not found.")?;
                    ensure!(
                        self.devices
                            .iter()
                            .any(|d| !d.input && d.id == profile.device),
                        "Reconnect the original output first."
                    );
                    self.pin = Some(profile.device.clone());
                    return self.refresh();
                }
                "save" => {
                    let exists = profiles.contains_key(name);
                    ensure!(
                        !exists || request["replace"] == true,
                        "Confirm replacement of this profile."
                    );
                    ensure!(
                        exists || profiles.len() < 80,
                        "Remove a profile before saving another."
                    );
                    profiles.insert(
                        name.to_string(),
                        self.selected()?
                            .profile()
                            .context("Refresh the mix to read levels.")?,
                    );
                }
                "remove" => {
                    profiles.remove(name).context("Profile not found.")?;
                }
                "previewProfile" | "applyProfile" => {
                    let saved = profiles.get(name).context("Profile not found.")?;
                    let mixer = self.mixer.as_ref().context("Connect first.")?;
                    let device = mixer
                        .profile_device(&saved.device)
                        .map_err(|e| anyhow!(e))?;
                    let (profile, review) = profile_review(&device, saved)?;
                    if op == "previewProfile" {
                        return Ok(review);
                    }
                    ensure!(
                        request["review"] == review,
                        "The mix changed after preview. Review the matching sessions again."
                    );
                    mixer.change(&device.id, None, Change::Apply(profile))
                        .map_err(|e| anyhow!("The mix may have been partly applied. Refresh to check current levels. {e}"))?;
                    return self.refresh();
                }
                _ => bail!("Unknown profile command."),
            }
            let bytes = serde_json::to_vec(&profiles)?;
            ensure!(
                bytes.len() as u64 <= MAX_PROFILE_BYTES,
                "Remove a saved mix before exceeding 16 MiB."
            );
            crate::store::save(&path, bytes)?;
        }
        let current = self.selected().ok();
        let results: Vec<_> = profiles.iter().map(|(name, profile)| {
            let matching = current.and_then(|d| matching_profile(d, profile).ok());
            let apps: Vec<_> = current.into_iter().flat_map(|device| &device.apps).filter_map(|a| {
                let level = matching.as_ref()?.apps.get(&a.key)?;
                Some(json!({"name": a.name, "level": level}))
            }).collect();
            json!({
                "name": name, "output": profile.name, "master": profile.master, "count": profile.apps.len(),
                "connected": self.devices.iter().any(|d| !d.input && d.id == profile.device),
                "available": matching.is_some(), "matches": apps
            })
        }).collect();
        self.profiles = Some(profiles);
        Ok(json!(results))
    }

    fn players(&mut self, request: &Value) -> Result<Value> {
        consent(request)?;
        self.own_session()?;
        self.playback = None;
        let worker = Worker::start(&Duration::from_secs(8));
        let rows = worker
            .frame
            .receive()
            .context("Windows players timed out. Try again.")?
            .map_err(|e| anyhow!(e))?;
        self.playback = Some((worker, rows));
        self.show_players()
    }

    fn poll_players(&mut self) -> Result<Value> {
        let (worker, rows) = self
            .playback
            .as_mut()
            .context("Allow access to players first.")?;
        let Some(frame) = worker.frame.take() else {
            return Ok(Value::Null);
        };
        let next = frame.map_err(|e| anyhow!(e))?;
        if *rows == next {
            return Ok(Value::Null);
        }
        *rows = next;
        self.show_players()
    }

    fn show_players(&mut self) -> Result<Value> {
        let (_, rows) = self
            .playback
            .as_ref()
            .context("Allow access to players first.")?;
        let players: Vec<_> = rows.iter().map(|r| {
            let track = &r.track;
            let controls: Vec<_> = [Action::Previous, track.play_pause(), Action::Next, Action::Stop]
                .iter().map(|&action| json!({"label": action.label(), "enabled": track.supports(action)})).collect();
            json!({
                "id": r.id, "source": track.source, "title": track.title, "artist": track.artist,
                "album": track.album, "subtitle":track.subtitle, "status": track.status(), "blocked": track.blocked(), "actions": controls
            })
        }).collect();
        self.media_revision += 1;
        Ok(json!({"revision": self.media_revision, "players": players}))
    }

    fn send_player(&mut self, request: &Value) -> Result<Value> {
        consent(request)?;
        ensure!(
            request["revision"] == self.media_revision,
            "Refresh players and select again."
        );
        let (worker, rows) = self.playback.as_ref().context("Choose a player first.")?;
        let row = rows
            .iter()
            .find(|row| request["id"] == row.id)
            .context("Player unavailable.")?;
        let action = [
            Action::Previous,
            row.track.play_pause(),
            Action::Next,
            Action::Stop,
        ]
        .into_iter()
        .find(|&action| request["label"] == action.label() && row.track.supports(action))
        .context("This action isn't available on this player.")?;
        ensure!(
            worker.send(row, action),
            "Player unavailable. Refresh the list."
        );
        let Some(message) = worker.reply.receive() else {
            self.playback = None;
            bail!("No player response. Check the player before retrying.");
        };
        Ok(json!(message.map_err(|e| anyhow!(e))?))
    }

    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = request["op"].as_str().context("Select a Flow command.")?;
        match op {
            "players" => self.players(request),
            "pollPlayers" => self.poll_players(),
            "send" => self.send_player(request),
            "leave" => {
                self.playback = None;
                Ok(json!(true))
            }
            "connect" => {
                consent(request)?;
                self.own_session()?;
                self.mixer = Some(Mixer::connect()?);
                self.refresh()
            }
            "disconnect" => {
                self.mixer = None;
                self.inputs = false;
                self.pin = None;
                self.selected = None;
                self.devices.clear();
                self.revision += 1;
                self.profiles = None;
                Ok(json!(true))
            }
            "refresh" => self.refresh(),
            "profiles" | "remove" if self.mixer.is_none() => {
                ensure!(
                    request["revision"].is_null(),
                    "Flow disconnected. Reload saved profiles first."
                );
                self.profiles(request, op)
            }
            _ => {
                ensure!(self.mixer.is_some(), "Connect to Windows audio first.");
                ensure!(
                    request["revision"] == self.revision,
                    "This mixer changed. Refresh first."
                );
                match op {
                    "watch" => self.watch(request),
                    "select" => {
                        let index: Option<usize> =
                            serde_json::from_value(request["device"].clone())?;
                        self.pin = match index {
                            Some(i) => Some(
                                self.devices
                                    .get(i)
                                    .filter(|d| !d.input)
                                    .context("Choose an output.")?
                                    .id
                                    .clone(),
                            ),
                            None => None,
                        };
                        self.refresh()
                    }
                    "inputs" => {
                        consent(request)?;
                        self.inputs = request["enabled"]
                            .as_bool()
                            .context("Choose input visibility.")?;
                        self.refresh()
                    }
                    "set" => {
                        consent(request)?;
                        let index: usize = serde_json::from_value(request["device"].clone())?;
                        let device = self.devices.get(index).context("Choose a device.")?;
                        ensure!(!device.input || self.inputs, "Enable input controls first.");
                        let app: Option<usize> = serde_json::from_value(request["app"].clone())?;
                        let edit: Adjustment = serde_json::from_value(request["edit"].clone())?;
                        let (key, change) = setting(device, app, edit)?;
                        self.mixer
                            .as_ref()
                            .context("Mixer unavailable.")?
                            .change(&device.id, key, change)
                            .map_err(|e| anyhow!(e))?;
                        self.refresh()
                    }
                    "profiles" | "save" | "remove" | "previewProfile" | "applyProfile"
                    | "viewProfile" => self.profiles(request, op),
                    _ => bail!("Unknown Flow command."),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_flow_engine::audio::{AppMix, Level};

    fn fixture() -> Device {
        let level = Level {
            muted: true,
            volume: 24,
        };
        Device {
            id: "one".into(),
            name: "Headphones".into(),
            input: false,
            default: true,
            calls: false,
            channels: vec![25, 23],
            peak: None,
            mix_loaded: true,
            level: Some(level),
            apps: vec![AppMix {
                key: "test-player".into(),
                name: "Player".into(),
                level,
                peak: None,
                count: 2,
                active: 1,
                mixed: true,
            }],
        }
    }

    #[test]
    fn profiles_bind_to_output_and_only_matching_open_apps() {
        let mut device = fixture();
        let mut saved = device.profile().unwrap();
        saved.apps.insert("closed".into(), saved.master);
        let plan = matching_profile(&device, &saved).unwrap();
        assert_eq!(plan.apps.len(), 1);
        assert!(plan.apps["test-player"].muted);
        device.id = "different".into();
        assert!(matching_profile(&device, &saved).is_err());
    }

    #[test]
    fn review_includes_live_groups_and_detects_changed_levels_or_membership() {
        let mut device = fixture();
        let mut saved = device.profile().unwrap();
        saved.master.volume = 18;
        saved.apps.insert("closed".into(), saved.master);
        let (plan, first) = profile_review(&device, &saved).unwrap();
        assert_eq!(plan.apps.len(), 1);
        assert_eq!(first["unavailable"], 1);
        assert_eq!(first["apps"][0]["count"], 2);
        assert_ne!(first["current"], first["target"]);
        device.apps[0].count -= 1;
        let (_, changed) = profile_review(&device, &saved).unwrap();
        assert_ne!(first, changed);
        device.apps[0].level.muted = false;
        assert_ne!(changed, profile_review(&device, &saved).unwrap().1);
        device.input = true;
        assert!(profile_review(&device, &saved).is_err());
    }

    #[test]
    fn app_changes_cannot_target_device_channels_or_default() {
        let device = fixture();
        let (key, change) = setting(&device, Some(0), Adjustment::Volume { percent: 67 }).unwrap();
        assert_eq!(key, Some("test-player"));
        assert!(matches!(change, Change::Volume(67)));
        assert!(setting(&device, Some(0), Adjustment::Default { calls: true }).is_err());
        assert!(
            setting(
                &device,
                None,
                Adjustment::Channel {
                    channel: 2,
                    percent: 50
                }
            )
            .is_err()
        );
        assert!(setting(&device, None, Adjustment::Volume { percent: 102 }).is_err());
    }

    #[test]
    fn device_and_media_sessions_require_opt_in() {
        let mut engine = Engine::default();
        for op in [
            "connect",
            "players",
            "pollPlayers",
            "refresh",
            "watch",
            "send",
            "set",
            "inputs",
        ] {
            assert!(engine.handle(&json!({"op": op})).is_err());
        }
        assert!(engine.mixer.is_none() && engine.playback.is_none());
    }

    #[test]
    fn device_peaks_need_opt_in_and_input_visibility() {
        let mut engine = Engine::default();
        let input = json!({"details":true, "inputs":true, "consent":true});
        assert!(
            engine
                .watch(&input)
                .unwrap_err()
                .to_string()
                .contains("input controls")
        );
        engine.inputs = true;
        for request in [
            json!({"inputs":true, "details":true}),
            json!({"outputs":true}),
            json!({"inputs":true, "details":false,"consent":true}),
        ] {
            assert!(engine.watch(&request).is_err());
        }
        assert_eq!(engine.watch(&json!({})).unwrap()["samples"], json!([]));
    }
}
