//! Updates, from Limani Settings: the button asks GitHub for the latest release and, if it's
//! newer and the user agrees, downloads its setup file, checks it's the file GitHub lists and
//! has it install itself. This is all Limani ever does online, and only when the button is
//! clicked, unless the user has it check by itself: then opening Settings asks too, at most
//! once a day, and only to say that there is one.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Data::Json::JsonObject;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, PCWSTR, w};

use crate::alert::{Alert, Answer};
use crate::files::Read;

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const LATEST: &str = "https://api.github.com/repos/ckagias/limani/releases/latest";
/// What a download is called, in a new folder of the user's temporary files. The setup file
/// deletes a folder whose name starts this way once it's done.
pub const FOLDER: &str = "limani-update-";
/// Nothing Limani downloads comes close to this.
const MOST_BYTES: usize = 64 << 20;
/// Seconds from one check Limani makes by itself to the next.
const DAY: u64 = 24 * 60 * 60;

/// A version, in an order where 0.9.10 comes after 0.9.9.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Version([u32; 3]);

impl Version {
    /// The version in "0.9.5" or a release's "v0.9.5".
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut next = || parts.next()?.parse().ok();
        let version = Version([next()?, next()?, next()?]);
        parts.next().is_none().then_some(version)
    }

    fn own() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version([0; 3]))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Release {
    version: Version,
    /// The SHA-256 of its setup file, in lower-case hex.
    sha256: String,
}

impl Release {
    fn setup_name(&self) -> String {
        format!("limani-{}-setup.exe", self.version)
    }

    fn page(&self) -> String {
        format!("{REPOSITORY}/releases/tag/v{}", self.version)
    }
}

/// What came of a check or a download, for `show_result`.
#[derive(Debug, PartialEq)]
enum Outcome {
    Latest,
    Newer(Release),
    Failed(&'static str, String),
}

/// The last check found nothing newer.
static UP_TO_DATE: AtomicBool = AtomicBool::new(false);
static CHECKING: AtomicBool = AtomicBool::new(false);
static DOWNLOADING: AtomicBool = AtomicBool::new(false);
static OUTCOME: Mutex<Option<Outcome>> = Mutex::new(None);
/// A check nobody asked for is under way. Apart from `CHECKING`, as the button doesn't show it
/// and works meanwhile.
static LOOKING: AtomicBool = AtomicBool::new(false);
/// The latest version GitHub was last heard to have.
static FOUND: Mutex<Option<Version>> = Mutex::new(None);

/// Whether a check or a download is under way.
pub fn busy() -> bool {
    CHECKING.load(Ordering::Relaxed) || DOWNLOADING.load(Ordering::Relaxed)
}

/// What Settings says under the button once a check found nothing newer, in place of an alert
/// to click away.
pub fn note() -> Option<&'static str> {
    UP_TO_DATE
        .load(Ordering::Relaxed)
        .then_some("You have the latest version.")
}

/// Lets go of what a check found, when Settings closes, so a reopened window doesn't say it
/// long after.
pub fn forget_result() {
    UP_TO_DATE.store(false, Ordering::Relaxed);
}

/// What the button in Settings says.
pub fn button() -> &'static str {
    if DOWNLOADING.load(Ordering::Relaxed) {
        "Downloading…"
    } else if CHECKING.load(Ordering::Relaxed) {
        "Checking…"
    } else {
        "Check for Updates…"
    }
}

/// Whether a newer Limani is known to be out.
pub fn available() -> bool {
    let found = *FOUND.lock().unwrap_or_else(|e| e.into_inner());
    found.is_some_and(|version| version > Version::own())
}

/// Where the last check is noted: when it was, and the version it found. A file of its own, so
/// that restoring or importing settings leaves it be.
fn record() -> Option<PathBuf> {
    crate::settings::path().map(|settings| settings.with_file_name("update.txt"))
}

fn now() -> u64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs()
}

/// When the last check was and what it found, as noted in `text`.
fn noted(text: &str) -> (u64, Option<Version>) {
    let mut words = text.split_whitespace();
    let at = words.next().and_then(|at| at.parse().ok()).unwrap_or(0);
    (at, words.next().and_then(Version::parse))
}

fn note_check(record: &Path, at: u64, found: Option<Version>) -> std::io::Result<()> {
    let found = found.map(|version| version.to_string()).unwrap_or_default();
    crate::files::write(record, &format!("{at} {found}"))
}

