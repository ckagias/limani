//! Installing and uninstalling. There's no separate installer: a copy of Limani whose file name
//! has "setup" in it offers to install itself (or to uninstall what's there), and
//! `limani.exe --uninstall` is what Windows Settings › Installed apps and Limani Settings run.
//! Everything is kept to the user's own folders and registry, so neither needs an administrator.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Programs, FOLDERID_UserProgramFiles, IShellLinkW, KF_FLAG_CREATE,
    SHCreateItemFromParsingName, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
use windows::core::{GUID, HSTRING, Interface, w};

use crate::alert::{Alert, Answer};
use crate::shell;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// No console window flashes up for a program started with this.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Install,
    Uninstall,
    /// Install without asking, for a Limani that downloaded this to update itself.
    Update,
}

/// What an uninstall leaves of the folder of settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keep {
    Nothing,
    /// A note with something in it, the user's own writing: what a quiet uninstall leaves, as
    /// it can't ask.
    Note,
    /// All of it, for another install.
    Settings,
}

/// What this run of the program is for, if not to be the Dock; and whether to do it without
/// asking (`--quiet`).
pub fn mode() -> Option<(Mode, bool)> {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let exe = std::env::current_exe().ok()?;
    mode_of(&exe, &arguments)
}

fn mode_of(exe: &Path, arguments: &[String]) -> Option<(Mode, bool)> {
    let has = |name: &str| arguments.iter().any(|a| a.eq_ignore_ascii_case(name));
    let quiet = has("--quiet");
    if has("--uninstall") {
        Some((Mode::Uninstall, quiet))
    } else if has("--update") {
        Some((Mode::Update, quiet))
    } else if has("--install") || is_setup(exe) {
        Some((Mode::Install, quiet))
    } else {
        None
    }
}

/// Whether `exe` is the setup download, going by its name.
fn is_setup(exe: &Path) -> bool {
    exe.file_stem()
        .is_some_and(|name| name.to_string_lossy().to_lowercase().contains("setup"))
}

/// Starts the uninstaller, which asks first, from the Dock itself.
pub fn start_uninstall() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--uninstall").spawn();
    }
}

/// Installs or uninstalls, asking first unless `quiet`. Returns whether nothing went wrong.
pub fn run(mode: Mode, quiet: bool) -> bool {
    let Some(places) = Places::user() else {
        tell(quiet, "Limani couldn't find your user folders.", "");
        return false;
    };
    let mut mode = mode;
    let mut keep = Keep::Note;
    if !quiet {
        let answer = match mode {
            Mode::Install => ask_install(&places),
            Mode::Uninstall => Answer::Other,
            Mode::Update => Answer::Confirm,
        };
        match answer {
            Answer::Confirm => {}
            Answer::Cancel => return true,
            // Uninstall, asked for from the start or from the question about installing.
            Answer::Other => {
                let Some(chosen) = ask_uninstall() else {
                    return true;
                };
                (mode, keep) = (Mode::Uninstall, chosen);
            }
        }
    }
    match mode {
        Mode::Install => {
            let done = install_and_start(&places, false);
            if let Err(error) = &done {
                tell(quiet, "Limani couldn't be installed.", error);
            }
            done.is_ok()
        }
        Mode::Update => {
            let done = install_and_start(&places, true);
            if let Err(error) = &done {
                tell(quiet, "Limani couldn't be updated.", error);
            }
            delete_download();
            done.is_ok()
        }
        Mode::Uninstall => {
            let done = uninstall_everything(&places, keep);
            match &done {
                Ok(_) => tell(
                    quiet,
                    "Limani was uninstalled.",
                    if keep == Keep::Settings {
                        "The Windows taskbar is back. Your settings are kept for next time."
                    } else {
                        "The Windows taskbar is back."
                    },
                ),
                Err(error) => tell(quiet, "Limani couldn't be fully uninstalled.", error),
            }
            // Only now that the message is closed: deleting is tried for a minute, and the
            // message may stay up for longer.
            if let Ok(Some(own)) = &done
                && let Err(error) = delete_once_closed(own, &places.dir)
            {
                let detail = format!("{}: {error}", own.display());
                tell(quiet, "Limani couldn't be fully uninstalled.", &detail);
                return false;
            }
            done.is_ok()
        }
    }
}

fn ask_install(places: &Places) -> Answer {
    let installed = places.exe().exists();
    let found = installed || places.start_command().is_some() || running_limani().is_some();
    crate::alert::choose(Alert {
        title: if installed {
            format!("Install Limani {VERSION} over the copy you have?")
        } else {
            format!("Install Limani {VERSION}?")
        },
        message: Box::new(|_| {
            "The Dock and menu bar take the Windows taskbar's place. Only your account is \
             changed, and no administrator is needed."
                .to_owned()
        }),
        confirm: "Install",
        cancel: Some("Cancel"),
        other: found.then_some("Uninstall Limani"),
        countdown: None,
        icon: icon(),
    })
}

