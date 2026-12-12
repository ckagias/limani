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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Off,
    On,
    /// Held on by a rule or a focus session of Windows', which the switch can't lift.
    Held,
}

/// Whether notifications are held back, and by what. None where Windows won't say.
pub fn state() -> Option<State> {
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
    Some(judge(&chosen, active.as_deref()))
}

fn judge(chosen: &str, active: Option<&str>) -> State {
    if chosen != OFF {
        State::On
    } else if active.is_some_and(|active| !active.is_empty() && active != OFF) {
        State::Held
    } else {
        State::Off
    }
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
    fn a_rule_holding_notifications_back_is_told_from_the_switch() {
        assert_eq!(judge(OFF, Some(OFF)), State::Off);
        assert_eq!(judge(OFF, None), State::Off);
        assert_eq!(judge(ON, None), State::On);
        assert_eq!(judge(OFF, Some(ON)), State::Held);
    }

    #[test]
    #[ignore = "reads this PC's Do Not Disturb, and writes back what's chosen"]
    fn on_this_pc() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let before = state();
        println!("before {before:?}");
        // Only what's already chosen is written, so nothing changes.
        if let Some(before @ (State::On | State::Off)) = before {
            let took = set(before == State::On);
            println!("took {took}, reads {:?}", state());
        }
    }
}