/// Whether a day has passed since `at`, or the clock has been set back past it.
fn due(at: u64, now: u64) -> bool {
    now.checked_sub(at).is_none_or(|age| age >= DAY)
}

/// Keeps what a check heard, for the sidebar of Settings.
fn remember(version: Version) {
    *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(version);
    if let Some(record) = record() {
        let _ = note_check(&record, now(), Some(version));
    }
}

/// The check the user has Limani make by itself: takes up what the last one found, and if that
/// was a day ago asks GitHub again in the background, posting `message` to `notify` once it has
/// heard. It says nothing of a failure, and downloads nothing.
pub fn look(notify: HWND, message: u32) {
    let Some(record) = record() else {
        return;
    };
    let (at, found) = match crate::files::read(&record) {
        Read::Text(text) => noted(&text),
        Read::Missing => (0, None),
        Read::Unreadable => return,
    };
    *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = found;
    let now = now();
    // Noted before asking, so a try that fails waits a day too; with nowhere to note it, it
    // would ask every time.
    if !due(at, now) || note_check(&record, now, found).is_err() {
        return;
    }
    if LOOKING.swap(true, Ordering::Relaxed) {
        return;
    }
    let notify = notify.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if let Ok(release) = latest() {
            remember(release.version);
        }
        LOOKING.store(false, Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(notify as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    });
}

/// Looks for a newer release in the background, posting `message` to `notify` once it knows:
/// `show_result` then says what it found.
pub fn check(notify: HWND, message: u32) {
    if busy() {
        return;
    }
    UP_TO_DATE.store(false, Ordering::Relaxed);
    in_background(&CHECKING, notify, message, || {
        let latest = latest();
        if let Ok(release) = &latest {
            remember(release.version);
        }
        Some(match latest {
            Ok(release) if release.version > Version::own() => Outcome::Newer(release),
            Ok(_) => Outcome::Latest,
            Err(error) => Outcome::Failed("Limani couldn't check for updates.", error),
        })
    });
}

