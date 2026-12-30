use pulse_ui::{Latest, egui::Context, native};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ptr::null,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{
            Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            *,
        },
        System::Com::{
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
            *,
        },
    },
    core::{Interface, PWSTR, Result as WinResult},
};

#[derive(Clone, Copy, Serialize, Deserialize, Debug, Eq, PartialEq)]
pub struct Level {
    pub volume: u8,
    pub muted: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub device: String,
    pub name: String,
    pub master: Level,
    pub apps: BTreeMap<String, Level>,
}
#[derive(PartialEq)]
pub struct AppMix {
    pub key: String,
    pub name: String,
    pub level: Level,
    pub peak: Option<u8>,
    pub count: usize,
    pub active: usize,
    pub mixed: bool,
}
#[derive(PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub input: bool,
    pub default: bool,
    pub calls: bool,
    pub channels: Vec<u8>,
    pub level: Option<Level>,
    pub peak: Option<u8>,
    pub mix_loaded: bool,
    pub apps: Vec<AppMix>,
}
impl Device {
    pub fn profile(&self) -> Option<Profile> {
        if !self.mix_loaded {
            return None;
        }
        Some(Profile {
            device: self.id.clone(),
            name: self.name.clone(),
            master: self.level?,
            apps: self.apps.iter().map(|a| (a.key.clone(), a.level)).collect(),
        })
    }
}
pub enum Change {
    Volume(u8),
    Mute(bool),
    Channel(u32, u8),
    Default(bool),
    Apply(Profile),
}
#[derive(Clone, Default, PartialEq)]
pub struct View {
    pub page: usize,
    pub output: Option<String>,
    pub focused: bool,
    pub minimized: bool,
}
impl View {
    fn selected(&self, endpoints: &[Endpoint]) -> Option<usize> {
        if self.minimized || !matches!(self.page, 0 | 3) {
            return None;
        }
        endpoints
            .iter()
            .position(|d| !d.input && self.output.as_ref() == Some(&d.id))
            .or_else(|| endpoints.iter().position(|d| !d.input))
    }
    fn details(&self, input: bool) -> bool {
        matches!((self.page, input), (1, false) | (2, true))
    }
    fn interval(&self, playing: bool) -> Option<Duration> {
        if self.minimized {
            return None;
        }
        let millis = if !self.focused || self.page == 3 {
            2000
        } else if playing {
            120
        } else {
            450
        };
        Some(Duration::from_millis(millis))
    }
}
pub enum Command {
    Observe(View),
    Refresh,
    Set {
        device: String,
        app: Option<String>,
        change: Change,
    },
}
pub struct Worker {
    pub frame: Arc<Latest<Arc<Vec<Device>>>>,
    pub notice: Arc<Latest<String>>,
    pub send: mpsc::SyncSender<Command>,
}

fn owned(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    unsafe {
        let text = String::from_utf16_lossy(value.as_wide());
        CoTaskMemFree(Some(value.as_ptr().cast()));
        text
    }
}
pub fn device_id(device: &IMMDevice) -> WinResult<String> {
    unsafe { device.GetId().map(owned) }
}
fn friendly(device: &IMMDevice) -> WinResult<String> {
    unsafe {
        let props = device.OpenPropertyStore(STGM_READ)?;
        let mut value = props.GetValue(&PKEY_Device_FriendlyName)?;
        let text = PropVariantToStringAlloc(&value).map(owned);
        PropVariantClear(&mut value)?;
        text
    }
}
fn percent(value: f32) -> u8 {
    (value.clamp(0., 1.) * 100.).round() as u8
}
fn scalar(value: u8) -> f32 {
    f32::from(value.min(100)) / 100.
}
fn peak(meter: &Option<IAudioMeterInformation>) -> Option<u8> {
    unsafe {
        meter
            .as_ref()?
            .GetPeakValue()
            .ok()
            .filter(|v| v.is_finite())
            .map(percent)
    }
}

