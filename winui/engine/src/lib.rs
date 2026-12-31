// Adapt the classic workers' one-frame mailbox to the request/response pipe.
// The context here is a wait budget, not a dependency on a graphics toolkit.
mod mailbox {
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    pub mod context {
        pub type Context = std::time::Duration;
    }
    pub use context as egui;

    pub struct Latest<T> {
        value: Mutex<Option<T>>,
        ready: Condvar,
        budget: Duration,
    }

    impl<T> Latest<T> {
        pub fn new(budget: &Duration) -> Arc<Self> {
            Arc::new(Self {
                value: Mutex::new(None),
                ready: Condvar::new(),
                budget: *budget,
            })
        }

        pub fn post(&self, value: T) {
            *self.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
            self.ready.notify_one();
        }

        pub fn receive(&self) -> Option<T> {
            let state = self.value.lock().ok()?;
            let (mut state, _) = self
                .ready
                .wait_timeout_while(state, self.budget, |v| v.is_none())
                .ok()?;
            state.take()
        }

        pub fn take(&self) -> Option<T> {
            self.value.lock().ok()?.take()
        }
    }

    pub mod native {
        use std::path::PathBuf;
        use windows::{
            Win32::{Foundation::CloseHandle, System::Threading::*},
            core::PWSTR,
        };

        pub fn executable(pid: u32) -> Option<PathBuf> {
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            unsafe {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
                let result = QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    PWSTR(path.as_mut_ptr()),
                    &mut len,
                );
                let _ = CloseHandle(process);
                result.ok()?;
            }
            Some(PathBuf::from(String::from_utf16_lossy(
                &path[..len as usize],
            )))
        }
    }
}

#[path = r"..\..\..\src\policy.rs"]
mod policy;

pub mod media {
    use crate::mailbox as pulse_ui;
    include!(r"..\..\..\src\media.rs");
}

pub mod audio {
    use crate::mailbox as pulse_ui;

    struct Apartment;

    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    pub struct Mixer {
        enumerator: IMMDeviceEnumerator,
        endpoints: Vec<Endpoint>,
        _apartment: Apartment,
    }

    impl Mixer {
        pub fn connect() -> WinResult<Self> {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
            let apartment = Apartment;
            let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
            Ok(Self {
                enumerator,
                endpoints: Vec::new(),
                _apartment: apartment,
            })
        }

        pub fn read(
            &mut self,
            output: Option<String>,
            inputs: bool,
        ) -> WinResult<(Vec<Device>, Option<usize>)> {
            let view = View {
                output,
                page: 3,
                ..View::default()
            };
            let mut endpoints = enumerate(&self.enumerator, &view)?;
            let selected = view
                .selected(&endpoints)
                .filter(|&i| view.output.as_ref().is_none_or(|id| *id == endpoints[i].id));
            let mut devices = Vec::new();
            for (index, endpoint) in endpoints.iter_mut().enumerate() {
                let show_mix = selected == Some(index);
                let mut device = endpoint.read(&view, show_mix);
                if !endpoint.input || inputs {
                    if endpoint.volume.is_none() {
                        endpoint.volume =
                            unsafe { endpoint.device.Activate(CLSCTX_ALL, None) }.ok();
                    }
                    let details = endpoint.read(
                        &View {
                            page: if endpoint.input { 2 } else { 1 },
                            ..View::default()
                        },
                        false,
                    );
                    device.channels = details.channels;
                    device.level = details.level;
                }
                devices.push(device);
            }
            self.endpoints = endpoints;
            Ok((devices, selected))
        }

        pub fn measure(
            &mut self,
            devices: &[Device],
            selected: Option<usize>,
            details: bool,
            outputs: bool,
            inputs: bool,
        ) -> Vec<(Option<u8>, Vec<Option<u8>>)> {
            self.endpoints
                .iter_mut()
                .zip(devices)
                .enumerate()
                .map(|(index, (endpoint, device))| {
                    let permitted = if device.input {
                        details && inputs
                    } else {
                        outputs && (details || Some(index) == selected)
                    };
                    if !permitted || endpoint.id != device.id {
                        return (None, Vec::new());
                    }
                    if endpoint.meter.is_none() {
                        endpoint.meter = unsafe { endpoint.device.Activate(CLSCTX_ALL, None) }.ok();
                    }
                    let apps = if details {
                        Vec::new()
                    } else {
                        device
                            .apps
                            .iter()
                            .map(|app| {
                                let (_, sessions) = endpoint
                                    .sessions
                                    .as_ref()?
                                    .iter()
                                    .find(|(key, _)| key == &app.key)?;
                                sessions.read(&app.key, true)?.peak
                            })
                            .collect()
                    };
                    (peak(&endpoint.meter), apps)
                })
                .collect()
        }

        fn connected(&self, id: &str) -> Result<&Endpoint, String> {
            let endpoint = self
                .endpoints
                .iter()
                .find(|e| e.id == id)
                .ok_or("Device disconnected. Refresh the mixer.")?;
            if unsafe { endpoint.device.GetState() }.ok() != Some(DEVICE_STATE_ACTIVE) {
                return Err("Device disconnected. Refresh the mixer.".into());
            }
            Ok(endpoint)
        }

        pub fn profile_device(&self, id: &str) -> Result<Device, String> {
            let endpoint = self.connected(id)?;
            if endpoint.input {
                return Err("A saved mix requires a playback output.".into());
            }
            let mut output = endpoint.read(
                &View {
                    page: 3,
                    ..View::default()
                },
                true,
            );
            output.apps = sessions(&endpoint.device)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter_map(|(key, group)| group.read(&key, false))
                .collect();
            output.mix_loaded = true;
            Ok(output)
        }

        pub fn change(&self, id: &str, key: Option<&str>, change: Change) -> Result<(), String> {
            let endpoint = self.connected(id)?;
            if let Some(key) = key {
                return sessions(&endpoint.device)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|(group, _)| group == key)
                    .ok_or("The app group ended. Refresh the mixer.")?
                    .1
                    .change(&change)
                    .map_err(|e| e.to_string());
            }
            endpoint.set(&self.enumerator, None, change)
        }
    }

    include!(r"..\..\..\src\audio.rs");
}