/// Runs `work` on a thread of its own, with `flag` set meanwhile.
fn in_background(
    flag: &'static AtomicBool,
    notify: HWND,
    message: u32,
    work: impl FnOnce() -> Option<Outcome> + Send + 'static,
) {
    flag.store(true, Ordering::Relaxed);
    let notify = notify.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let outcome = work();
        *OUTCOME.lock().unwrap_or_else(|e| e.into_inner()) = outcome;
        flag.store(false, Ordering::Relaxed);
        unsafe {
            let _ = PostMessageW(Some(HWND(notify as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    });
}

/// How long a result waits for the alert in front of it to be answered, before looking again.
const RETRY: std::time::Duration = std::time::Duration::from_secs(1);

/// What to do with the result in `slot`.
#[derive(Debug, PartialEq)]
enum Taken {
    Nothing,
    /// An alert is open, and a second can't show: the result stays for another try.
    Later,
    Now(Outcome),
}

/// Takes the result from `slot` if it can be shown now.
fn take_outcome(slot: &Mutex<Option<Outcome>>, alert_open: bool) -> Taken {
    let slot = &mut *slot.lock().unwrap_or_else(|e| e.into_inner());
    match slot {
        None => Taken::Nothing,
        Some(_) if alert_open => Taken::Later,
        Some(_) => Taken::Now(slot.take().unwrap_or(Outcome::Latest)),
    }
}

/// Says what a check found, and offers to update; `notify` and `message` are as for `check`.
/// With another alert open it looks again a moment later, so the result isn't lost.
pub fn show_result(notify: HWND, message: u32) {
    let outcome = match take_outcome(&OUTCOME, crate::alert::is_open()) {
        Taken::Nothing => return,
        Taken::Later => {
            let notify = notify.0 as usize;
            std::thread::spawn(move || {
                std::thread::sleep(RETRY);
                unsafe {
                    let _ =
                        PostMessageW(Some(HWND(notify as *mut _)), message, WPARAM(0), LPARAM(0));
                }
            });
            return;
        }
        Taken::Now(outcome) => Some(outcome),
    };
    match outcome {
        None => {}
        // Under the button while Settings is open to show it; in an alert if it was closed
        // while the check ran.
        Some(Outcome::Latest) if crate::settings_ui::is_open() => {
            UP_TO_DATE.store(true, Ordering::Relaxed);
            crate::settings_ui::redraw();
        }
        Some(Outcome::Latest) => tell(
            "You have the latest version.",
            &format!("Limani {}", Version::own()),
        ),
        Some(Outcome::Failed(title, error)) => tell(title, &error),
        Some(Outcome::Newer(release)) => match offer(&release) {
            Answer::Cancel => {}
            Answer::Confirm if crate::setup::runs_installed() => {
                in_background(&DOWNLOADING, notify, message, move || {
                    let error = download(&release).and_then(start).err()?;
                    Some(Outcome::Failed("Limani couldn't be updated.", error))
                });
            }
            Answer::Confirm | Answer::Other => crate::shell::open_path(release.page()),
        },
    }
}

fn offer(release: &Release) -> Answer {
    let installed = crate::setup::runs_installed();
    let own = Version::own();
    let message = if installed {
        format!("You have {own}. Limani closes for a moment to update.")
    } else {
        format!("You have {own}. This copy wasn't installed, so it can't update itself.")
    };
    crate::alert::choose(Alert {
        title: format!("Limani {} is available.", release.version),
        message: Box::new(move |_| message.clone()),
        confirm: if installed { "Update" } else { "Download" },
        cancel: Some("Not Now"),
        other: installed.then_some("What's New"),
        countdown: None,
        icon: crate::setup::icon(),
    })
}

fn tell(title: &str, detail: &str) {
    let detail = detail.to_owned();
    crate::alert::choose(Alert {
        title: title.to_owned(),
        message: Box::new(move |_| detail.clone()),
        confirm: "OK",
        cancel: None,
        other: None,
        countdown: None,
        icon: crate::setup::icon(),
    });
}

fn latest() -> Result<Release, String> {
    let json = get(LATEST)?;
    read_release(&String::from_utf8_lossy(&json))
        .ok_or_else(|| "GitHub's answer wasn't understood. Try again later.".to_owned())
}

/// The release in GitHub's description of it.
fn read_release(json: &str) -> Option<Release> {
    let json = JsonObject::Parse(&HSTRING::from(json)).ok()?;
    let text = |object: &JsonObject, name: &str| {
        let value = object.GetNamedString(&HSTRING::from(name)).ok()?;
        Some(value.to_string_lossy())
    };
    let mut release = Release {
        version: Version::parse(&text(&json, "tag_name")?)?,
        sha256: String::new(),
    };
    let name = release.setup_name();
    let assets = json.GetNamedArray(&HSTRING::from("assets")).ok()?;
    for i in 0..assets.Size().ok()? {
        let asset = assets.GetObjectAt(i).ok()?;
        if text(&asset, "name")? == name {
            let digest = text(&asset, "digest")?;
            release.sha256 = digest.strip_prefix("sha256:")?.to_lowercase();
            return Some(release);
        }
    }
    None
}

/// Downloads `release`'s setup file, and returns where it is.
fn download(release: &Release) -> Result<PathBuf, String> {
    let name = release.setup_name();
    let url = format!("{REPOSITORY}/releases/download/v{}/{name}", release.version);
    let bytes = get(&url)?;
    if sha256(&bytes).as_ref() != Some(&release.sha256) {
        return Err("The download was damaged. Try again.".to_owned());
    }
    // A folder that wasn't there before, so nothing in it can be taken for part of the setup.
    let time = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("{FOLDER}{}", time.as_nanos()));
    let file = dir.join(name);
    std::fs::create_dir(&dir)
        .and_then(|()| std::fs::write(&file, &bytes))
        .map_err(|e| {
            discard(&file);
            format!("{}: {e}", dir.display())
        })?;
    Ok(file)
}

/// Runs the downloaded setup file, which closes this Limani.
fn start(setup: PathBuf) -> Result<(), String> {
    Command::new(&setup)
        .arg("--update")
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            discard(&setup);
            e.to_string()
        })
}

/// Deletes a download and its folder.
fn discard(setup: &std::path::Path) {
    let _ = std::fs::remove_file(setup);
    if let Some(dir) = setup.parent() {
        let _ = std::fs::remove_dir(dir);
    }
}

