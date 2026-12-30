//! Clipboard history for Spotlight (Ctrl+4, as Cmd+4 on macOS Tahoe): the text copied lately,
//! newest first. Kept in memory only, so it's gone when Limani quits, and never anything an
//! app marks as private: password managers flag what they copy so clipboard history and
//! cloud clipboard leave it alone, and so does this.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::core::w;

/// How many copies are kept.
pub const MAX: usize = 50;
/// The most text kept, in bytes, all copies together. Older copies make room, and a copy
/// bigger than this isn't kept at all: cut short, it would paste as something else.
const MOST_TEXT: usize = 2_000_000;
const CF_UNICODETEXT: u32 = 13;

thread_local! {
    static HISTORY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static LISTENING: Cell<Option<HWND>> = const { Cell::new(None) };
}

/// Starts or stops noting what's copied, `hwnd` getting `WM_CLIPBOARDUPDATE` for each copy.
/// Stopping forgets the history.
pub fn set_on(hwnd: HWND, on: bool) {
    match (on, LISTENING.get()) {
        (true, None) => {
            if unsafe { AddClipboardFormatListener(hwnd) }.is_ok() {
                LISTENING.set(Some(hwnd));
            }
        }
        (false, Some(listening)) => {
            unsafe {
                let _ = RemoveClipboardFormatListener(listening);
            }
            LISTENING.set(None);
            HISTORY.with_borrow_mut(Vec::clear);
        }
        _ => {}
    }
}

/// Puts `text` on the clipboard, for the user to paste. Whether it got there.
pub fn set_text(hwnd: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let mut placed = false;
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                let _ = GlobalUnlock(memory);
                placed = SetClipboardData(
                    CF_UNICODETEXT,
                    Some(windows::Win32::Foundation::HANDLE(memory.0)),
                )
                .is_ok();
            }
        }
        let _ = CloseClipboard();
        placed
    }
}

/// Whether the history is being kept.
pub fn on() -> bool {
    LISTENING.get().is_some()
}

/// The copies, newest first.
pub fn history() -> Vec<String> {
    HISTORY.with_borrow(Clone::clone)
}

/// Something was copied: notes its text unless it's private.
pub fn changed(hwnd: HWND) {
    if !on() {
        return;
    }
    if let Some(text) = read(hwnd) {
        add(text);
    }
}

fn add(text: String) {
    if text.len() > MOST_TEXT {
        return;
    }
    HISTORY.with_borrow_mut(|history| {
        history.retain(|t| *t != text);
        history.insert(0, text);
        history.truncate(MAX);
        let mut size = 0;
        let fit = history
            .iter()
            .take_while(|t| {
                size += t.len();
                size <= MOST_TEXT
            })
            .count();
        history.truncate(fit);
    });
}

/// The clipboard's text, unless an app asked for it to stay out of history.
fn read(hwnd: HWND) -> Option<String> {
    unsafe {
        let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let ignore = RegisterClipboardFormatW(w!("Clipboard Viewer Ignore"));
        let can_include = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        for private in [exclude, ignore] {
            if private != 0 && IsClipboardFormatAvailable(private).is_ok() {
                return None;
            }
        }
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            return None;
        }
        // Another app may hold the clipboard for a moment; this copy is then missed.
        OpenClipboard(Some(hwnd)).ok()?;
        let allowed = can_include == 0
            || IsClipboardFormatAvailable(can_include).is_err()
            || GetClipboardData(can_include).ok().is_none_or(|data| {
                let memory = HGLOBAL(data.0);
                let value = GlobalLock(memory).cast::<u32>();
                let yes = value.is_null() || GlobalSize(memory) < 4 || *value != 0;
                let _ = GlobalUnlock(memory);
                yes
            });
        let text = allowed
            .then(|| GetClipboardData(CF_UNICODETEXT).ok())
            .flatten()
            .and_then(|data| {
                let memory = HGLOBAL(data.0);
                let start = GlobalLock(memory).cast::<u16>();
                if start.is_null() {
                    return None;
                }
                let most = GlobalSize(memory) / 2;
                let mut len = 0;
                while len < most && *start.add(len) != 0 {
                    len += 1;
                }
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, len));
                let _ = GlobalUnlock(memory);
                Some(text)
            });
        let _ = CloseClipboard();
        let text = text?;
        if text.trim().is_empty() {
            return None;
        }
        Some(text)
    }
}

/// The copies containing `query`, any case or accents, newest first.
pub fn find(history: &[String], query: &str) -> Vec<String> {
    let query = crate::search::fold(query.trim());
    history
        .iter()
        .filter(|text| query.is_empty() || crate::search::fold(text).contains(&query))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_comes_first_and_repeats_move_up() {
        HISTORY.with_borrow_mut(Vec::clear);
        add("one".into());
        add("two".into());
        add("one".into());
        assert_eq!(history(), ["one", "two"]);
        for i in 0..MAX + 5 {
            add(i.to_string());
        }
        assert_eq!(history().len(), MAX);
        HISTORY.with_borrow_mut(Vec::clear);
    }

    #[test]
    fn long_copies_are_kept_whole_and_the_oldest_make_room() {
        HISTORY.with_borrow_mut(Vec::clear);
        let long = "a".repeat(MOST_TEXT / 2);
        add("old".into());
        add(long.clone());
        assert_eq!(history(), [long.clone(), "old".to_owned()]);
        add("b".repeat(MOST_TEXT + 1));
        assert_eq!(history().len(), 2);
        add("c".repeat(MOST_TEXT / 2));
        assert_eq!(history().len(), 2);
        assert_eq!(history()[1], long);
        HISTORY.with_borrow_mut(Vec::clear);
    }

    #[test]
    fn finding_ignores_case_and_an_empty_query_lists_all() {
        let history = vec!["Hello World".to_owned(), "other".to_owned()];
        assert_eq!(find(&history, "world"), ["Hello World"]);
        assert_eq!(find(&history, "  ").len(), 2);
    }
}