/// Asks whether to uninstall, and what to leave behind; None to stay installed.
fn ask_uninstall() -> Option<Keep> {
    let answer = crate::alert::choose(Alert {
        title: "Uninstall Limani?".to_owned(),
        message: Box::new(|_| {
            "The Windows taskbar comes back. Keep your settings, Dock and notes for next \
             time, or remove everything?"
                .to_owned()
        }),
        // Return picks this one: the choice that loses nothing.
        confirm: "Keep Settings",
        cancel: Some("Cancel"),
        other: Some("Remove Everything"),
        countdown: None,
        icon: icon(),
    });
    keep_for(answer)
}

fn keep_for(answer: Answer) -> Option<Keep> {
    match answer {
        Answer::Confirm => Some(Keep::Settings),
        Answer::Other => Some(Keep::Nothing),
        Answer::Cancel => None,
    }
}

fn tell(quiet: bool, title: &str, detail: &str) {
    if quiet {
        return;
    }
    let detail = detail.to_owned();
    crate::alert::choose(Alert {
        title: title.to_owned(),
        message: Box::new(move |_| detail.clone()),
        confirm: "OK",
        cancel: None,
        other: None,
        countdown: None,
        icon: icon(),
    });
}

/// Limani's own icon, built into the exe.
pub fn icon() -> Option<Pixmap> {
    let exe = std::env::current_exe().ok()?;
    let item = unsafe { SHCreateItemFromParsingName(&HSTRING::from(exe.as_path()), None) }.ok()?;
    crate::icons::load(&item, 128)
}

/// Where Limani is put and where it leaves its traces.
struct Places {
    /// Holds limani.exe.
    dir: PathBuf,
    /// Its Start menu shortcut.
    shortcut: PathBuf,
    /// Its settings.
    data: PathBuf,
    /// Registry keys of the user's: the entry in Installed apps, the programs started at
    /// login, and Task Manager's switches for those.
    entry: HSTRING,
    run: HSTRING,
    approved: HSTRING,
}

impl Places {
    fn user() -> Option<Self> {
        let current = r"Software\Microsoft\Windows\CurrentVersion";
        Some(Self {
            dir: known_folder(&FOLDERID_UserProgramFiles)?.join("Limani"),
            shortcut: known_folder(&FOLDERID_Programs)?.join("Limani.lnk"),
            data: crate::settings::path()?.parent()?.to_path_buf(),
            entry: format!(r"{current}\Uninstall\Limani").into(),
            run: format!(r"{current}\Run").into(),
            approved: format!(r"{current}\Explorer\StartupApproved\Run").into(),
        })
    }

    fn exe(&self) -> PathBuf {
        self.dir.join("limani.exe")
    }

    /// The copy of Limani started at login.
    fn start_command(&self) -> Option<PathBuf> {
        let mut buffer = [0u16; 2048];
        let mut size = size_of_val(&buffer) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &self.run,
                w!("Limani"),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        let end = buffer.iter().position(|&c| c == 0)?;
        let path = PathBuf::from(String::from_utf16_lossy(&buffer[..end]).trim_matches('"'));
        is_limani(&path).then_some(path)
    }

