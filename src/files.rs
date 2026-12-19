//! Reading and writing Limani's own files in `%APPDATA%\Limani` without losing what they hold.
//! A save goes to a copy beside the file and takes its place in one step, so a crash half way
//! leaves the old file whole. A file that can't be read is not the same as a missing one: only
//! a missing file may be started afresh.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What reading a file came to.
#[derive(Debug, PartialEq)]
pub enum Read {
    Text(String),
    /// There is no such file.
    Missing,
    /// The file is there, but nothing could be read from it: it was locked or kept out.
    Unreadable,
}

/// How often a read is tried when the file is busy, and how long between tries.
const TRIES: u32 = 5;
const WAIT: Duration = Duration::from_millis(40);

/// The text in the file at `path`, whether it was saved as UTF-8, UTF-16 or in Windows' own
/// code page. A file another program holds for a moment is tried again.
pub fn read(path: &Path) -> Read {
    read_with(path, TRIES, WAIT)
}

fn read_with(path: &Path, tries: u32, wait: Duration) -> Read {
    for attempt in 0..tries {
        match std::fs::read(path) {
            Ok(bytes) => return Read::Text(decode(&bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Read::Missing,
            // Only a file held by another program is worth waiting for.
            Err(e) if held_by_another(&e) && attempt + 1 < tries => std::thread::sleep(wait),
            Err(_) => break,
        }
    }
    Read::Unreadable
}

/// Whether `error` says another program has the file open, and will let go of it soon:
/// ERROR_SHARING_VIOLATION or ERROR_LOCK_VIOLATION.
fn held_by_another(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(32 | 33))
}

/// `bytes` as text: a byte order mark says UTF-16, otherwise UTF-8, and a file that isn't
/// is taken in Windows' code page, as Notepad's "ANSI" saves it.
fn decode(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], word: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| word([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            match std::str::from_utf8(bytes) {
                Ok(text) => text.to_owned(),
                Err(_) => {
                    crate::quicklook_load::code_page(bytes, windows::Win32::Globalization::CP_ACP)
                        .unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
                }
            }
        }
    }
}

/// Saves `text` as the file at `path`, making its folder if need be. The old file stays
/// whole until the new one is complete.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let copy = copy_path(path);
    let written = std::fs::write(&copy, text);
    if written.is_ok() && std::fs::rename(&copy, path).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&copy);
    // A copy that couldn't be written whole (a full disk) says nothing about the file, which
    // stays as it was. Only a file that something holds, so it can't be replaced, is written
    // into.
    written?;
    std::fs::write(path, text)
}

fn copy_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("limani-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_saved_file_reads_back_and_leaves_no_copy() {
        let dir = folder("round");
        let file = dir.join("a.txt");
        write(&file, "one\n").unwrap();
        write(&file, "two\n").unwrap();
        assert_eq!(read(&file), Read::Text("two\n".into()));
        assert!(!copy_path(&file).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_copy_that_cannot_be_written_leaves_the_file_as_it_was() {
        let dir = folder("full-disk");
        let file = dir.join("a.txt");
        write(&file, "whole").unwrap();
        // A folder where the copy should go: writing it fails, as it does on a full disk.
        std::fs::create_dir(copy_path(&file)).unwrap();
        assert!(write(&file, "new").is_err());
        assert_eq!(read(&file), Read::Text("whole".into()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_save_makes_the_folder() {
        let dir = folder("folder");
        let file = dir.join("inside").join("a.txt");
        write(&file, "x").unwrap();
        assert_eq!(read(&file), Read::Text("x".into()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_file_is_missing() {
        let dir = folder("missing");
        assert_eq!(read(&dir.join("none.txt")), Read::Missing);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_a_missing_one() {
        let dir = folder("unreadable");
        // A folder where the file should be: it exists, and can't be read as a file.
        let file = dir.join("a.txt");
        std::fs::create_dir(&file).unwrap();
        assert_eq!(read_with(&file, 2, Duration::ZERO), Read::Unreadable);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_for_good_is_not_waited_for() {
        let dir = folder("not-waited");
        let file = dir.join("a.txt");
        std::fs::create_dir(&file).unwrap();
        let start = std::time::Instant::now();
        assert_eq!(
            read_with(&file, 5, Duration::from_secs(5)),
            Read::Unreadable
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_held_open_by_another_program_is_read_once_it_is_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("held");
        let file = dir.join("a.txt");
        std::fs::write(&file, "kept").unwrap();
        // Opened with no sharing: reading it fails with a sharing violation meanwhile.
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        assert_eq!(read_with(&file, 2, Duration::ZERO), Read::Unreadable);
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(holder);
        });
        assert_eq!(
            read_with(&file, 20, Duration::from_millis(50)),
            Read::Text("kept".into())
        );
        release.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn text_saved_as_utf16_or_with_a_mark_reads_as_text() {
        let text = "a = 1\nname = Εικόνα\n";
        let le: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let be: Vec<u8> = [0xFE, 0xFF]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        let marked: Vec<u8> = [0xEF, 0xBB, 0xBF].into_iter().chain(text.bytes()).collect();
        assert_eq!(decode(&le), text);
        assert_eq!(decode(&be), text);
        assert_eq!(decode(&marked), text);
        assert_eq!(decode(text.as_bytes()), text);
    }

    #[test]
    fn text_in_the_windows_code_page_keeps_its_plain_letters() {
        // 0xE9 alone isn't UTF-8; whatever it stands for, the lines around it survive.
        let text = decode(b"a = 1\nname = caf\xE9\nb = 2\n");
        assert!(text.starts_with("a = 1\nname = caf"));
        assert!(text.ends_with("\nb = 2\n"));
    }
}
