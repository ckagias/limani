//! Loads many apps' icons in a short-lived copy of Limani (`limani.exe --icons <size>`), so
//! the memory Windows' shell keeps for them is given back when it ends. Asked for an icon
//! bigger than 48 pixels, the shell keeps a 256-pixel copy of each in a cache of the process
//! that asked, for as long as that process lives: for every app in Apps, some 30 MB.
//!
//! The helper reads one shell name per line, then answers each in turn: its line's number,
//! width and height (little-endian u32s), then the picture's pixels, premultiplied RGBA. A
//! width of 0 means it has no icon.

use std::io::{BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdout, Command, Stdio};

use tiny_skia::{IntSize, Pixmap};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
use windows::core::HSTRING;

const FLAG: &str = "--icons";
/// No console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The most pixels across an answer can claim, so a broken one can't ask for gigabytes.
const LARGEST: u32 = 1024;

/// The icon size this copy of Limani was started to load, if it's a helper.
pub fn requested() -> Option<u32> {
    let mut arguments = std::env::args().skip_while(|a| a != FLAG);
    arguments.next()?;
    arguments.next()?.parse().ok()
}

/// The helper's work: every shell name on standard input, its icon `size` pixels big.
pub fn run(size: u32) {
    // Some icons come from shell extensions that only work in a single-threaded apartment.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for (i, name) in input.lines().enumerate() {
        let item: Option<IShellItem> =
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None).ok() };
        let icon = item.and_then(|item| crate::icons::load(&item, size));
        let (w, h) = icon.as_ref().map_or((0, 0), |p| (p.width(), p.height()));
        let mut answer = Vec::with_capacity(12);
        for n in [i as u32, w, h] {
            answer.extend_from_slice(&n.to_le_bytes());
        }
        let sent = out
            .write_all(&answer)
            .and_then(|()| out.write_all(icon.as_ref().map_or(&[][..], |p| p.data())))
            .and_then(|()| out.flush());
        if sent.is_err() {
            return;
        }
    }
}

/// A helper at work on a list of names, its answers read as they come.
pub struct Loader {
    child: Child,
    answers: BufReader<ChildStdout>,
}

/// Starts a helper loading the icons of `names`, `size` pixels big. None if it can't start.
pub fn spawn(size: u32, names: &[String]) -> Option<Loader> {
    let exe = std::env::current_exe().ok()?;
    let mut child = Command::new(exe)
        .arg(FLAG)
        .arg(size.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let list = names.join("\n");
    // From a thread of its own, so a long list can't fill the pipe while nobody reads.
    std::thread::spawn(move || {
        let _ = input.write_all(list.as_bytes());
    });
    let answers = BufReader::new(child.stdout.take()?);
    Some(Loader { child, answers })
}

impl Loader {
    /// The next answer: which name it's for, by its place in the list, and its icon if it has
    /// one. None once the helper is done, or if it stopped.
    pub fn next(&mut self) -> Option<(usize, Option<Pixmap>)> {
        let mut head = [0u8; 12];
        self.answers.read_exact(&mut head).ok()?;
        let n = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap_or_default());
        let (index, w, h) = (n(0) as usize, n(4), n(8));
        if w == 0 || h == 0 {
            return Some((index, None));
        }
        if w > LARGEST || h > LARGEST {
            return None;
        }
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        self.answers.read_exact(&mut pixels).ok()?;
        Some((index, Pixmap::from_vec(pixels, IntSize::from_wh(w, h)?)))
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        // Done or not, it goes, and is waited for so it leaves nothing behind.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
