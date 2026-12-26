//! The brightness of a laptop's own screen. It doesn't answer over DDC/CI as monitors do:
//! Windows keeps it in WMI, under the screen's hardware id.

use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_CONNECT_USE_MAX_WAIT,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE, WbemLocator,
};
use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
use windows::core::{BSTR, PCWSTR, w};

/// How long WMI has to answer a query.
const WAIT_MS: i32 = 2000;

/// The brightness, from 0 to 1, of the screen Windows calls `device` (as `\\.\DISPLAY1`);
/// None unless it's built in.
pub fn level(device: &[u16]) -> Option<f32> {
    let ids = hardware_ids(device);
    let services = connect()?;
    let panel = instance_of(&services, "WmiMonitorBrightness", &ids)?;
    let percent = u32::try_from(&property(&panel, w!("CurrentBrightness"))?).ok()?;
    Some((percent as f32 / 100.0).clamp(0.0, 1.0))
}

/// Sets the built-in screen `device` to `value`, from 0 to 1; nothing for any other screen.
pub fn set(device: &[u16], value: f32) {
    let ids = hardware_ids(device);
    let Some(services) = connect() else {
        return;
    };
    let _ = set_through(
        &services,
        &ids,
        (value.clamp(0.0, 1.0) * 100.0).round() as u8,
    );
}

fn set_through(services: &IWbemServices, ids: &[String], percent: u8) -> Option<()> {
    let panel = instance_of(services, "WmiMonitorBrightnessMethods", ids)?;
    let path = BSTR::try_from(&property(&panel, w!("__PATH"))?).ok()?;
    let mut class = None;
    unsafe {
        services
            .GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class),
                None,
            )
            .ok()?;
        let mut signature = None;
        class?
            .GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut signature,
                std::ptr::null_mut(),
            )
            .ok()?;
        let arguments = signature?.SpawnInstance(0).ok()?;
        // Seconds to wait before changing it.
        arguments
            .Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)
            .ok()?;
        arguments
            .Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)
            .ok()?;
        services
            .ExecMethod(
                &path,
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &arguments,
                None,
                None,
            )
            .ok()
    }
}

/// The part of WMI that screens are in, from the thread that asks.
fn connect() -> Option<IWbemServices> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let none = BSTR::new();
        let services = locator
            .ConnectServer(
                &BSTR::from(r"ROOT\WMI"),
                &none,
                &none,
                &none,
                WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                &none,
                None,
            )
            .ok()?;
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .ok()?;
        Some(services)
    }
}

/// The `class` object of the screen with one of `ids`.
fn instance_of(services: &IWbemServices, class: &str, ids: &[String]) -> Option<IWbemClassObject> {
    let found = unsafe {
        services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(format!("SELECT * FROM {class}")),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }
    .ok()?;
    loop {
        let mut next = [None];
        let mut count = 0;
        // It has none where there's no built-in screen, as on a desktop.
        let _ = unsafe { found.Next(WAIT_MS, &mut next, &mut count) };
        let object = next[0].take()?;
        let name = BSTR::try_from(&property(&object, w!("InstanceName"))?).ok()?;
        if ids
            .iter()
            .any(|id| names(&String::from_utf16_lossy(&name), id))
        {
            return Some(object);
        }
    }
}

fn property(object: &IWbemClassObject, name: PCWSTR) -> Option<VARIANT> {
    let mut value = VARIANT::default();
    unsafe { object.Get(name, 0, &mut value, None, None) }.ok()?;
    Some(value)
}

/// The hardware ids of what the screen `device` shows.
fn hardware_ids(device: &[u16]) -> Vec<String> {
    let mut ids = Vec::new();
    for i in 0.. {
        let mut found = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let any = unsafe {
            EnumDisplayDevicesW(
                PCWSTR(device.as_ptr()),
                i,
                &mut found,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        };
        if !any.as_bool() {
            break;
        }
        let end = found
            .DeviceID
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(found.DeviceID.len());
        ids.extend(hardware_id(&String::from_utf16_lossy(
            &found.DeviceID[..end],
        )));
    }
    ids
}

/// `\\?\DISPLAY#ABC1234#5&1&0&UID256#{...}` as `DISPLAY\ABC1234\5&1&0&UID256`.
fn hardware_id(interface: &str) -> Option<String> {
    let mut parts = interface.strip_prefix(r"\\?\")?.split('#');
    let (bus, model, place) = (parts.next()?, parts.next()?, parts.next()?);
    Some(format!(r"{bus}\{model}\{place}"))
}

/// Whether WMI's `instance`, a hardware id with a number after it, is the screen `id`.
fn names(instance: &str, id: &str) -> bool {
    instance
        .rsplit_once('_')
        .is_some_and(|(of, _)| of.eq_ignore_ascii_case(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmi_instances_are_matched_to_their_screen() {
        let id = hardware_id(
            r"\\?\DISPLAY#ABC1234#5&1a2b&0&UID256#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
        )
        .unwrap();
        assert_eq!(id, r"DISPLAY\ABC1234\5&1a2b&0&UID256");
        assert!(names(r"DISPLAY\ABC1234\5&1a2b&0&UID256_0", &id));
        assert!(names(r"display\abc1234\5&1A2B&0&uid256_0", &id));
        assert!(!names(r"DISPLAY\ABC1234\5&1a2b&0&UID2560_0", &id));
        assert!(!names(r"DISPLAY\XYZ0001\5&1a2b&0&UID256_0", &id));
        assert_eq!(hardware_id(r"MONITOR\ABC1234"), None);
    }
}
