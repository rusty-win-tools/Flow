use crate::audio::device_id;
use windows::{
    Win32::{
        Media::Audio::*,
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
    core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR},
};

// IPolicyConfig is not in the Windows SDK. Query only this specific interface,
// and keep the Windows Sound settings fallback available on unsupported hosts.
#[repr(transparent)]
#[derive(Clone)]
struct Policy(IUnknown);
#[repr(C)]
struct PolicyTable {
    base: IUnknown_Vtbl,
    format_period_share_and_properties: [usize; 10],
    set_default: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
}
unsafe impl Interface for Policy {
    type Vtable = PolicyTable;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}
const CLASS: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn policy() -> windows::core::Result<Policy> {
    unsafe { CoCreateInstance(&CLASS, None, CLSCTX_ALL) }
}

fn set(p: &Policy, id: &str, role: ERole) -> windows::core::Result<()> {
    let wide = HSTRING::from(id);
    unsafe { (p.vtable().set_default)(p.as_raw(), PCWSTR(wide.as_ptr()), role).ok() }
}

pub fn change(
    devices: &IMMDeviceEnumerator,
    id: &str,
    flow: EDataFlow,
    calls: bool,
) -> Result<(), String> {
    let p = policy().map_err(|_| "Use Windows Sound settings to switch devices on this PC.")?;
    let roles: &[ERole] = if calls {
        &[eCommunications]
    } else {
        &[eConsole, eMultimedia]
    };
    let get = |role| {
        unsafe { devices.GetDefaultAudioEndpoint(flow, role) }
            .ok()
            .and_then(|d| device_id(&d).ok())
    };
    let previous: Vec<_> = roles.iter().map(|&r| (r, get(r))).collect();
    for (index, &role) in roles.iter().enumerate() {
        if set(&p, id, role).is_err() || get(role).as_deref() != Some(id) {
            for (old_role, old) in previous.iter().take(index + 1) {
                if let Some(before) = old
                    && get(*old_role).as_deref() == Some(id)
                {
                    let _ = set(&p, before, *old_role);
                }
            }
            return Err(
                "Windows could not confirm the change. Check Windows Sound settings.".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual integration check: opens the system audio policy interface"]
    fn audio_policy_is_queried_without_changing_defaults() {
        unsafe {
            use windows::Win32::System::Com::*;
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            if let Ok(p) = policy() {
                assert_eq!(p.cast::<Policy>().unwrap().as_raw(), p.as_raw());
            }
            CoUninitialize();
        }
    }
}
