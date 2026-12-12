//! Starting programs through Explorer, so they are its children, as when Start opens them.
//! Task Manager lists a program Limani starts itself under Limani, along with the memory of
//! everything that program starts in turn.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};

use windows::Win32::Foundation::HWND;

use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    CoAllowSetForegroundWindow, CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch,
    IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SID_STopLevelBrowser, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    ShellExecuteExW, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, SW_SHOWNORMAL, SetForegroundWindow,
    WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::core::{BSTR, HSTRING, Interface, PCWSTR, Result, w};

/// The argument that has a copy of Limani run what follows it as administrator.
const ADMIN_FLAG: &str = "--run-as-admin";
/// No console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What this copy of Limani was started to run as administrator, if it was.
pub fn admin_requested() -> Option<String> {
    let mut arguments = std::env::args_os().skip_while(|a| a != ADMIN_FLAG);
    arguments.next()?;
    arguments.next()?.into_string().ok()
}

/// The argument that has a copy of Limani run the jump list task on its standard input.
const TASK_FLAG: &str = "--run-task";

pub fn task_requested() -> bool {
    std::env::args_os().any(|a| a == TASK_FLAG)
}

/// Starts a copy of Limani that runs `target` as administrator and ends, so that what it
/// started isn't left under the Limani that stays. Explorer isn't asked, as it can't run
/// everything from the Start menu that way. Returns whether the copy started.
pub fn admin_helper(target: &str) -> bool {
    helper(|command| {
        command.arg(ADMIN_FLAG).arg(target);
    })
    .is_some()
}

/// The same for a jump list's task, handed over whole, as its shortcut was saved.
pub fn task_helper(task: Vec<u8>) -> bool {
    let pipe = helper(|command| {
        command.arg(TASK_FLAG).stdin(Stdio::piped());
    })
    .and_then(|mut helper| helper.stdin.take());
    let Some(mut pipe) = pipe else { return false };
    // From a thread of its own: a long task fills the pipe, which waits for the copy to start.
    std::thread::spawn(move || {
        let _ = pipe.write_all(&task);
    });
    true
}

fn helper(set_up: impl FnOnce(&mut Command)) -> Option<Child> {
    let mut command = Command::new(std::env::current_exe().ok()?);
    command.creation_flags(CREATE_NO_WINDOW);
    set_up(&mut command);
    let helper = command.spawn().ok()?;
    // So that what it opens comes up in front.
    let _ = unsafe { AllowSetForegroundWindow(helper.id()) };
    Some(helper)
}

/// A window nobody sees, in front, for a helper to start things from: Windows puts its
/// prompts and the new windows in front only for the app that is there.
pub fn front_window() -> HWND {
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .unwrap_or_default();
        let _ = SetForegroundWindow(window);
        window
    }
}

/// Has Explorer open `file` as double-clicking it would, and runs `direct` if it can't be
/// reached. On its own thread, so that a busy Explorer never holds up the Dock.
pub fn open(
    file: HSTRING,
    arguments: Option<HSTRING>,
    directory: Option<HSTRING>,
    direct: impl FnOnce() + Send + 'static,
) {
    std::thread::spawn(move || {
        let com =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        match explorer() {
            // A launch that fails there has already told the user, so it isn't tried again.
            Ok(explorer) => {
                let _ = ask(&explorer, &file, arguments.as_ref(), directory.as_ref());
            }
            Err(_) => direct(),
        }
        if com.is_ok() {
            unsafe { CoUninitialize() };
        }
    });
}

/// Opens `file` from Limani's own process, for when Explorer can't be reached.
pub fn here(file: &HSTRING) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The thread this runs on ends at once, so the launch has to finish first.
        fMask: SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

fn ask(
    explorer: &IShellDispatch2,
    file: &HSTRING,
    arguments: Option<&HSTRING>,
    directory: Option<&HSTRING>,
) -> Result<()> {
    let text = |text: Option<&HSTRING>| match text {
        Some(text) => VARIANT::from(BSTR::from_wide(text)),
        None => VARIANT::default(),
    };
    unsafe {
        // Without this the program's window would open behind the one in front.
        let _ = CoAllowSetForegroundWindow(explorer, None);
        explorer.ShellExecute(
            &BSTR::from_wide(file),
            &text(arguments),
            &text(directory),
            &VARIANT::default(),
            &VARIANT::from(SW_SHOWNORMAL.0),
        )
    }
}

/// Explorer's own scripting object, reached through the desktop's view, so that what it is
/// asked to do runs in Explorer's process.
fn explorer() -> Result<IShellDispatch2> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        // The desktop is at CSIDL_DESKTOP, which is 0.
        let mut hwnd = 0;
        let desktop = windows.FindWindowSW(
            &VARIANT::from(0),
            &VARIANT::default(),
            SWC_DESKTOP,
            &mut hwnd,
            SWFO_NEEDDISPATCH,
        )?;
        let provider: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
        let background: IDispatch = browser
            .QueryActiveShellView()?
            .GetItemObject(SVGIO_BACKGROUND)?;
        let view: IShellFolderViewDual = background.cast()?;
        view.Application()?.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a desktop session, so it only runs when asked for. Starts a hidden `ping` and
    /// leaves it for a few seconds, for its parent to be read.
    #[test]
    #[ignore]
    fn explorer_can_be_asked() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            explorer()
                .unwrap()
                .ShellExecute(
                    &BSTR::from("ping.exe"),
                    &VARIANT::from(BSTR::from("-n 20 127.0.0.1")),
                    &VARIANT::default(),
                    &VARIANT::default(),
                    &VARIANT::from(0),
                )
                .unwrap();
        }
    }
}