    /// Puts `program` in place as limani.exe, with its Start menu shortcut and its entry in
    /// Installed apps.
    fn install(&self, program: &Path) -> Result<(), String> {
        let exe = self.exe();
        // Read and written rather than copied, and renamed into place once whole.
        let bytes = std::fs::read(program).map_err(|e| e.to_string())?;
        let fresh = self.dir.join("limani.new");
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(&fresh, &bytes))
            .and_then(|()| retry(|| std::fs::rename(&fresh, &exe)))
            .map_err(|e| {
                let _ = std::fs::remove_file(&fresh);
                format!("{}: {e}", self.dir.display())
            })?;
        self.add_entry(&exe, bytes.len())
            .and_then(|()| make_shortcut(&self.shortcut, &exe))
            .map_err(|e| e.message())
    }

    fn add_entry(&self, exe: &Path, bytes: usize) -> windows::core::Result<()> {
        let exe = exe.display();
        for (name, value) in [
            ("DisplayName", "Limani".to_owned()),
            ("DisplayVersion", VERSION.to_owned()),
            ("Publisher", "ckagias".to_owned()),
            ("DisplayIcon", exe.to_string()),
            ("InstallLocation", self.dir.display().to_string()),
            ("UninstallString", format!("\"{exe}\" --uninstall")),
            (
                "QuietUninstallString",
                format!("\"{exe}\" --uninstall --quiet"),
            ),
            ("URLInfoAbout", env!("CARGO_PKG_REPOSITORY").to_owned()),
        ] {
            let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &self.entry,
                    &HSTRING::from(name),
                    REG_SZ.0,
                    Some(wide.as_ptr().cast()),
                    (wide.len() * 2) as u32,
                )
            }
            .ok()?;
        }
        for (name, value) in [
            ("EstimatedSize", (bytes / 1024) as u32),
            ("NoModify", 1),
            ("NoRepair", 1),
        ] {
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &self.entry,
                    &HSTRING::from(name),
                    REG_DWORD.0,
                    Some((&raw const value).cast()),
                    size_of::<u32>() as u32,
                )
            }
            .ok()?;
        }
        Ok(())
    }

    /// Takes away everything but this very program, `own`, which can't delete itself while it
    /// runs: returns whether it's one of the `copies` to delete. Goes on past anything that
    /// fails, and says what did; the entry in Installed apps then stays, to try again.
    fn uninstall(&self, copies: &[PathBuf], own: &Path, keep: Keep) -> (bool, Result<(), String>) {
        let mut failed = Vec::new();
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &self.run, w!("Limani"));
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &self.approved, w!("Limani"));
        }
        let mut delete = |path: &Path, gone: io::Result<()>| {
            if let Err(error) = gone
                && error.kind() != io::ErrorKind::NotFound
            {
                failed.push(format!("{}: {error}", path.display()));
            }
        };
        delete(&self.shortcut, std::fs::remove_file(&self.shortcut));
        delete(&self.data, retry(|| delete_data(&self.data, keep)));
        // Left by an install that didn't finish.
        let unfinished = self.dir.join("limani.new");
        delete(&unfinished, std::fs::remove_file(&unfinished));
        let mut own_too = false;
        for copy in copies {
            if same_path(copy, own) {
                own_too = true;
            } else {
                delete(copy, retry(|| std::fs::remove_file(copy)));
            }
        }
        // Only ever the folder the installer made, and only once it's empty.
        let _ = std::fs::remove_dir(&self.dir);
        if failed.is_empty() {
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &self.entry);
            }
            (own_too, Ok(()))
        } else {
            (own_too, Err(failed.join(" ")))
        }
    }
}

