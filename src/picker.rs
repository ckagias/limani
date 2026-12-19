//! Windows' file and folder pickers, opened in a short-lived copy of Limani
//! (`limani.exe --pick-icon` or `--pick-folder`). The picker pulls some thirty shell DLLs
//! (Explorer's own interface, the device views, the network providers) into the process that
//! shows it, and Windows never unloads them: some 4 to 5 MB stayed in the Dock after every
//! first use. In a copy that ends with the dialog they go with it.
//!
//! The flag is followed by the window the picker belongs to, so that it stays above it and
//! behind-clicks wait, as they did when the dialog was the Dock's own. The helper answers on
//! standard output with the chosen path and nothing else; no output means it was cancelled.

use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DispatchMessageW, IsWindow, MSG, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostQuitMessage, QS_ALLINPUT,
    TranslateMessage, WM_QUIT,
};

const ICON_FLAG: &str = "--pick-icon";
const FOLDER_FLAG: &str = "--pick-folder";
/// No console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A picture, an icon or a program to take a Dock icon from.
    Icon,
    /// A folder to keep in the Dock.
    Folder,
}

impl Kind {
    fn flag(self) -> &'static str {
        match self {
            Kind::Icon => ICON_FLAG,
            Kind::Folder => FOLDER_FLAG,
        }
    }
}

/// What this copy of Limani was started to ask for, and the window it belongs to, if it's a
/// helper.
pub fn requested() -> Option<(Kind, HWND)> {
    let mut arguments = std::env::args().skip_while(|a| a != ICON_FLAG && a != FOLDER_FLAG);
    let kind = match arguments.next()?.as_str() {
        ICON_FLAG => Kind::Icon,
        _ => Kind::Folder,
    };
    let owner = arguments.next()?.parse::<isize>().ok()?;
    Some((kind, HWND(owner as _)))
}

/// The helper's work: shows the picker and prints the path chosen.
pub fn run(kind: Kind, owner: HWND) {
    // As the Dock is, or the dialog would be stretched and soft on a scaled screen.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // A window that is gone, or isn't the caller's to give, would only fail the dialog.
    let owner = if unsafe { IsWindow(Some(owner)) }.as_bool() {
        owner
    } else {
        HWND::default()
    };
    let chosen = match kind {
        Kind::Icon => crate::shell::pick_icon_here(owner),
        Kind::Folder => crate::shell::pick_folder_here(owner),
    };
    if let Some(path) = chosen {
        let mut out = std::io::stdout();
        let _ = out.write_all(path.as_bytes()).and_then(|()| out.flush());
    }
}

/// The path a helper printed, if it printed one.
fn answer(output: &str) -> Option<String> {
    let path = output.trim_end_matches(['\r', '\n']);
    (!path.is_empty()).then(|| path.to_owned())
}

static ASKING: AtomicBool = AtomicBool::new(false);

/// Asks through a helper. None if one couldn't be started or didn't end well (the caller may
/// then show the picker itself); Some(None) if the person cancelled, or a picker is already
/// open. The Dock keeps
/// answering messages meanwhile, as it did while the picker was its own modal dialog.
pub fn ask(kind: Kind, owner: HWND) -> Option<Option<String>> {
    if ASKING.swap(true, Ordering::Relaxed) {
        return Some(None);
    }
    // The helper's dialog disables its owner while it is open. If the helper dies first, the
    // owner would stay so: it is put back as it was.
    let was_enabled = unsafe { IsWindowEnabled(owner) }.as_bool();
    let answered = ask_helper(kind, owner);
    unsafe {
        if was_enabled && IsWindow(Some(owner)).as_bool() {
            let _ = EnableWindow(owner, true);
        }
    }
    ASKING.store(false, Ordering::Relaxed);
    answered
}

fn ask_helper(kind: Kind, owner: HWND) -> Option<Option<String>> {
    let mut child = Command::new(std::env::current_exe().ok()?)
        .arg(kind.flag())
        .arg((owner.0 as isize).to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    // The click that asked for it was this process's: the picker may come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(child.id());
    }
    let mut stdout = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = send.send(text);
    });
    let process = HANDLE(child.as_raw_handle());
    let mut quitting = false;
    'wait: loop {
        let woken = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&[process]),
                u32::MAX,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if woken == WAIT_OBJECT_0 {
            break;
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                // Limani is quitting: pass it on, and don't leave the picker behind.
                unsafe { PostQuitMessage(message.wParam.0 as i32) };
                let _ = child.kill();
                quitting = true;
                break 'wait;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    let ended = child.wait();
    if quitting {
        return Some(None);
    }
    // Cancelling ends it well too; a helper that crashed, or was ended from outside, says
    // nothing, and the person asked for a picker.
    if !ended.is_ok_and(|status| status.success()) {
        return None;
    }
    let text = receive
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    Some(answer(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helpers_answer_is_a_path_or_nothing() {
        assert_eq!(answer(""), None);
        assert_eq!(answer("\r\n"), None);
        assert_eq!(
            answer(r"C:\Users\x\Pictures\a b.png"),
            Some(r"C:\Users\x\Pictures\a b.png".to_owned())
        );
        // A line break at the end isn't part of the name.
        assert_eq!(answer("C:\\a.png\r\n"), Some("C:\\a.png".to_owned()));
    }

    #[test]
    fn each_kind_has_its_own_flag() {
        assert_ne!(Kind::Icon.flag(), Kind::Folder.flag());
    }
}