struct Session {
    control: IAudioSessionControl,
    volume: ISimpleAudioVolume,
    meter: Option<IAudioMeterInformation>,
}
struct Sessions {
    name: String,
    items: Vec<Session>,
}
fn sessions(device: &IMMDevice) -> WinResult<Vec<(String, Sessions)>> {
    let mut apps = BTreeMap::new();
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        for index in 0..list.GetCount()? {
            let Ok(control) = list.GetSession(index) else {
                continue;
            };
            if control
                .GetState()
                .is_ok_and(|s| s == AudioSessionStateExpired)
            {
                continue;
            }
            let Ok(info) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let pid = info.GetProcessId().unwrap_or_default();
            let (key, name) = if info.IsSystemSoundsSession().0 == 0 {
                ("system".to_owned(), "System sounds".to_owned())
            } else if let Some(path) = native::executable(pid) {
                (
                    path.to_string_lossy().to_lowercase(),
                    path.file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                )
            } else {
                let name = control.GetDisplayName().map(owned).unwrap_or_default();
                let key = info
                    .GetSessionIdentifier()
                    .map(owned)
                    .unwrap_or_else(|_| format!("pid:{pid}"));
                (
                    key,
                    if name.is_empty() || name.starts_with('@') {
                        format!("Application {pid}")
                    } else {
                        name
                    },
                )
            };
            let meter = control.cast().ok();
            apps.entry(key)
                .or_insert_with(|| Sessions {
                    name,
                    items: Vec::new(),
                })
                .items
                .push(Session {
                    control,
                    volume,
                    meter,
                });
        }
    }
    let mut groups: Vec<_> = apps.into_iter().collect();
    groups.sort_by_cached_key(|(_, group)| group.name.to_lowercase());
    Ok(groups)
}

fn combine(
    key: &str,
    name: &str,
    readings: impl Iterator<Item = (Level, bool, Option<u8>)>,
) -> Option<AppMix> {
    let mut count = 0;
    let mut active = 0;
    let mut mixed = false;
    let mut aggregate = Level {
        volume: 0,
        muted: true,
    };
    let mut signal = None;
    for (level, playing, peak) in readings {
        mixed |= count > 0 && aggregate != level;
        aggregate.volume = aggregate.volume.max(level.volume);
        aggregate.muted &= level.muted;
        active += usize::from(playing);
        count += 1;
        signal = signal.max(peak);
    }
    (count > 0).then(|| AppMix {
        key: key.into(),
        name: name.into(),
        count,
        active,
        mixed,
        level: aggregate,
        peak: signal,
    })
}

impl Sessions {
    fn read(&self, key: &str, meters: bool) -> Option<AppMix> {
        combine(
            key,
            &self.name,
            self.items.iter().filter_map(|s| unsafe {
                let state = s.control.GetState().ok()?;
                if state == AudioSessionStateExpired {
                    return None;
                }
                let level = Level {
                    volume: percent(s.volume.GetMasterVolume().ok()?),
                    muted: s.volume.GetMute().ok()?.as_bool(),
                };
                Some((
                    level,
                    state == AudioSessionStateActive,
                    if meters && state == AudioSessionStateActive {
                        peak(&s.meter)
                    } else {
                        None
                    },
                ))
            }),
        )
    }
    fn change(&self, change: &Change) -> WinResult<()> {
        let mut result = Ok(());
        for session in &self.items {
            let action = unsafe {
                match change {
                    Change::Volume(v) => session.volume.SetMasterVolume(scalar(*v), null()),
                    Change::Mute(m) => session.volume.SetMute(*m, null()),
                    _ => continue,
                }
            };
            if action.is_err() {
                result = action;
            }
        }
        result
    }
}

