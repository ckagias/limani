//! Draws a PDF's pages in a short-lived copy of Limani (`limani.exe --pdf <width> <path>`).
//! Windows' PDF renderer keeps some 45 MB for itself in the process that first uses it, and
//! never gives it back, so Quick Look has it drawn in a copy that ends with the preview.
//!
//! The helper first answers with the number of pages and each one's size drawn `width` pixels
//! across (little-endian u32s: the count, then a width and a height for each; a count of 0
//! means it couldn't open the file). Then, for each page number it reads on a line of its own,
//! it answers with the number again, the width and height, and the pixels, premultiplied
//! RGBA. A width of 0 means that page couldn't be drawn.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tiny_skia::{IntSize, Pixmap};

const FLAG: &str = "--pdf";
/// No console window for the helper.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The most memory one page's pixels may take, so a broken answer can't ask for gigabytes.
pub const MOST_PAGE_BYTES: u64 = 128 << 20;
/// How long a helper has to say what the file holds, so one stuck on a file that won't come
/// (an offline share) is ended, not left holding its memory.
const OPEN_LIMIT: Duration = Duration::from_secs(15);
/// The most pages a PDF's answer may claim.
const MOST_PAGES: u32 = 100_000;

/// The width and file this copy of Limani was started to draw, if it's a helper.
pub fn requested() -> Option<(u32, String)> {
    let mut arguments = std::env::args().skip_while(|a| a != FLAG);
    arguments.next()?;
    let width = arguments.next()?.parse().ok()?;
    Some((width, arguments.next()?))
}

/// The helper's work: the answer about the file, then one page for every number it's sent.
pub fn run(width: u32, path: &str) {
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        )
    };
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let opened = crate::quicklook::open_document(path).and_then(|document| {
        let sizes = crate::quicklook::page_sizes(&document, width)?;
        Ok((document, sizes))
    });
    let Ok((document, sizes)) = opened else {
        let _ = out
            .write_all(&0u32.to_le_bytes())
            .and_then(|()| out.flush());
        return;
    };
    let mut head = (sizes.len() as u32).to_le_bytes().to_vec();
    for (w, h) in &sizes {
        head.extend_from_slice(&w.to_le_bytes());
        head.extend_from_slice(&h.to_le_bytes());
    }
    if out.write_all(&head).and_then(|()| out.flush()).is_err() {
        return;
    }
    let mut lines = BufReader::new(std::io::stdin().lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        let Ok(index) = line.trim().parse::<u32>() else {
            return;
        };
        // A page too big to send is one that couldn't be drawn, not one to stop at.
        let page = crate::quicklook::render_page(&document, index, width)
            .ok()
            .filter(|page| page.data().len() as u64 <= MOST_PAGE_BYTES);
        let (w, h) = page.as_ref().map_or((0, 0), |p| (p.width(), p.height()));
        let mut answer = Vec::with_capacity(12);
        for n in [index, w, h] {
            answer.extend_from_slice(&n.to_le_bytes());
        }
        let sent = out
            .write_all(&answer)
            .and_then(|()| out.write_all(page.as_ref().map_or(&[][..], |p| p.data())))
            .and_then(|()| out.flush());
        if sent.is_err() {
            return;
        }
    }
}

/// A helper just started, and each page's size in pixels as it said.
type Opened = (Arc<Session>, Vec<(u32, u32)>);

/// A helper drawing one PDF. It goes when this is dropped, with all it took.
pub struct Session {
    child: Mutex<Child>,
    talk: Mutex<Talk>,
}

struct Talk {
    input: ChildStdin,
    answers: BufReader<ChildStdout>,
    /// An answer didn't make sense, so what comes next can't be told apart: no more are asked.
    broken: bool,
}

/// Starts a helper on the PDF at `path`, with its pages `width` pixels across, and waits for
/// it to say how big each is. None if it can't start, or the file isn't a PDF it can open.
pub fn open(path: &str, width: u32) -> Option<Opened> {
    let exe = std::env::current_exe().ok()?;
    let child = Command::new(exe)
        .arg(FLAG)
        .arg(width.to_string())
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    adopt(child, OPEN_LIMIT)
}

/// Takes a started helper in hand and waits up to `limit` for it to say what the file holds.
/// One that doesn't is ended.
fn adopt(mut child: Child, limit: Duration) -> Option<Opened> {
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let session = Arc::new(Session {
        child: Mutex::new(child),
        talk: Mutex::new(Talk {
            input,
            answers: BufReader::new(output),
            broken: false,
        }),
    });
    // Asked on a thread of its own, which ends with the helper if it has to be stopped.
    let (told, answer) = std::sync::mpsc::channel();
    let asking = Arc::clone(&session);
    std::thread::spawn(move || {
        let _ = told.send(asking.sizes());
    });
    match answer.recv_timeout(limit) {
        Ok(Some(sizes)) => Some((session, sizes)),
        _ => {
            session.stop();
            None
        }
    }
}

fn read_u32(from: &mut impl Read) -> Option<u32> {
    let mut bytes = [0u8; 4];
    from.read_exact(&mut bytes).ok()?;
    Some(u32::from_le_bytes(bytes))
}

impl Session {
    fn sizes(&self) -> Option<Vec<(u32, u32)>> {
        let mut talk = self.talk.lock().ok()?;
        let count = read_u32(&mut talk.answers)?;
        if count == 0 || count > MOST_PAGES {
            return None;
        }
        (0..count)
            .map(|_| Some((read_u32(&mut talk.answers)?, read_u32(&mut talk.answers)?)))
            .collect()
    }

    /// Page `index` drawn, or None if it couldn't be, or the helper is gone.
    pub fn page(&self, index: usize) -> Option<Pixmap> {
        let mut talk = self.talk.lock().ok()?;
        if talk.broken {
            return None;
        }
        Self::ask(&mut talk, index)
    }

    fn ask(talk: &mut Talk, index: usize) -> Option<Pixmap> {
        let broke = |talk: &mut Talk| {
            talk.broken = true;
            None
        };
        if writeln!(talk.input, "{index}")
            .and_then(|()| talk.input.flush())
            .is_err()
        {
            return broke(talk);
        }
        let (Some(of), Some(w), Some(h)) = (
            read_u32(&mut talk.answers),
            read_u32(&mut talk.answers),
            read_u32(&mut talk.answers),
        ) else {
            return broke(talk);
        };
        if of as usize != index {
            return broke(talk);
        }
        if w == 0 || h == 0 {
            return None;
        }
        if u64::from(w) * u64::from(h) * 4 > MOST_PAGE_BYTES {
            return broke(talk);
        }
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        if talk.answers.read_exact(&mut pixels).is_err() {
            return broke(talk);
        }
        Pixmap::from_vec(pixels, IntSize::from_wh(w, h)?)
    }

    /// Ends the helper now, even while it's drawing a page.
    pub fn stop(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_that_never_answers_is_ended() {
        // Stands in for a helper stuck on a file that won't come: it says nothing for 30 s.
        let child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let pid = child.id();
        let started = std::time::Instant::now();
        assert!(adopt(child, Duration::from_millis(300)).is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
        // It is gone, not left running.
        let running = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&running.stdout).contains("ping.exe"));
    }
}
