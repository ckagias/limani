//! The speakers and headphones sound can play on, and which of them Windows uses.
// The interface below keeps Windows' own method names.
#![allow(non_snake_case)]

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantToStringAlloc, PropVariantToUInt32,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, PWSTR};

/// A device's name as Windows shows it, such as "Speakers (Realtek High Definition Audio)".
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// Windows documents no way to choose the output. This is the interface its own sound panels
/// use, unchanged since Windows 7, and the class that has it.
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Only `SetDefaultEndpoint` is called; the methods before it hold its place in the table.
#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self) -> HRESULT;
    fn GetDeviceFormat(&self) -> HRESULT;
    fn ResetDeviceFormat(&self) -> HRESULT;
    fn SetDeviceFormat(&self) -> HRESULT;
    fn GetProcessingPeriod(&self) -> HRESULT;
    fn SetProcessingPeriod(&self) -> HRESULT;
    fn GetShareMode(&self) -> HRESULT;
    fn SetShareMode(&self) -> HRESULT;
    fn GetPropertyValue(&self) -> HRESULT;
    fn SetPropertyValue(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

/// The first part of that name alone, such as "Speakers".
const SHORT_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: FRIENDLY_NAME.fmtid,
    pid: 2,
};

/// What a device is, for the picture beside its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Speakers,
    Headphones,
    /// A monitor's or television's own speakers.
    Display,
}

#[derive(Clone, Debug)]
pub struct Output {
    /// Windows' own name for the device, which choosing it needs.
    id: String,
    /// The short name, as macOS shows devices, or the full one where two share a short one.
    pub name: String,
    short: String,
    pub kind: Kind,
    /// Sound plays here now.
    pub current: bool,
}

/// The kind of a device from the number Windows files it under (its form factor).
fn kind(form: u32) -> Kind {
    match form {
        // Headphones, and a headset.
        3 | 5 => Kind::Headphones,
        // Sound over HDMI or DisplayPort.
        9 => Kind::Display,
        _ => Kind::Speakers,
    }
}

/// Takes over a string Windows allocated.
fn taken(text: PWSTR) -> Option<String> {
    let result = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0 as *const _)) };
    result
}

fn enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()
}

fn id_of(device: &IMMDevice) -> Option<String> {
    unsafe { device.GetId() }.ok().and_then(taken)
}

fn text_of(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let value = unsafe { store.GetValue(key) }.ok()?;
    taken(unsafe { PropVariantToStringAlloc(&value) }.ok()?)
}

fn describe(device: &IMMDevice, current: Option<&str>) -> Option<Output> {
    let id = id_of(device)?;
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    let name = text_of(&store, &FRIENDLY_NAME)?;
    let short = text_of(&store, &SHORT_NAME)
        .filter(|short| !short.trim().is_empty())
        .unwrap_or_else(|| name.clone());
    let form = unsafe { store.GetValue(&PKEY_AudioEndpoint_FormFactor) }
        .and_then(|value| unsafe { PropVariantToUInt32(&value) })
        .unwrap_or(1);
    Some(Output {
        current: current == Some(id.as_str()),
        id,
        name,
        short,
        kind: kind(form),
    })
}

/// The devices that are plugged in and switched on, in Windows' order.
pub fn outputs() -> Vec<Output> {
    let Some(devices) = enumerator() else {
        return Vec::new();
    };
    let current = unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole) }
        .ok()
        .and_then(|device| id_of(&device));
    let Ok(all) = (unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }) else {
        return Vec::new();
    };
    let mut outputs: Vec<Output> = (0..unsafe { all.GetCount() }.unwrap_or(0))
        .filter_map(|i| unsafe { all.Item(i) }.ok())
        .filter_map(|device| describe(&device, current.as_deref()))
        .collect();
    shorten(&mut outputs);
    outputs
}

/// Gives each device its short name, unless another has the same one.
fn shorten(outputs: &mut [Output]) {
    let shorts: Vec<String> = outputs.iter().map(|o| o.short.clone()).collect();
    for output in outputs {
        if shorts.iter().filter(|&s| *s == output.short).count() == 1 {
            output.name = output.short.clone();
        }
    }
}

/// Makes device `id` the one used for `role`. Returns whether Windows did.
fn set_role(id: &str, role: ERole) -> bool {
    let id = HSTRING::from(id);
    unsafe {
        CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL)
            .is_ok_and(|policy| policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role).is_ok())
    }
}

/// Plays sound on `output` from now on, calls included, as macOS has one output for
/// everything. Choosing the one already in use changes nothing, so a device picked for calls
/// alone in Windows stays. Returns false if Windows wouldn't switch it all.
// `all` would stop at the first role Windows refuses and leave the rest behind.
#[allow(clippy::unnecessary_fold)]
pub fn set_default(output: &Output) -> bool {
    output.current
        || [eConsole, eMultimedia, eCommunications]
            .into_iter()
            .fold(true, |done, role| set_role(&output.id, role) && done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headsets_count_as_headphones() {
        assert_eq!(kind(1), Kind::Speakers);
        assert_eq!(kind(3), Kind::Headphones);
        assert_eq!(kind(5), Kind::Headphones);
        assert_eq!(kind(9), Kind::Display);
    }

    #[test]
    fn devices_go_by_their_short_names_unless_two_share_one() {
        let output = |short: &str, adapter: &str| Output {
            id: String::new(),
            name: format!("{short} ({adapter})"),
            short: short.to_owned(),
            kind: Kind::Speakers,
            current: false,
        };
        let mut outputs = [
            output("Speakers", "Realtek"),
            output("Speakers", "USB"),
            output("Monitor", "AMD"),
        ];
        shorten(&mut outputs);
        let names: Vec<&str> = outputs.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Speakers (Realtek)", "Speakers (USB)", "Monitor"]);
    }

    #[test]
    #[ignore = "lists this PC's outputs and sets each role to the device it already has"]
    fn on_this_pc() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        for output in outputs() {
            println!(
                "{} {:?} current {}",
                output.name, output.kind, output.current
            );
        }
        for role in [eConsole, eMultimedia, eCommunications] {
            let devices = enumerator().unwrap();
            let device = unsafe { devices.GetDefaultAudioEndpoint(eRender, role) }.unwrap();
            let id = id_of(&device).unwrap();
            let set = set_role(&id, role);
            let after = unsafe { devices.GetDefaultAudioEndpoint(eRender, role) }.unwrap();
            println!(
                "role {} set {set}, unchanged {}",
                role.0,
                id_of(&after) == Some(id)
            );
            assert!(set);
        }
    }
}