struct Endpoint {
    device: IMMDevice,
    id: String,
    name: String,
    input: bool,
    default: bool,
    calls: bool,
    volume: Option<IAudioEndpointVolume>,
    meter: Option<IAudioMeterInformation>,
    sessions: Option<Vec<(String, Sessions)>>,
}
impl Endpoint {
    fn read(&self, view: &View, selected: bool) -> Device {
        let mixer = matches!(view.page, 0 | 3) && selected;
        let details = view.details(self.input);
        let meters = view.focused && view.page != 3 && (mixer || details);
        let apps = if mixer {
            self.sessions
                .iter()
                .flatten()
                .filter_map(|(key, s)| s.read(key, meters))
                .collect()
        } else {
            Vec::new()
        };
        let mut channels = Vec::new();
        let level = self
            .volume
            .as_ref()
            .filter(|_| mixer || details)
            .and_then(|volume| unsafe {
                let count = if details {
                    volume.GetChannelCount().unwrap_or(0).min(32)
                } else {
                    0
                };
                if count > 1 {
                    channels = (0..count)
                        .map(|i| volume.GetChannelVolumeLevelScalar(i).map(percent))
                        .collect::<WinResult<Vec<_>>>()
                        .unwrap_or_default();
                }
                Some(Level {
                    volume: percent(volume.GetMasterVolumeLevelScalar().ok()?),
                    muted: volume.GetMute().ok()?.as_bool(),
                })
            });
        Device {
            id: self.id.clone(),
            name: self.name.clone(),
            input: self.input,
            default: self.default,
            calls: self.calls,
            level,
            peak: if meters { peak(&self.meter) } else { None },
            mix_loaded: mixer && self.sessions.is_some(),
            apps,
            channels,
        }
    }
    fn set(
        &self,
        devices: &IMMDeviceEnumerator,
        app: Option<&str>,
        change: Change,
    ) -> Result<(), String> {
        if let Some(key) = app {
            return self
                .sessions
                .iter()
                .flatten()
                .find(|(id, _)| id == key)
                .map(|(_, group)| group)
                .ok_or("The session ended.")?
                .change(&change)
                .map_err(|e| e.to_string());
        }
        if let Change::Default(calls) = change {
            return crate::policy::change(
                devices,
                &self.id,
                if self.input { eCapture } else { eRender },
                calls,
            );
        }
        let v = self
            .volume
            .clone()
            .or_else(|| unsafe { self.device.Activate(CLSCTX_ALL, None).ok() })
            .ok_or("Device volume control is unavailable.")?;
        unsafe {
            match change {
                Change::Volume(value) => v.SetMasterVolumeLevelScalar(scalar(value), null()),
                Change::Mute(value) => v.SetMute(value, null()),
                Change::Channel(index, value) => {
                    v.SetChannelVolumeLevelScalar(index, scalar(value), null())
                }
                Change::Apply(profile) => {
                    if self.input || profile.device != self.id {
                        return Err("Select the original output first.".into());
                    }
                    // A saved profile can target an output other than the displayed mix.
                    let live = if profile.apps.is_empty() {
                        Vec::new()
                    } else {
                        sessions(&self.device).map_err(|e| e.to_string())?
                    };
                    if profile.master.muted {
                        v.SetMute(true, null()).map_err(|e| e.to_string())?;
                    }
                    v.SetMasterVolumeLevelScalar(scalar(profile.master.volume), null())
                        .map_err(|e| e.to_string())?;
                    let mut failed = false;
                    for (key, app) in live {
                        if let Some(level) = profile.apps.get(&key) {
                            failed |= app
                                .change(&Change::Volume(level.volume))
                                .and_then(|_| app.change(&Change::Mute(level.muted)))
                                .is_err();
                        }
                    }
                    if failed {
                        return Err("One or more sessions changed. Refresh and try again.".into());
                    }
                    v.SetMute(profile.master.muted, null())
                }
                Change::Default(_) => unreachable!(),
            }
        }
        .map_err(|e| e.to_string())
    }
}