/// Deletes what `keep` doesn't keep of Limani's folder of settings.
fn delete_data(folder: &Path, keep: Keep) -> io::Result<()> {
    if keep == Keep::Settings {
        return Ok(());
    }
    let note = folder.join("notes.txt");
    if keep == Keep::Nothing || !std::fs::metadata(&note).is_ok_and(|n| n.len() > 0) {
        return std::fs::remove_dir_all(folder);
    }
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.path() == note {
            continue;
        }
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn install_and_start(places: &Places, update: bool) -> Result<(), String> {
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let ran = match quit_running() {
        Ok(ran) => ran,
        Err(error) => {
            // It may have ended just too late to be seen ending.
            if update && running_limani().is_none() {
                let _ = start(places);
            }
            return Err(error);
        }
    };
    let done = places.install(&own).and_then(|()| start(places));
    if done.is_err()
        && let Some(old) = to_bring_back(&ran, &places.exe(), update)
    {
        let mut command = Command::new(&old);
        if let Some(folder) = old.parent() {
            command.current_dir(folder);
        }
        let _ = command.spawn();
    }
    done
}

/// The Limani to start after an install failed, better the old one than none: the one that was
/// running, and for an update the installed one even if none was.
fn to_bring_back(ran: &[PathBuf], installed: &Path, update: bool) -> Option<PathBuf> {
    ran.first()
        .cloned()
        .or_else(|| update.then(|| installed.to_path_buf()))
}

/// Starts the installed Limani.
fn start(places: &Places) -> Result<(), String> {
    Command::new(places.exe())
        .current_dir(&places.dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Deletes this very setup file and its folder, if it's one Limani downloaded to update.
fn delete_download() {
    let Ok(own) = std::env::current_exe() else {
        return;
    };
    if let Some(dir) = own.parent()
        && dir
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(crate::update::FOLDER))
    {
        let _ = delete_once_closed(&own, dir);
    }
}

/// Whether the copy of Limani that's running is the installed one.
pub fn runs_installed() -> bool {
    match (std::env::current_exe(), Places::user()) {
        (Ok(own), Some(places)) => same_path(&own, &places.exe()),
        _ => false,
    }
}

/// Uninstalls all but this very program, which is returned for `delete_once_closed` where
/// it's one of Limani's copies.
fn uninstall_everything(places: &Places, keep: Keep) -> Result<Option<PathBuf>, String> {
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    // Every copy known of: the installed one, the one started at login and any running, which
    // is how a copy that was only unzipped somewhere is found.
    let mut copies = vec![places.exe()];
    copies.extend(places.start_command());
    if !is_setup(&own) {
        copies.push(own.clone());
    }
    copies.extend(quit_running()?);
    // Also after a crash that left the taskbar hidden, and before the note of the user's own
    // taskbar setting is deleted.
    shell::show_taskbar_now();
    shell::restore_other_taskbars();
    shell::give_back_autohide();
    let (own_too, done) = places.uninstall(&copies, &own, keep);
    done.map(|()| own_too.then_some(own))
}

/// The running Dock's window, if another copy of Limani runs.
fn running_limani() -> Option<HWND> {
    let mut after = None;
    loop {
        let found = unsafe { FindWindowExW(None, after, w!("LimaniDock"), None) }.ok()?;
        if !crate::running::is_own(found) {
            return Some(found);
        }
        after = Some(found);
    }
}

/// Quits Limani if it runs, the way Quit Limani does, so it gives the taskbar back. Works on
/// every version. Returns the programs that ran.
fn quit_running() -> Result<Vec<PathBuf>, String> {
    let mut programs = Vec::new();
    for _ in 0..4 {
        let Some(dock) = running_limani() else {
            break;
        };
        let cannot = || "Limani is running and couldn't be quit. Quit it, then try again.";
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(dock, Some(&mut pid)) };
        programs.extend(crate::running::exe_path(pid).map(PathBuf::from));
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid)
                .map_err(|_| cannot())?;
            let ended = |ms| WaitForSingleObject(process, ms) == WAIT_OBJECT_0;
            // Closing the Dock's window is what Quit Limani does.
            let _ = PostMessageW(Some(dock), WM_CLOSE, WPARAM(0), LPARAM(0));
            let mut gone = ended(8000);
            if !gone {
                // It hangs: end it, and give back what it couldn't.
                let _ = TerminateProcess(process, 1);
                gone = ended(3000);
                shell::give_back_autohide();
                shell::give_screen_back(false);
            }
            let _ = CloseHandle(process);
            if !gone {
                return Err(cannot().to_owned());
            }
        }
    }
    Ok(programs)
}

/// Deletes `exe`, the program running now, once it has ended (it's tried for a minute), then
/// `dir` if that leaves it empty. The paths go in the environment, so no character in them can
/// be taken for part of the command.
fn delete_once_closed(exe: &Path, dir: &Path) -> io::Result<()> {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into()))
        .join("System32");
    Command::new(system.join("cmd.exe"))
        .raw_arg(
            "/d /v:off /c for /l %i in (1,1,60) do @if exist \"%LIMANI_EXE%\" \
             (del /f /q \"%LIMANI_EXE%\" >nul 2>&1 & \
             if exist \"%LIMANI_EXE%\" ping -n 2 127.0.0.1 >nul) \
             & rd \"%LIMANI_DIR%\" >nul 2>&1",
        )
        .env("LIMANI_EXE", exe)
        .env("LIMANI_DIR", dir)
        .current_dir(system)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

/// Tries `action` for two seconds: a program that just ended, or an antivirus looking at it,
/// can hold on to its file for a moment.
fn retry(mut action: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..10 {
        match action() {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(200));
            }
            done => return done,
        }
    }
    action()
}

/// Whether `path` is a Limani program, going by its name: nothing else is ever deleted.
fn is_limani(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.starts_with("limani") && name.ends_with(".exe")
}

fn same_path(a: &Path, b: &Path) -> bool {
    let lower = |path: &Path| path.to_string_lossy().to_lowercase();
    lower(a) == lower(b)
}