fn sha256(bytes: &[u8]) -> Option<String> {
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }
        .ok()
        .ok()?;
    Some(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> windows::core::Result<Self> {
        if handle.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// What's at `url`, which has to be an https one.
fn get(url: &str) -> Result<Vec<u8>, String> {
    let (status, bytes) = request(url).map_err(|_| {
        "GitHub couldn't be reached. Check your internet connection and try again.".to_owned()
    })?;
    match status {
        200 if bytes.len() <= MOST_BYTES => Ok(bytes),
        // Too many questions from this internet address in the last hour.
        403 | 429 => Err("GitHub is busy. Try again in an hour.".to_owned()),
        _ => Err(format!("GitHub answered with error {status}.")),
    }
}

/// Asks for `url`; returns the HTTP status and what came back. WinHTTP checks the server's
/// certificate, and never follows a redirect away from https.
fn request(url: &str) -> windows::core::Result<(u32, Vec<u8>)> {
    let rest = url.strip_prefix("https://").unwrap_or_default();
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Limani"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000)?;
        let host = HSTRING::from(host);
        let server = Handle::new(WinHttpConnect(session.0, &host, 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &HSTRING::from(format!("/{path}")),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
        let mut bytes = Vec::new();
        let mut buffer = vec![0u8; 64 << 10];
        while bytes.len() <= MOST_BYTES {
            let mut read = 0;
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            )?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read as usize]);
        }
        Ok((status, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_waits_while_an_alert_is_open() {
        let slot = Mutex::new(Some(Outcome::Latest));
        assert_eq!(take_outcome(&slot, true), Taken::Later);
        // Still there for the next try, which finds the alert gone.
        assert_eq!(take_outcome(&slot, false), Taken::Now(Outcome::Latest));
        assert_eq!(take_outcome(&slot, false), Taken::Nothing);
    }

    #[test]
    fn no_result_means_nothing_to_show_with_or_without_an_alert() {
        let slot = Mutex::new(None);
        assert_eq!(take_outcome(&slot, true), Taken::Nothing);
        assert_eq!(take_outcome(&slot, false), Taken::Nothing);
    }

    #[test]
    fn a_noted_check_reads_back() {
        let file = std::env::temp_dir().join(format!("limani-check-{}.txt", std::process::id()));
        for found in [Version::parse("0.9.22"), None] {
            note_check(&file, 1_800_000_000, found).unwrap();
            let text = std::fs::read_to_string(&file).unwrap();
            assert_eq!(noted(&text), (1_800_000_000, found));
        }
        std::fs::remove_file(file).unwrap();
        // Nothing usable there is a check long ago, that found nothing.
        assert_eq!(noted("nonsense"), (0, None));
    }

    #[test]
    fn a_check_is_due_a_day_after_the_last() {
        assert!(!due(1000, 1000 + DAY - 1));
        assert!(due(1000, 1000 + DAY));
        // A clock set back doesn't put the next one off.
        assert!(due(1000, 999));
    }

    #[test]
    fn versions_compare_by_number() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("v0.9.10") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.9.10"));
        assert_eq!(v("v0.9.5").to_string(), "0.9.5");
        for bad in ["", "0.9", "0.9.5.1", "0.9.x", "0.9.5-beta", "../0.9.5"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert_ne!(Version::own(), Version([0; 3]));
    }

    #[test]
    fn a_release_needs_its_setup_file() {
        let json = |name: &str| {
            format!(
                r#"{{"tag_name":"v0.9.6","assets":[
                    {{"name":"limani-0.9.6.zip","digest":"sha256:00"}},
                    {{"name":"{name}","digest":"sha256:AB12"}}]}}"#
            )
        };
        let release = read_release(&json("limani-0.9.6-setup.exe")).unwrap();
        assert_eq!(release.version, Version([0, 9, 6]));
        assert_eq!(release.sha256, "ab12");
        assert_eq!(read_release(&json("other.exe")), None);
        assert_eq!(read_release(r#"{"message":"Not Found"}"#), None);
        assert_eq!(read_release("<html>"), None);
    }

    #[test]
    fn hashes_are_sha_256() {
        assert_eq!(
            sha256(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    #[ignore = "goes online: downloads the latest release, without running it"]
    fn the_latest_release_downloads() {
        let release = latest().unwrap();
        let setup = download(&release).unwrap();
        println!("{}", setup.display());
        let dir = setup.parent().unwrap();
        assert!(std::fs::metadata(&setup).unwrap().len() > 1_000_000);
        discard(&setup);
        assert!(!dir.exists());
        assert!(get("https://github.com/ckagias/limani/no-such-page").is_err());
        assert!(get("https://expired.badssl.com/").is_err());
    }
}
