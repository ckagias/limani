//! Reads the wallpaper for Settings' pictures in a short-lived copy of Limani
//! (`limani.exe --sky <width> <height>`). Asking Windows for a picture's thumbnail brings
//! some eighteen DLLs and over a megabyte into the process that asks, and Windows never
//! lets them go; in a copy that ends with the answer they go with it.
//!
//! The helper answers on standard output with `width` by `height` pixels, premultiplied
//! RGBA, the wallpaper scaled to cover them. No output means there's no picture to give.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

use tiny_skia::{IntSize, Pixmap};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

const FLAG: &str = "--sky";
/// No console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The most pixels across a picture may be, so a wrong ask can't claim gigabytes.
const LARGEST: u32 = 2560;
/// How long a helper has to answer: a wallpaper on a share that doesn't come isn't waited for.
const LIMIT: Duration = Duration::from_secs(3);

/// The size this copy of Limani was started to read the wallpaper at, if it's a helper.
pub fn requested() -> Option<(u32, u32)> {
    let mut arguments = std::env::args().skip_while(|a| a != FLAG);
    arguments.next()?;
    let width = arguments.next()?.parse().ok()?;
    let height = arguments.next()?.parse().ok()?;
    (0 < width && width <= LARGEST && 0 < height && height <= LARGEST).then_some((width, height))
}

/// The helper's work: prints the wallpaper's pixels.
pub fn run(width: u32, height: u32) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if let Some(sky) = crate::settings_scenes::read_sky(width, height) {
        let mut out = std::io::stdout();
        let _ = out.write_all(sky.data()).and_then(|()| out.flush());
    }
}

/// The pixels a helper printed as a picture, if they are exactly one of this size.
fn from_answer(pixels: Vec<u8>, width: u32, height: u32) -> Option<Pixmap> {
    Pixmap::from_vec(pixels, IntSize::from_wh(width, height)?)
}

/// The wallpaper `width` by `height` pixels, read by a helper. None if there's no picture, the
/// helper can't start or is too slow.
pub fn ask(width: u32, height: u32) -> Option<Pixmap> {
    if width == 0 || height == 0 || width > LARGEST || height > LARGEST {
        return None;
    }
    let mut child = Command::new(std::env::current_exe().ok()?)
        .arg(FLAG)
        .arg(width.to_string())
        .arg(height.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut pixels = Vec::new();
        let _ = stdout.read_to_end(&mut pixels);
        let _ = send.send(pixels);
    });
    let answer = receive.recv_timeout(LIMIT);
    // Done or not, it goes, and is waited for so it leaves nothing behind.
    let _ = child.kill();
    let _ = child.wait();
    from_answer(answer.ok()?, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_make_a_picture_only_when_they_fit_its_size() {
        assert!(from_answer(vec![0; 4 * 6], 3, 2).is_some());
        assert!(from_answer(Vec::new(), 3, 2).is_none());
        assert!(from_answer(vec![0; 4 * 6 - 1], 3, 2).is_none());
        assert!(from_answer(vec![0; 4 * 6 + 4], 3, 2).is_none());
        assert!(ask(0, 5).is_none() && ask(5, LARGEST + 1).is_none());
    }
}