fn enumerate(devices: &IMMDeviceEnumerator, view: &View) -> WinResult<Vec<Endpoint>> {
    let mut endpoints = Vec::new();
    unsafe {
        for (input, flow) in [(false, eRender), (true, eCapture)] {
            let role = |role| {
                devices
                    .GetDefaultAudioEndpoint(flow, role)
                    .and_then(|d| device_id(&d))
                    .ok()
            };
            let normal = role(eMultimedia);
            let calls = role(eCommunications);
            let list = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for index in 0..list.GetCount()? {
                let Ok(device) = list.Item(index) else {
                    continue;
                };
                let Ok(id) = device_id(&device) else { continue };
                let name = friendly(&device).unwrap_or_else(|_| format!("Device {}", index + 1));
                endpoints.push(Endpoint {
                    device,
                    default: normal.as_ref() == Some(&id),
                    calls: calls.as_ref() == Some(&id),
                    id,
                    name,
                    input,
                    volume: None,
                    meter: None,
                    sessions: None,
                });
            }
        }
    }
    endpoints.sort_by_cached_key(|d| (d.input, !d.default, d.name.to_lowercase()));
    let selected = view.selected(&endpoints);
    for (index, endpoint) in endpoints.iter_mut().enumerate() {
        if selected == Some(index) {
            endpoint.sessions = sessions(&endpoint.device).ok();
        } else if !view.details(endpoint.input) {
            continue;
        }
        unsafe {
            endpoint.volume = endpoint.device.Activate(CLSCTX_ALL, None).ok();
            if view.page != 3 {
                endpoint.meter = endpoint.device.Activate(CLSCTX_ALL, None).ok();
            }
        }
    }
    Ok(endpoints)
}
type Snapshot = Arc<Latest<Arc<Vec<Device>>>>;
fn serve(rx: mpsc::Receiver<Command>, frame: &Snapshot, notice: &Latest<String>) -> WinResult<()> {
    let devices: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut endpoints = Vec::new();
    let mut current = None;
    let mut next = Instant::now();
    let mut view = View::default();
    let mut interval = None;
    loop {
        let command = if let Some(duration) = interval {
            match rx.recv_timeout(duration) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(cmd) = rx.recv() else { break };
            Some(cmd)
        };
        let mut reload = false;
        for cmd in command.into_iter().chain(rx.try_iter().take(48)) {
            match cmd {
                Command::Refresh => reload = true,
                Command::Observe(new) => {
                    reload |= view.minimized || view.page != new.page || view.output != new.output;
                    view = new;
                }
                Command::Set {
                    device,
                    app,
                    change,
                } => {
                    let switch = matches!(change, Change::Default(_));
                    let profile = matches!(change, Change::Apply(_));
                    let result = endpoints
                        .iter()
                        .find(|d: &&Endpoint| d.id == device)
                        .ok_or_else(|| "Device disconnected.".to_owned())
                        .and_then(|d| d.set(&devices, app.as_deref(), change));
                    match result {
                        Err(error) => {
                            notice.post(error);
                            reload = true;
                        }
                        Ok(()) if switch => {
                            reload = true;
                            notice.post("Windows default updated.".into());
                        }
                        Ok(()) if profile => {
                            notice.post("Applied to available sessions on this output.".into())
                        }
                        _ => {}
                    }
                }
            }
        }
        if view.minimized {
            endpoints.clear();
            current = None;
            interval = None;
            continue;
        }
        if reload || Instant::now() >= next {
            match enumerate(&devices, &view) {
                Ok(list) => endpoints = list,
                Err(e) => notice.post(format!("Cannot refresh audio devices: {e}")),
            }
            next = Instant::now() + Duration::from_millis(2500);
        }
        let selected = view.selected(&endpoints);
        let values: Vec<_> = endpoints
            .iter()
            .enumerate()
            .map(|(i, d)| d.read(&view, selected == Some(i)))
            .collect();
        let playing = values
            .iter()
            .any(|d| d.peak.is_some_and(|peak| peak > 0) || d.apps.iter().any(|a| a.active > 0));
        interval = view.interval(playing);
        if current.as_deref() != Some(&values) || reload {
            let values = Arc::new(values);
            frame.post(values.clone());
            current = Some(values);
        }
    }
    Ok(())
}
impl Worker {
    pub fn start(ctx: &Context) -> Self {
        let (send, rx) = mpsc::sync_channel(48);
        let frame = Latest::new(ctx);
        let notice = Latest::new(ctx);
        let worker = Self {
            send,
            frame: frame.clone(),
            notice: notice.clone(),
        };
        std::thread::spawn(move || unsafe {
            if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
                notice.post(e.to_string());
                return;
            }
            if let Err(e) = serve(rx, &frame, &notice) {
                notice.post(format!("Audio service unavailable: {e}"));
            }
            CoUninitialize();
        });
        worker
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_sessions_show_highest_volume_and_active_peak() {
        let a = Level {
            volume: 20,
            muted: true,
        };
        let b = Level {
            volume: 48,
            muted: false,
        };
        let mix = combine(
            "x",
            "X",
            [(a, false, None), (b, true, Some(9)), (b, true, Some(33))].into_iter(),
        )
        .unwrap();
        assert_eq!(mix.level, b);
        assert!(mix.mixed);
        assert_eq!((mix.peak, mix.active, mix.count), (Some(33), 2, 3));
        assert!(combine("x", "X", std::iter::empty()).is_none());
    }
    #[test]
    #[ignore = "manual integration check: enumerates live audio endpoints"]
    fn live_audio_snapshot_is_read_only() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let view = View {
                focused: true,
                ..View::default()
            };
            let endpoints = enumerate(&devices, &view).unwrap();
            let selected = view.selected(&endpoints);
            println!(
                "{} outputs, {} inputs, {} application groups",
                endpoints.iter().filter(|d| !d.input).count(),
                endpoints.iter().filter(|d| d.input).count(),
                endpoints
                    .iter()
                    .filter_map(|d| d.sessions.as_ref())
                    .map(Vec::len)
                    .sum::<usize>()
            );
            for (index, endpoint) in endpoints.into_iter().enumerate() {
                let d = endpoint.read(&view, selected == Some(index));
                if selected != Some(index) {
                    assert!(
                        endpoint.sessions.is_none()
                            && endpoint.volume.is_none()
                            && endpoint.meter.is_none()
                    );
                    assert!(d.profile().is_none());
                }
                assert!(!d.id.is_empty());
                if let Some(profile) = d.profile() {
                    let saved = serde_json::to_vec(&profile).unwrap();
                    assert_eq!(
                        serde_json::from_slice::<Profile>(&saved).unwrap().device,
                        d.id
                    );
                }
            }
            let outputs = View { page: 1, ..view };
            for endpoint in enumerate(&devices, &outputs).unwrap() {
                assert!(endpoint.sessions.is_none());
                assert!(endpoint.read(&outputs, false).profile().is_none());
            }
            drop(devices);
            CoUninitialize();
        }
    }
}
