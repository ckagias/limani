//! The search field Spotlight and Apps share: what's typed, typing and deleting (Ctrl+Backspace
//! for a word), Ctrl+A to select it all so typing replaces it, Ctrl+V to paste, characters
//! that arrive in two halves, the blinking caret, and drawing it all.

use std::cell::RefCell;

use tiny_skia::{Color, IntRect, Pixmap, PixmapPaint, Rect, Transform};
use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

/// Ctrl+V, as it arrives in WM_CHAR.
pub const PASTE: u16 = 0x16;
const CF_UNICODETEXT: u32 = 13;

pub struct Field {
    pub query: String,
    /// Typing replaces the whole query, as after reopening Spotlight.
    pub all_selected: bool,
    pub caret_on: bool,
    /// Half of a character typed as two UTF-16 units, waiting for the other half.
    high_surrogate: Option<u16>,
    /// The query's picture, kept for drawing again while nothing changes, with what it shows.
    glyphs: RefCell<Option<(Shown, Glyphs)>>,
}

/// What a picture of the query shows: the text, its size and the room it had.
type Shown = (String, u32, u32);
/// Rendered text and the width it takes.
type Glyphs = Option<(Pixmap, u32)>;

/// What a key did to the field.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    /// The query changed: search again.
    Text,
    /// Only how it looks changed: draw again.
    Look,
    None,
}

/// Where a field is drawn and how, in pixels.
pub struct Place {
    /// The text's left edge.
    pub x: f32,
    /// The field's middle, top to bottom.
    pub mid: f32,
    /// The widest the text shows; a longer query shows its end, cut off at the left.
    pub room: f32,
    /// The text's size.
    pub size: f32,
    pub caret_height: f32,
    /// The caret's place while empty, from `x`.
    pub empty_caret: f32,
    /// The placeholder's opacity.
    pub faint: f32,
    pub scale: f32,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            query: String::new(),
            all_selected: false,
            caret_on: true,
            high_surrogate: None,
            glyphs: RefCell::new(None),
        }
    }
}

