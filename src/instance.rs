//! Making sure only one Dock runs. Looking for the other one's window isn't enough: two
//! copies started together both look before either has a window. So the first to start
//! takes a name Windows keeps, and the others see it taken.

use std::process::Command;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

/// How this copy stands among the others.
#[derive(Debug, PartialEq)]
pub enum Instance {
    /// No other copy: this one runs.
    First,
    /// Another copy runs; this is its window, and this copy should hand over to it.
    Running(HWND),
    /// Another copy holds the name but shows no window: it is hung, or still starting.
    /// This one runs.
    Unsure,
}

/// How long a copy waits for the one before it to show its window or let go, as when it
/// is started again while the old one is still closing.
const PATIENCE: Duration = Duration::from_secs(5);

/// Takes the name for this copy, or finds who has it.
pub fn claim() -> Instance {
    claim_name(
        w!("Local\\Limani.Dock"),
        crate::running::other_limani,
        PATIENCE,
    )
}

fn claim_name(
    name: PCWSTR,
    other_window: impl Fn() -> Option<HWND>,
    patience: Duration,
) -> Instance {
    let Ok(mutex) = (unsafe { CreateMutexW(None, true, name) }) else {
        // No name to go by: look for the window, as before.
        return other_window().map_or(Instance::First, Instance::Running);
    };
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        // The handle is never closed: the name stays taken for as long as this copy runs.
        return Instance::First;
    }
    let start = Instant::now();
    loop {
        if let Some(window) = other_window() {
            close(mutex);
            return Instance::Running(window);
        }
        // A copy that ended lets go of the name without asking: waiting on it takes over.
        if matches!(wait(mutex, 100), WAIT_OBJECT_0 | WAIT_ABANDONED) {
            return Instance::First;
        }
        if start.elapsed() >= patience {
            close(mutex);
            return Instance::Unsure;
        }
    }
}

const RESTART_FLAG: &str = "--restart";

/// The process that started this copy to take its place, if this copy is a restart.
pub fn restarted_from() -> Option<u32> {
    after_flag(std::env::args())
}

fn after_flag(arguments: impl Iterator<Item = String>) -> Option<u32> {
    let mut arguments = arguments.skip_while(|a| a != RESTART_FLAG);
    arguments.next()?;
    arguments.next()?.parse().ok()
}

/// Starts a new copy that waits for this process to end, then takes over. Called as the
/// Dock ends, with everything already given back.
pub fn start_again() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .arg(RESTART_FLAG)
            .arg(std::process::id().to_string())
            .spawn();
    }
}

/// Waits for process `old` to end, but not for longer than `PATIENCE`.
pub fn wait_for_end(old: u32) {
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, old) }) else {
        return;
    };
    unsafe {
        WaitForSingleObject(process, PATIENCE.as_millis() as u32);
        let _ = CloseHandle(process);
    }
}

fn wait(mutex: HANDLE, milliseconds: u32) -> windows::Win32::Foundation::WAIT_EVENT {
    unsafe { WaitForSingleObject(mutex, milliseconds) }
}

fn close(mutex: HANDLE) {
    let _ = unsafe { CloseHandle(mutex) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    fn a_restart_names_the_process_it_follows() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(
            after_flag(args(&["limani.exe", "--restart", "42"]).into_iter()),
            Some(42)
        );
        assert_eq!(after_flag(args(&["limani.exe"]).into_iter()), None);
        assert_eq!(
            after_flag(args(&["limani.exe", "--restart"]).into_iter()),
            None
        );
        assert_eq!(
            after_flag(args(&["limani.exe", "--restart", "x"]).into_iter()),
            None
        );
    }

    /// A name no other test, or Limani itself, uses.
    fn name(test: &str) -> HSTRING {
        HSTRING::from(format!("Local\\Limani.Test.{}.{test}", std::process::id()))
    }

    const SHORT: Duration = Duration::from_millis(250);

    #[test]
    fn the_first_copy_takes_the_name() {
        let name = name("first");
        assert_eq!(
            claim_name(PCWSTR(name.as_ptr()), || None, SHORT),
            Instance::First
        );
    }

    #[test]
    fn a_second_copy_hands_over_to_the_window_of_the_first() {
        let name = name("window");
        let window = HWND(0x1234 as *mut _);
        // The first copy: a thread that keeps the name, as the Dock's main thread does.
        let first = {
            let name = name.clone();
            let (ready, wait) = std::sync::mpsc::channel();
            let (stop, stopped) = std::sync::mpsc::channel::<()>();
            let thread = std::thread::spawn(move || {
                let claimed = claim_name(PCWSTR(name.as_ptr()), || None, SHORT);
                ready.send(claimed == Instance::First).unwrap();
                let _ = stopped.recv();
            });
            assert!(wait.recv().unwrap());
            (thread, stop)
        };
        assert_eq!(
            claim_name(PCWSTR(name.as_ptr()), || Some(window), SHORT),
            Instance::Running(window)
        );
        // With no window to hand over to, and the first still running, this one goes on.
        assert_eq!(
            claim_name(PCWSTR(name.as_ptr()), || None, SHORT),
            Instance::Unsure
        );
        first.1.send(()).unwrap();
        first.0.join().unwrap();
    }

    #[test]
    fn a_copy_that_ended_leaves_the_name_to_the_next() {
        let name = name("ended");
        let first = {
            let name = name.clone();
            std::thread::spawn(move || {
                claim_name(PCWSTR(name.as_ptr()), || None, SHORT) == Instance::First
            })
        };
        // The thread ends holding the name, as a process that ends or crashes does.
        assert!(first.join().unwrap());
        assert_eq!(
            claim_name(PCWSTR(name.as_ptr()), || None, SHORT),
            Instance::First
        );
    }
}
