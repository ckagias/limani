//! Gives the screen back if Limani dies. A crash inside Windows' own code, or End task in Task
//! Manager, ends Limani before it can show the taskbar again, so a second copy of the program
//! (`limani.exe --guard <process id>`) sleeps until the Dock ends and, unless it quit by
//! itself, puts back what it had changed.

use std::process::Command;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::w;

use crate::{running, shake, shell};

const FLAG: &str = "--guard";
/// How long a Dock that's being restarted gets to come back before the taskbar does.
const RESTART: Duration = Duration::from_millis(700);

/// The process this copy of Limani is to guard, if that's what it was started for.
pub fn guarding() -> Option<u32> {
    let mut arguments = std::env::args().skip_while(|a| a != FLAG);
    arguments.next()?;
    arguments.next()?.parse().ok()
}

/// Starts the guard of this process.
pub fn start() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .arg(FLAG)
            .arg(std::process::id().to_string())
            .spawn();
    }
}

/// Waits for process `dock` to end, then gives the screen back unless it did so itself.
pub fn run(dock: u32) {
    let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    let Ok(process) = (unsafe { OpenProcess(access, false, dock) }) else {
        return;
    };
    let quit = wait(process);
    unsafe {
        let _ = CloseHandle(process);
    }
    if quit {
        return;
    }
    // It may have been peeking at a window.
    crate::peek::end();
    // It may have been big, being shaken.
    shake::restore_pointers();
    std::thread::sleep(RESTART);
    // Started again already: the screen is that one's now.
    if running::other_limani().is_some() {
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    shell::give_back_autohide();
    shell::give_screen_back(false);
    if minimize_animation_wanted() {
        running::set_minimize_animation(true);
    }
}

/// Waits for `process` to end. Returns whether it quit by itself: a crash, or being ended by
/// another program, leaves another exit code.
fn wait(process: HANDLE) -> bool {
    let mut code = 1;
    unsafe {
        WaitForSingleObject(process, INFINITE);
        GetExitCodeProcess(process, &mut code).is_ok() && code == 0
    }
}

/// Whether the user has Windows' minimize animation on. Limani only ever turns it off without
/// saving that, so the saved setting is theirs.
fn minimize_animation_wanted() -> bool {
    let mut text = [0u16; 8];
    let mut size = size_of_val(&text) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Control Panel\Desktop\WindowMetrics"),
            w!("MinAnimate"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && text[0] != u16::from(b'0')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

    #[test]
    fn only_quitting_counts_as_quitting() {
        // Exit codes of a quit, of End task, and of an access violation.
        for (code, quit) in [("0", true), ("1", false), ("-1073741819", false)] {
            let mut child = Command::new("cmd")
                .args(["/c", "exit", code])
                .spawn()
                .unwrap();
            assert_eq!(
                wait(HANDLE(child.as_raw_handle())),
                quit,
                "exit code {code}"
            );
            let _ = child.wait();
        }
    }
}