fn make_shortcut(shortcut: &Path, exe: &Path) -> windows::core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        if let Some(dir) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        link.SetDescription(w!("A macOS-style Dock, menu bar and Spotlight"))?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(shortcut), true)
    }
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_install_brings_back_what_ran() {
        let ran = PathBuf::from(r"C:\unzipped\limani.exe");
        let installed = PathBuf::from(r"C:\programs\limani.exe");
        let one = std::slice::from_ref(&ran);
        assert_eq!(to_bring_back(one, &installed, false), Some(ran.clone()));
        assert_eq!(to_bring_back(&[], &installed, false), None);
        assert_eq!(to_bring_back(&[], &installed, true), Some(installed));
    }

    #[test]
    fn uninstalling_keeps_a_note_that_says_something() {
        let folder = std::env::temp_dir().join(format!("limani-data-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("icons")).unwrap();
        std::fs::write(folder.join("settings.ini"), "a = 1").unwrap();
        std::fs::write(folder.join("notes.txt"), "milk").unwrap();
        delete_data(&folder, Keep::Settings).unwrap();
        assert!(folder.join("settings.ini").exists() && folder.join("icons").exists());
        delete_data(&folder, Keep::Note).unwrap();
        let left: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["notes.txt"]);
        // An empty one goes with the rest.
        std::fs::write(folder.join("notes.txt"), "").unwrap();
        delete_data(&folder, Keep::Note).unwrap();
        assert!(!folder.exists());
        // Removing everything takes a written one too.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "milk").unwrap();
        delete_data(&folder, Keep::Nothing).unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn only_a_choice_uninstalls_and_return_keeps_the_settings() {
        assert_eq!(keep_for(Answer::Confirm), Some(Keep::Settings));
        assert_eq!(keep_for(Answer::Other), Some(Keep::Nothing));
        assert_eq!(keep_for(Answer::Cancel), None);
    }

    #[test]
    fn the_name_or_an_argument_says_what_to_do() {
        let mode = |exe: &str, arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
            mode_of(Path::new(exe), &arguments)
        };
        assert_eq!(mode(r"C:\setup\limani.exe", &[]), None);
        assert_eq!(
            mode(r"C:\x\limani-0.9.3-setup (1).exe", &[]),
            Some((Mode::Install, false))
        );
        assert_eq!(
            mode(r"C:\x\limani.exe", &["--uninstall", "--quiet"]),
            Some((Mode::Uninstall, true))
        );
        assert_eq!(
            mode(r"C:\x\limani-0.9.6-setup.exe", &["--update"]),
            Some((Mode::Update, false))
        );
    }

    #[test]
    fn only_limani_programs_are_ever_deleted() {
        assert!(is_limani(Path::new(r"C:\x\Limani.exe")));
        assert!(!is_limani(Path::new(r"C:\x\other.exe")));
        assert!(!is_limani(Path::new(r"C:\limani\")));
    }

    /// Installs into a temporary folder and a registry key of its own, then uninstalls.
    #[test]
    fn uninstalling_takes_away_all_that_installing_added() {
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
        }
        let base = std::env::temp_dir().join(format!("limani setup & test {}", std::process::id()));
        std::fs::create_dir_all(base.join("data")).unwrap();
        std::fs::write(base.join("data").join("settings.ini"), "x").unwrap();
        let key = format!(r"Software\LimaniTest{}", std::process::id());
        let places = Places {
            dir: base.join("app"),
            shortcut: base.join("Limani.lnk"),
            data: base.join("data"),
            entry: format!(r"{key}\Uninstall").into(),
            run: format!(r"{key}\Run").into(),
            approved: format!(r"{key}\Approved").into(),
        };
        // A copy unzipped elsewhere, started at login, next to a file that isn't Limani's.
        let unzipped = base.join("unzipped");
        std::fs::create_dir_all(&unzipped).unwrap();
        let old = unzipped.join("limani.exe");
        std::fs::write(&old, "old").unwrap();
        std::fs::write(unzipped.join("mine.txt"), "mine").unwrap();
        let command: Vec<u16> = format!("\"{}\"\0", old.display()).encode_utf16().collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &places.run,
                w!("Limani"),
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
        }
        .ok()
        .unwrap();

        let program = base.join("limani-setup.exe");
        std::fs::write(&program, "new").unwrap();
        // Twice, as an update does.
        places.install(&program).unwrap();
        places.install(&program).unwrap();
        assert_eq!(std::fs::read_to_string(places.exe()).unwrap(), "new");
        assert!(places.shortcut.exists());
        assert_eq!(places.start_command(), Some(old.clone()));

        // The installed copy is the one running: all but it goes.
        let copies = [places.exe(), old.clone()];
        let (own_too, done) = places.uninstall(&copies, &places.exe(), Keep::Nothing);
        done.unwrap();
        assert!(own_too && places.exe().exists());
        assert!(!old.exists() && !places.shortcut.exists() && !places.data.exists());
        assert!(unzipped.join("mine.txt").exists());
        assert_eq!(places.start_command(), None);
        let entry = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &places.entry) };
        assert!(entry.is_err(), "the entry in Installed apps is left");

        // And then it goes by itself.
        delete_once_closed(&places.exe(), &places.dir).unwrap();
        for _ in 0..50 {
            if !places.dir.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!places.dir.exists());
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
