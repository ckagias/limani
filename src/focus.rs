//! Windows' Do Not Disturb, for the menu bar's Focus item. Windows documents no way for other
//! programs to see or set it. This is the interface its own notification settings use; it is
//! read and written as other open-source tools do, and may change in a later Windows, when
//! the item would no longer show.

// The interface below keeps Windows' own method names.
#![allow(non_snake_case)]

use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, PWSTR};

const QUIET_HOURS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);

/// The profile with nothing held back: Do Not Disturb is off.
const OFF: &str = "Microsoft.QuietHoursProfile.Unrestricted";
/// What Windows' own Do Not Disturb switch chooses.
const ON: &str = "Microsoft.QuietHoursProfile.PriorityOnly";

/// The methods between these are only there to hold their places in the table.
#[windows_core::interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    fn get_UserSelectedProfile(&self, profile: *mut PWSTR) -> HRESULT;
    fn put_UserSelectedProfile(&self, profile: PCWSTR) -> HRESULT;
    fn GetProfile(&self) -> HRESULT;
    fn GetAllProfileData(&self) -> HRESULT;
    fn GetDisplayNameForProfile(&self) -> HRESULT;
    fn get_QuietMomentsManager(&self) -> HRESULT;
    fn get_OffProfileId(&self) -> HRESULT;
    fn get_ActiveQuietMomentProfile(&self) -> HRESULT;
    fn put_ActiveQuietMomentProfile(&self) -> HRESULT;
    fn get_ActiveProfile(&self, profile: *mut PWSTR) -> HRESULT;
}

fn settings() -> Option<IQuietHoursSettings> {
    unsafe { CoCreateInstance(&QUIET_HOURS, None, CLSCTX_LOCAL_SERVER) }.ok()
}

/// Takes over a string Windows allocated.
fn taken(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let result = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0 as *const _)) };
    result
}

/// Whether notifications are held back, by the switch or by a rule or a focus session of
/// Windows'. None where Windows won't say.
pub fn on() -> Option<bool> {
    let settings = settings()?;
    let mut chosen = PWSTR::null();
    unsafe { settings.get_UserSelectedProfile(&mut chosen) }
        .ok()
        .ok()?;
    let chosen = taken(chosen)?;
    let mut active = PWSTR::null();
    let active = unsafe { settings.get_ActiveProfile(&mut active) }
        .is_ok()
        .then(|| taken(active))
        .flatten();
    Some(held_back(&chosen, active.as_deref()))
}

fn held_back(chosen: &str, active: Option<&str>) -> bool {
    chosen != OFF || active.is_some_and(|active| !active.is_empty() && active != OFF)
}

/// Switches Do Not Disturb, as its switch in the notification centre does. Returns whether
/// Windows took it.
pub fn set(on: bool) -> bool {
    let profile = HSTRING::from(if on { ON } else { OFF });
    settings().is_some_and(|settings| unsafe {
        settings
            .put_UserSelectedProfile(PCWSTR(profile.as_ptr()))
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_holding_notifications_back_counts_too() {
        assert!(!held_back(OFF, Some(OFF)));
        assert!(!held_back(OFF, None));
        assert!(held_back(ON, None));
        assert!(held_back(OFF, Some(ON)));
    }

    #[test]
    #[ignore = "reads this PC's Do Not Disturb, and switches it on and back"]
    fn on_this_pc() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        let before = on();
        println!("before {before:?}");
        let Some(before) = before else { return };
        let took = set(!before);
        println!("asked for {}: took {took}, reads {:?}", !before, on());
        let took = set(before);
        println!("put back: took {took}, reads {:?}", on());
    }
}