impl Field {
    /// Starts with `query` typed.
    pub fn with(query: &str) -> Self {
        Self {
            query: query.to_owned(),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.query.is_empty()
    }

    /// What's typed, unless it's all selected and so about to be replaced.
    pub fn kept(&self) -> &str {
        if self.all_selected { "" } else { &self.query }
    }

    pub fn type_text(&mut self, text: &str) {
        if std::mem::take(&mut self.all_selected) {
            self.query.clear();
        }
        self.query.push_str(text);
        self.caret_on = true;
    }

    pub fn backspace(&mut self, word: bool) {
        if std::mem::take(&mut self.all_selected) {
            self.query.clear();
        } else if word {
            let kept = self.query.trim_end().len();
            let start = self.query[..kept]
                .rfind(char::is_whitespace)
                .map_or(0, |i| i + 1);
            self.query.truncate(start);
        } else {
            self.query.pop();
        }
        self.caret_on = true;
    }

    /// Empties the field, as Esc does first; false if it was empty already.
    pub fn clear(&mut self) -> bool {
        self.all_selected = false;
        !std::mem::take(&mut self.query).is_empty()
    }

    /// Selects it all, so typing replaces it; nothing to select while it's empty.
    pub fn select_all(&mut self) {
        self.all_selected = !self.query.is_empty();
    }

    /// Handles a WM_CHAR. `pasted` is the clipboard's text, read beforehand when `unit` is
    /// [`PASTE`].
    pub fn char(&mut self, unit: u16, pasted: Option<String>) -> Change {
        match unit {
            // Backspace, and Ctrl+Backspace for a word.
            0x08 | 0x7F => self.backspace(unit == 0x7F),
            // Ctrl+A
            0x01 => {
                self.select_all();
                return Change::Look;
            }
            PASTE => match pasted {
                Some(text) => self.type_text(&text),
                None => return Change::None,
            },
            // Return, Esc and Tab are keys; other control characters do nothing.
            0..0x20 => return Change::None,
            0xD800..0xDC00 => {
                self.high_surrogate = Some(unit);
                return Change::None;
            }
            _ => {
                let units = match self.high_surrogate.take() {
                    Some(high) => vec![high, unit],
                    None => vec![unit],
                };
                self.type_text(&String::from_utf16_lossy(&units));
            }
        }
        Change::Text
    }

    /// The query's picture at `at`, its end in view when it's too long to show whole.
    fn query_glyphs(&self, at: &Place) -> Glyphs {
        let key = (self.query.clone(), at.size.to_bits(), at.room as u32);
        let mut kept = self.glyphs.borrow_mut();
        if let Some((shown, glyphs)) = kept.as_ref()
            && *shown == key
        {
            return glyphs.clone();
        }
        let style = crate::text::Style {
            size: at.size,
            bold: false,
        };
        let glyphs = crate::text::render_end(&self.query, &style, at.room as u32);
        *kept = Some((key, glyphs.clone()));
        glyphs
    }

    /// Draws the query, or `placeholder` while it's empty, then the caret; the query marked in
    /// blue while it's all selected.
    pub fn draw(&self, canvas: &mut Pixmap, placeholder: Option<&(Pixmap, u32)>, at: &Place) {
        let (id, s) = (Transform::identity(), at.scale);
        let empty = self.query.is_empty();
        let query = if empty { None } else { self.query_glyphs(at) };
        let mut end = at.x + if empty { at.empty_caret } else { 0.0 };
        if let Some((glyphs, used)) = if empty { placeholder } else { query.as_ref() } {
            let visible = (*used as f32).min(at.room);
            let top = (at.mid - glyphs.height() as f32 / 2.0).round();
            if self.all_selected
                && let Some(mark) = Rect::from_xywh(
                    at.x - 1.0 * s,
                    at.mid - at.caret_height / 2.0 - 2.0 * s,
                    visible + 2.0 * s,
                    at.caret_height + 4.0 * s,
                )
            {
                let paint = crate::render::paint(Color::from_rgba8(10, 98, 230, 150));
                canvas.fill_rect(mark, &paint, id, None);
            }
            let crop = IntRect::from_xywh(0, 0, visible.max(1.0) as u32, glyphs.height());
            if let Some(part) = crop.and_then(|r| glyphs.clone_rect(r)) {
                let paint = PixmapPaint {
                    opacity: if empty { at.faint } else { 1.0 },
                    ..PixmapPaint::default()
                };
                canvas.draw_pixmap(at.x as i32, top as i32, part.as_ref(), &paint, id, None);
            }
            if !empty {
                end = at.x + visible;
            }
        }
        if self.caret_on
            && !self.all_selected
            && let Some(caret) = Rect::from_xywh(
                end + 1.0 * s,
                at.mid - at.caret_height / 2.0,
                (1.5 * s).max(1.0),
                at.caret_height,
            )
        {
            let paint = crate::render::paint(Color::from_rgba8(10, 132, 255, 255));
            canvas.fill_rect(caret, &paint, id, None);
        }
    }
}

/// The clipboard's text, its first line only, for pasting into a field. Read it with nothing
/// borrowed.
pub fn clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|data| {
            let memory = HGLOBAL(data.0);
            let start = GlobalLock(memory).cast::<u16>();
            if start.is_null() {
                return None;
            }
            let mut len = 0;
            while *start.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, len));
            let _ = GlobalUnlock(memory);
            Some(text)
        });
        let _ = CloseClipboard();
        text.map(|t| t.lines().next().unwrap_or("").to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_deleting_and_replacing_a_selection() {
        let mut field = Field::default();
        for unit in "visual studio".encode_utf16() {
            assert_eq!(field.char(unit, None), Change::Text);
        }
        assert_eq!(field.char(0x7F, None), Change::Text);
        assert_eq!(field.query, "visual ");
        assert_eq!(field.char(0x08, None), Change::Text);
        assert_eq!(field.query, "visual");
        assert_eq!(field.char(0x01, None), Change::Look);
        assert_eq!(field.kept(), "");
        assert_eq!(field.char(PASTE, Some("code".into())), Change::Text);
        assert_eq!(field.query, "code");
        // An emoji arrives in two halves.
        let halves: Vec<u16> = "🙂".encode_utf16().collect();
        assert_eq!(field.char(halves[0], None), Change::None);
        assert_eq!(field.char(halves[1], None), Change::Text);
        assert_eq!(field.query, "code🙂");
        assert!(field.clear());
        assert!(!field.clear());
    }
}
