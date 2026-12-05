//! Spotlight: a search field in the middle of the screen, as on macOS. Typing lists apps,
//! settings, files and folders, sums and a web search as you go; Return opens the one marked
//! (Ctrl+Return shows a file in its folder), the arrows move between them, Ctrl+1 switches to
//! Apps, Ctrl+4 to the clipboard history, and Esc or a click elsewhere puts it away. It opens with Win+S, or with a tap of the
//! Windows key if that's chosen in Settings.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use tiny_skia::{
    Color, FillRule, IntRect, LineCap, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{
    ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW, IShellItem, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_IDLIST, SEE_MASK_INVOKEIDLIST, SHCreateItemFromParsingName, SHELLEXECUTEINFOW,
    SHGetIDListFromObject, ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetForegroundWindow, HWND_TOPMOST, IDC_ARROW,
    KillTimer, LoadCursorW, PostMessageW, RegisterClassExW, SW_HIDE, SW_SHOWNORMAL, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CHAR, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::render::rounded_rect;
use crate::search::{self, Hit, Kind, LIMANI_SETTINGS, Line};
use crate::surface::Surface;
use crate::text;

/// Posted when the apps and files have been gathered again, to search them.
const WM_GATHERED: u32 = WM_APP + 1;
const CARET_TIMER: usize = 1;
/// Asks for the front again while Windows holds it back, as it can while Win is still down.
const FOCUS_TIMER: usize = 2;
const FOCUS_TRIES: u32 = 12;

/// Sizes at 100% scaling.
const WIDTH: f32 = 680.0;
const FIELD: f32 = 54.0;
const HEADING: f32 = 24.0;
const ROW: f32 = 34.0;
const ICON: f32 = 24.0;
/// Room around the panel for its shadow.
const MARGIN: f32 = 24.0;
/// How many copies the clipboard history lists at once.
const CLIPS_SHOWN: usize = 12;

/// What Spotlight asks of the dock.
pub struct Host {
    /// Open Limani's settings window.
    pub settings: fn(),
}

thread_local! {
    static SPOT: RefCell<Option<Spot>> = const { RefCell::new(None) };
}

struct Spot {
    hwnd: HWND,
    host: Host,
    scale: f32,
    surface: Option<Surface>,
    query: String,
    /// Typing replaces the whole query, as after reopening.
    all_selected: bool,
    /// Half of a character typed as two UTF-16 units, waiting for the other half.
    high_surrogate: Option<u16>,
    lines: Vec<Line>,
    /// The line marked, always a hit.
    selected: Option<usize>,
    caret_on: bool,
    visible: bool,
    /// Tries left at taking the front.
    focus_tries: u32,
    /// The window in front before Spotlight opened, given back when it's put away.
    previous: Option<HWND>,
    /// The panel's top-left corner on screen.
    origin: POINT,
    last_mouse: (i32, i32),
    icons: HashMap<String, Option<Pixmap>>,
    texts: HashMap<(String, u32, bool), Option<(Pixmap, u32)>>,
    /// Searching the clipboard history (Ctrl+4) rather than everything.
    clipboard: bool,
}

/// Opens Spotlight, or puts it away if it's open, as Cmd+Space does.
pub fn toggle(host: Host) {
    let open = SPOT.with_borrow(|s| s.as_ref().is_some_and(|s| s.visible));
    if open {
        dismiss();
    } else {
        show(host);
    }
}

fn show(host: Host) {
    register_class();
    let created = SPOT.with_borrow(|s| s.is_some());
    if !created {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("LimaniSpotlight"),
                w!("Spotlight"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                GetModuleHandleW(None).ok().map(Into::into),
                None,
            )
        };
        let Ok(hwnd) = hwnd else { return };
        SPOT.set(Some(Spot {
            hwnd,
            host,
            scale: unsafe { GetDpiForSystem() } as f32 / 96.0,
            surface: None,
            query: String::new(),
            all_selected: false,
            high_surrogate: None,
            lines: Vec::new(),
            selected: None,
            caret_on: true,
            visible: false,
            focus_tries: 0,
            previous: None,
            origin: POINT::default(),
            last_mouse: (-1, -1),
            icons: HashMap::new(),
            texts: HashMap::new(),
            clipboard: false,
        }));
    }
    let front = unsafe { GetForegroundWindow() };
    let Some(hwnd) = with(|s| {
        s.previous = usable_previous(front, s.hwnd);
        s.visible = true;
        s.clipboard = false;
        s.caret_on = true;
        // The last search stays, marked so typing replaces it, as on macOS.
        s.all_selected = !s.query.is_empty();
        s.place();
        s.search();
        s.hwnd
    }) else {
        return;
    };
    let raw = hwnd.0 as isize;
    search::refresh(move || unsafe {
        let _ = PostMessageW(Some(HWND(raw as _)), WM_GATHERED, WPARAM(0), LPARAM(0));
    });
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetTimer(Some(hwnd), CARET_TIMER, 530, None);
    }
    // Spotlight is opened from the keyboard, while another app has it: bring it forward.
    crate::running::activate(hwnd);
    if unsafe { GetForegroundWindow() } != hwnd {
        with(|s| s.focus_tries = FOCUS_TRIES);
        unsafe { SetTimer(Some(hwnd), FOCUS_TIMER, 40, None) };
    }
}

/// The window to give the front back to: not Spotlight, nor Start or Search, which close as
/// Spotlight opens.
fn usable_previous(front: HWND, own: HWND) -> Option<HWND> {
    (!front.is_invalid() && front != own && !crate::running::is_start_or_search(front))
        .then_some(front)
}

fn hide() {
    let hwnd = with(|s| {
        s.visible = false;
        s.previous = None;
        s.hwnd
    });
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = KillTimer(Some(hwnd), CARET_TIMER);
            let _ = KillTimer(Some(hwnd), FOCUS_TIMER);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Puts Spotlight away and gives the front back to the window that had it, as Esc does.
fn dismiss() {
    let previous = with(|s| s.previous).flatten();
    hide();
    if let Some(window) = previous {
        unsafe {
            let _ = SetForegroundWindow(window);
        }
    }
}

fn with<R>(f: impl FnOnce(&mut Spot) -> R) -> Option<R> {
    SPOT.with_borrow_mut(|s| s.as_mut().map(f))
}

impl Spot {
    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Centred on the screen with the pointer, a fifth of the way down.
    fn place(&mut self) {
        let mut pointer = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pointer);
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let _ = GetMonitorInfoW(
                MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST),
                &mut info,
            );
        }
        let screen: RECT = info.rcMonitor;
        let width = self.px(WIDTH) as i32;
        self.origin = POINT {
            x: (screen.left + screen.right - width) / 2,
            y: screen.top + (screen.bottom - screen.top) / 5,
        };
    }

    fn search(&mut self) {
        let lines = if self.clipboard {
            let found = crate::clipboard::find(&crate::clipboard::history(), &self.query);
            let mut lines = vec![Line::Heading(if found.is_empty() {
                "Nothing copied yet"
            } else {
                "Clipboard History"
            })];
            // The newest that fit on screen; typing finds older ones.
            lines.extend(
                found
                    .into_iter()
                    .take(CLIPS_SHOWN)
                    .map(|text| Line::Hit(Hit::Clip(text))),
            );
            lines
        } else {
            let index = search::index().lock().unwrap_or_else(|e| e.into_inner());
            search::find(&index.entries, &self.query, &index.uses)
        };
        self.lines = lines;
        self.selected = self.lines.iter().position(|l| matches!(l, Line::Hit(_)));
        self.texts.clear();
        self.draw();
    }

    /// The top and height of each line, from the panel's top.
    fn layout(&self) -> Vec<(f32, f32)> {
        let mut y = self.px(FIELD) + self.px(7.0);
        self.lines
            .iter()
            .map(|line| {
                let h = match line {
                    Line::Heading(_) => self.px(HEADING),
                    Line::Hit(_) => self.px(ROW),
                };
                let top = y;
                y += h;
                (top, h)
            })
            .collect()
    }

    fn panel_height(&self) -> f32 {
        match self.layout().last() {
            Some(&(top, h)) => top + h + self.px(8.0),
            None => self.px(FIELD),
        }
    }

    /// The line under panel point `y`.
    fn line_at(&self, y: f32) -> Option<usize> {
        self.layout()
            .iter()
            .position(|&(top, h)| y >= top && y < top + h)
    }

    fn move_selection(&mut self, down: bool) {
        let hits: Vec<usize> = (0..self.lines.len())
            .filter(|&i| matches!(self.lines[i], Line::Hit(_)))
            .collect();
        if hits.is_empty() {
            return;
        }
        let at = self
            .selected
            .and_then(|s| hits.iter().position(|&h| h == s));
        let next = match (at, down) {
            (None, _) => 0,
            (Some(i), true) => (i + 1) % hits.len(),
            (Some(i), false) => (i + hits.len() - 1) % hits.len(),
        };
        self.selected = Some(hits[next]);
        self.draw();
    }

    fn type_text(&mut self, text: &str) {
        if self.all_selected {
            self.query.clear();
            self.all_selected = false;
        }
        self.query.push_str(text);
        self.caret_on = true;
        self.search();
    }

    fn backspace(&mut self, word: bool) {
        if self.all_selected {
            self.query.clear();
            self.all_selected = false;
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
        self.search();
    }

    /// Where an icon for `hit` comes from: something the shell can name.
    fn icon_source(hit: &Hit) -> Option<String> {
        const SETTINGS_APP: &str = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        Some(match hit {
            Hit::Entry(e) if e.target == LIMANI_SETTINGS => {
                std::env::current_exe().ok()?.to_string_lossy().into_owned()
            }
            // Control Panel tasks have their own icons; Settings' pages share the app's.
            Hit::Entry(e) if e.kind == Kind::Setting && !e.target.starts_with("::") => {
                SETTINGS_APP.to_owned()
            }
            Hit::Entry(e) => e.target.clone(),
            Hit::Sum(_) => {
                r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_owned()
            }
            Hit::Web(_) => browser()?,
            Hit::Clip(_) => return None,
        })
    }

    fn icon(&mut self, hit: &Hit) -> Option<&Pixmap> {
        let source = Self::icon_source(hit)?;
        let side = self.px(ICON) as u32;
        self.icons
            .entry(source)
            .or_insert_with_key(|source| {
                let item = unsafe { SHCreateItemFromParsingName(&HSTRING::from(source), None) };
                item.ok().and_then(|item| crate::icons::load(&item, side))
            })
            .as_ref()
    }

    fn text(&mut self, text: &str, size: f32, bold: bool) -> Option<&(Pixmap, u32)> {
        let key = (text.to_owned(), (size * 10.0) as u32, bold);
        let max = self.px(WIDTH) as u32;
        self.texts
            .entry(key)
            .or_insert_with(|| text::render(text, &text::Style { size, bold }, max))
            .as_ref()
    }

    fn draw(&mut self) {
        if !self.visible {
            return;
        }
        let s = self.scale;
        let m = self.px(MARGIN);
        let width = self.px(WIDTH);
        let height = self.panel_height();
        let (sw, sh) = ((width + 2.0 * m) as u32, (height + 2.0 * m) as u32);
        if self.surface.as_ref().map(Surface::size) != Some((sw, sh)) {
            self.surface = Surface::new(sw, sh);
        }
        let Some(mut canvas) = Pixmap::new(sw, sh) else {
            return;
        };
        let id = Transform::identity();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let radius = 14.0 * s;

        // A soft shadow, then the panel: dark and slightly see-through, with a fine edge.
        for i in 0..10 {
            let grow = (10 - i) as f32 * 2.0 * s;
            if let Some(shape) = rounded_rect(
                m - grow,
                m - grow + 6.0 * s,
                width + 2.0 * grow,
                height + 2.0 * grow,
                radius + grow,
            ) {
                paint.set_color(Color::from_rgba8(0, 0, 0, 8));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
        }
        let Some(panel) = rounded_rect(m + 0.5, m + 0.5, width - 1.0, height - 1.0, radius) else {
            return;
        };
        paint.set_color(Color::from_rgba8(32, 32, 36, 253));
        canvas.fill_path(&panel, &paint, FillRule::Winding, id, None);
        paint.set_color(Color::from_rgba8(255, 255, 255, 46));
        let hairline = Stroke {
            width: 1.0,
            ..Stroke::default()
        };
        canvas.stroke_path(&panel, &paint, &hairline, id, None);

        // The magnifying glass.
        let field_mid = m + self.px(FIELD) / 2.0;
        let glass_x = m + 22.0 * s;
        let mut glass = PathBuilder::new();
        glass.push_circle(glass_x, field_mid - 1.5 * s, 7.0 * s);
        glass.move_to(glass_x + 5.0 * s, field_mid + 3.5 * s);
        glass.line_to(glass_x + 10.0 * s, field_mid + 8.5 * s);
        if let Some(glass) = glass.finish() {
            paint.set_color(Color::from_rgba8(255, 255, 255, 140));
            let stroke = Stroke {
                width: 2.0 * s,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            canvas.stroke_path(&glass, &paint, &stroke, id, None);
        }

        // The query, or the field's name while it's empty.
        let text_x = m + 46.0 * s;
        let room = width - 46.0 * s - 20.0 * s;
        let field_size = 22.0 * s;
        let (shown, opacity) = if self.query.is_empty() {
            let name = if self.clipboard {
                "Search Clipboard"
            } else {
                "Spotlight Search"
            };
            (name.to_owned(), 0.38)
        } else {
            (self.query.clone(), 1.0)
        };
        let all_selected = self.all_selected;
        let caret_on = self.caret_on;
        let empty = self.query.is_empty();
        let mut end = text_x;
        if let Some((glyphs, used)) = self.text(&shown, field_size, false).cloned() {
            let used = used as f32;
            // A long query scrolls left so its end, where typing goes, stays in view.
            let skip = (used - room).max(0.0);
            let visible = used.min(room);
            let top = (field_mid - glyphs.height() as f32 / 2.0).round();
            if all_selected {
                if let Some(mark) = tiny_skia::Rect::from_xywh(
                    text_x - 1.0 * s,
                    field_mid - 14.0 * s,
                    visible + 2.0 * s,
                    28.0 * s,
                ) {
                    paint.set_color(Color::from_rgba8(10, 98, 230, 150));
                    canvas.fill_rect(mark, &paint, id, None);
                }
            }
            let crop =
                IntRect::from_xywh(skip as i32, 0, (visible.max(1.0)) as u32, glyphs.height());
            if let Some(part) = crop.and_then(|r| glyphs.clone_rect(r)) {
                canvas.draw_pixmap(
                    text_x as i32,
                    top as i32,
                    part.as_ref(),
                    &PixmapPaint {
                        opacity,
                        ..PixmapPaint::default()
                    },
                    id,
                    None,
                );
            }
            if !empty {
                end = text_x + visible;
            }
        }
        if caret_on && !all_selected {
            if let Some(caret) = tiny_skia::Rect::from_xywh(
                end + 1.0 * s,
                field_mid - 12.0 * s,
                (1.5 * s).max(1.0),
                24.0 * s,
            ) {
                paint.set_color(Color::from_rgba8(10, 132, 255, 255));
                canvas.fill_rect(caret, &paint, id, None);
            }
        }

        if !self.lines.is_empty() {
            if let Some(rule) = tiny_skia::Rect::from_xywh(m, m + self.px(FIELD), width, 1.0) {
                paint.set_color(Color::from_rgba8(255, 255, 255, 30));
                canvas.fill_rect(rule, &paint, id, None);
            }
        }
        let layout = self.layout();
        let lines = self.lines.clone();
        for (i, line) in lines.iter().enumerate() {
            let (top, h) = layout[i];
            let top = m + top;
            let mid = top + h / 2.0;
            match line {
                Line::Heading(title) => {
                    if let Some((glyphs, _)) = self.text(title, 11.5 * s, true).cloned() {
                        canvas.draw_pixmap(
                            (m + 18.0 * s) as i32,
                            (mid - glyphs.height() as f32 / 2.0 + 2.0 * s).round() as i32,
                            glyphs.as_ref(),
                            &PixmapPaint {
                                opacity: 0.45,
                                ..PixmapPaint::default()
                            },
                            id,
                            None,
                        );
                    }
                }
                Line::Hit(hit) => {
                    let lit = self.selected == Some(i);
                    if lit {
                        if let Some(shape) =
                            rounded_rect(m + 8.0 * s, top, width - 16.0 * s, h, 7.0 * s)
                        {
                            paint.set_color(Color::from_rgba8(10, 98, 230, 255));
                            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
                        }
                    }
                    let icon_x = m + 18.0 * s;
                    let icon_side = self.px(ICON);
                    if let Some(icon) = self.icon(hit).cloned() {
                        let scale = icon_side / icon.width().max(1) as f32;
                        canvas.draw_pixmap(
                            0,
                            0,
                            icon.as_ref(),
                            &PixmapPaint {
                                quality: tiny_skia::FilterQuality::Bicubic,
                                ..PixmapPaint::default()
                            },
                            Transform::from_scale(scale, scale)
                                .post_translate(icon_x, (mid - icon_side / 2.0).round()),
                            None,
                        );
                    }
                    let (name, detail) = describe(hit);
                    let name_x = icon_x + icon_side + 10.0 * s;
                    let mut detail_room = width * 0.42;
                    if let Some((glyphs, used)) = self.text(&name, 14.0 * s, false).cloned() {
                        let room = (m + width - 20.0 * s - name_x)
                            - if detail.is_empty() {
                                0.0
                            } else {
                                detail_room.min(width * 0.42) + 12.0 * s
                            };
                        let room = room.max(40.0 * s);
                        let shown = (used as f32).min(room);
                        let crop = IntRect::from_xywh(0, 0, shown.max(1.0) as u32, glyphs.height());
                        if let Some(part) = crop.and_then(|r| glyphs.clone_rect(r)) {
                            canvas.draw_pixmap(
                                name_x as i32,
                                (mid - glyphs.height() as f32 / 2.0).round() as i32,
                                part.as_ref(),
                                &PixmapPaint::default(),
                                id,
                                None,
                            );
                        }
                        detail_room = (m + width - 20.0 * s) - (name_x + shown + 16.0 * s);
                    }
                    if !detail.is_empty() && detail_room > 30.0 * s {
                        if let Some((glyphs, used)) = self.text(&detail, 12.0 * s, false).cloned() {
                            // Long folder paths keep their end, the folder the file is in.
                            let used = used as f32;
                            let shown = used.min(detail_room);
                            let crop = IntRect::from_xywh(
                                (used - shown) as i32,
                                0,
                                shown.max(1.0) as u32,
                                glyphs.height(),
                            );
                            if let Some(part) = crop.and_then(|r| glyphs.clone_rect(r)) {
                                canvas.draw_pixmap(
                                    (m + width - 20.0 * s - shown) as i32,
                                    (mid - glyphs.height() as f32 / 2.0).round() as i32,
                                    part.as_ref(),
                                    &PixmapPaint {
                                        opacity: if lit { 0.8 } else { 0.5 },
                                        ..PixmapPaint::default()
                                    },
                                    id,
                                    None,
                                );
                            }
                        }
                    }
                }
            }
        }

        let origin = POINT {
            x: self.origin.x - m as i32,
            y: self.origin.y - m as i32,
        };
        if let Some(surface) = &self.surface {
            surface.present(self.hwnd, &canvas, origin);
        }
    }
}

/// A hit's name and the dimmed words beside it.
fn describe(hit: &Hit) -> (String, String) {
    match hit {
        Hit::Entry(e) => {
            let detail = match e.kind {
                Kind::File | Kind::Folder => e.detail.clone(),
                Kind::App => "Application".to_owned(),
                Kind::Setting => String::new(),
            };
            (e.name.clone(), detail)
        }
        Hit::Sum(answer) => (format!("= {answer}"), "Return to copy".to_owned()),
        Hit::Web(query) => (format!("Search the web for “{query}”"), String::new()),
        Hit::Clip(text) => {
            // The first line that says something, and how much more there is.
            let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            let lines = text.lines().count();
            let detail = if lines > 1 {
                format!("{lines} lines")
            } else {
                String::new()
            };
            (first.trim().chars().take(200).collect(), detail)
        }
    }
}

/// The default web browser's program, for the web search's icon.
fn browser() -> Option<String> {
    let mut buffer = [0u16; 520];
    let mut len = buffer.len() as u32;
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            w!("https"),
            w!("open"),
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
            &mut len,
        )
        .ok()
        .ok()?;
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end]))
}

/// Runs `target` as administrator through its own "Run as administrator" command, as Start
/// does, so an app from the Start menu works as well as a program file. Anything without
/// that command (a Store app, a document) just opens; declining the prompt does nothing.
fn run_as_admin(target: &str) {
    const ERROR_CANCELLED: i32 = 1223;
    let item =
        unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(target), None) };
    let Ok(id_list) = item.and_then(|item| unsafe { SHGetIDListFromObject(&item) }) else {
        shell_open(target);
        return;
    };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        nShow: SW_SHOWNORMAL.0,
        lpIDList: id_list as *mut _,
        ..Default::default()
    };
    let result = unsafe { ShellExecuteExW(&mut info) };
    unsafe { CoTaskMemFree(Some(id_list as *const _)) };
    if let Err(error) = result
        && error.code().0 & 0xFFFF != ERROR_CANCELLED
    {
        shell_open(target);
    }
}

fn shell_open(target: &str) {
    // Shell items without a file, as the Control Panel's tasks, open by their item.
    if target.starts_with("::") {
        if let Ok(item) =
            unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(target), None) }
        {
            if let Ok(id_list) = unsafe { SHGetIDListFromObject(&item) } {
                let mut info = SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_IDLIST,
                    nShow: SW_SHOWNORMAL.0,
                    lpIDList: id_list as *mut _,
                    ..Default::default()
                };
                unsafe {
                    let _ = ShellExecuteExW(&mut info);
                    CoTaskMemFree(Some(id_list as *const _));
                }
                return;
            }
        }
    }
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Percent-encodes `text` for a web address.
fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_owned(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Opens the marked line's hit; `reveal` shows a file or folder in File Explorer instead.
/// How a result opens, by the keys held while choosing it.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Open,
    /// Ctrl: a file or folder shows in File Explorer instead.
    Reveal,
    /// Ctrl+Shift, as in Start: an app or program runs as administrator.
    Admin,
}

/// Whether Ctrl+Shift runs a result as administrator; a switch in Settings.
static RUN_AS_ADMIN: AtomicBool = AtomicBool::new(true);

pub fn set_run_as_admin(on: bool) {
    RUN_AS_ADMIN.store(on, Ordering::Relaxed);
}

fn how_held() -> How {
    let held = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
    match (held(VK_CONTROL.0), held(VK_SHIFT.0)) {
        (true, true) if RUN_AS_ADMIN.load(Ordering::Relaxed) => How::Admin,
        (true, _) => How::Reveal,
        _ => How::Open,
    }
}

const MENU_OPEN: usize = 1;
const MENU_ADMIN: usize = 2;
const MENU_REVEAL: usize = 3;
const MENU_COPY_PATH: usize = 4;

/// A right-click on result line `line`: selects it and offers what can be done with it.
fn result_menu(line: usize) {
    let Some((entry, hwnd)) = with(|s| {
        let Some(Line::Hit(Hit::Entry(entry))) = s.lines.get(line) else {
            return None;
        };
        let entry = entry.clone();
        if s.selected != Some(line) {
            s.selected = Some(line);
            s.draw();
        }
        Some((entry, s.hwnd))
    })
    .flatten() else {
        return;
    };
    if entry.target == LIMANI_SETTINGS {
        return;
    }
    let is_path = matches!(entry.kind, Kind::File | Kind::Folder);
    let mut menu = crate::menu::Menu::new();
    menu.add(MENU_OPEN, "Open");
    if RUN_AS_ADMIN.load(Ordering::Relaxed) && matches!(entry.kind, Kind::App | Kind::File) {
        menu.add(MENU_ADMIN, "Run as administrator");
    }
    if is_path {
        menu.separator();
        menu.add(MENU_REVEAL, "Show in File Explorer");
        menu.add(MENU_COPY_PATH, "Copy Path");
    }
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    // Spotlight isn't borrowed while the menu is open.
    let chosen = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point,
            align: crate::menu::Align::Left,
            edge: crate::menu::Edge::Top,
        },
    );
    match chosen {
        MENU_OPEN => open_selected(How::Open),
        MENU_ADMIN => open_selected(How::Admin),
        MENU_REVEAL => open_selected(How::Reveal),
        MENU_COPY_PATH => {
            set_clipboard(hwnd, &entry.target);
            dismiss();
        }
        _ => {}
    }
}

fn open_selected(how: How) {
    let Some((hit, settings, hwnd)) = with(|s| {
        let hit = match s.selected.and_then(|i| s.lines.get(i)) {
            Some(Line::Hit(hit)) => Some(hit.clone()),
            _ => None,
        };
        (hit, s.host.settings, s.hwnd)
    }) else {
        return;
    };
    let Some(hit) = hit else { return };
    hide();
    match hit {
        Hit::Entry(entry) => {
            search::used(&entry.target);
            if entry.target == LIMANI_SETTINGS {
                settings();
            } else if how == How::Reveal && matches!(entry.kind, Kind::File | Kind::Folder) {
                crate::shell::show_in_explorer(&entry.target);
            } else if how == How::Admin && matches!(entry.kind, Kind::App | Kind::File) {
                run_as_admin(&entry.target);
            } else {
                shell_open(&entry.target);
            }
        }
        Hit::Sum(answer) => set_clipboard(hwnd, &answer),
        // Copied again, ready to paste where it's wanted, as macOS's clipboard history does.
        Hit::Clip(text) => set_clipboard(hwnd, &text),
        Hit::Web(query) => shell_open(&format!(
            "https://www.google.com/search?q={}",
            url_encode(&query)
        )),
    }
}

const CF_UNICODETEXT: u32 = 13;

fn set_clipboard(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                let _ = GlobalUnlock(memory);
                let _ = SetClipboardData(
                    CF_UNICODETEXT,
                    Some(windows::Win32::Foundation::HANDLE(memory.0)),
                );
            }
        }
        let _ = CloseClipboard();
    }
}

/// The clipboard's text, its first line only.
fn clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|data| {
            let memory = windows::Win32::Foundation::HGLOBAL(data.0);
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

unsafe extern "system" fn spotlight_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ACTIVATE => {
            // Clicking anywhere else, or switching apps, puts Spotlight away.
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                hide();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wparam.0 as u16 {
                // Ctrl+1 switches to Apps, as Cmd+1 does on macOS, taking what's typed along.
                0x31 if unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 => {
                    let carried = with(|s| {
                        let query = if s.all_selected {
                            String::new()
                        } else {
                            s.query.clone()
                        };
                        (query, s.previous)
                    });
                    hide();
                    if let Some((query, previous)) = carried {
                        crate::apps_view::open_with(&query, previous);
                    }
                }
                // Ctrl+4 switches to the clipboard history and back, as Cmd+4 on Tahoe.
                0x34 if unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 => {
                    if crate::clipboard::on() {
                        with(|s| {
                            s.clipboard = !s.clipboard;
                            s.all_selected = false;
                            s.search();
                        });
                    }
                }
                k if k == VK_DOWN.0 || (k == VK_TAB.0) => {
                    with(|s| s.move_selection(true));
                }
                k if k == VK_UP.0 => {
                    with(|s| s.move_selection(false));
                }
                k if k == VK_RETURN.0 => open_selected(how_held()),
                k if k == VK_ESCAPE.0 => {
                    // Esc clears the search first, then puts Spotlight away.
                    let cleared = with(|s| {
                        if s.query.is_empty() {
                            return false;
                        }
                        s.query.clear();
                        s.all_selected = false;
                        s.search();
                        true
                    });
                    if cleared == Some(false) {
                        dismiss();
                    }
                }
                _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let unit = wparam.0 as u16;
            match unit {
                // Backspace, and Ctrl+Backspace for a word.
                0x08 => {
                    with(|s| s.backspace(false));
                }
                0x7F => {
                    with(|s| s.backspace(true));
                }
                // Ctrl+A
                0x01 => {
                    with(|s| {
                        s.all_selected = !s.query.is_empty();
                        s.draw();
                    });
                }
                // Ctrl+V
                0x16 => {
                    if let Some(text) = clipboard_text(hwnd) {
                        with(|s| s.type_text(&text));
                    }
                }
                // Return, Esc and Tab are keys, above; other control characters do nothing.
                0..0x20 => {}
                0xD800..0xDC00 => {
                    with(|s| s.high_surrogate = Some(unit));
                }
                _ => {
                    let typed = with(|s| {
                        let units = match s.high_surrogate.take() {
                            Some(high) => vec![high, unit],
                            None => vec![unit],
                        };
                        String::from_utf16_lossy(&units)
                    });
                    if let Some(typed) = typed {
                        with(|s| s.type_text(&typed));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let open = with(|s| {
                let moved = s.last_mouse != (x, y);
                s.last_mouse = (x, y);
                let m = s.px(MARGIN);
                let line = s.line_at(y as f32 - m);
                let on_hit = line.filter(|&i| matches!(s.lines[i], Line::Hit(_)));
                if let Some(i) = on_hit {
                    if moved && s.selected != Some(i) {
                        s.selected = Some(i);
                        s.draw();
                    }
                }
                message == WM_LBUTTONUP && on_hit.is_some()
            });
            if open == Some(true) {
                open_selected(how_held());
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let line = with(|s| {
                let m = s.px(MARGIN);
                s.line_at(y as f32 - m)
                    .filter(|&i| matches!(s.lines[i], Line::Hit(_)))
            })
            .flatten();
            if let Some(line) = line {
                result_menu(line);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FOCUS_TIMER => {
            // If Start or Search was in front, the window it gives the front back to is the
            // one to return to.
            let front = unsafe { GetForegroundWindow() };
            with(|s| {
                if s.previous.is_none() {
                    s.previous = usable_previous(front, hwnd);
                }
            });
            crate::running::activate(hwnd);
            let got = unsafe { GetForegroundWindow() } == hwnd;
            let tries = with(|s| {
                s.focus_tries = s.focus_tries.saturating_sub(1);
                s.focus_tries
            })
            .unwrap_or(0);
            if got || tries == 0 {
                unsafe {
                    let _ = KillTimer(Some(hwnd), FOCUS_TIMER);
                }
            }
            // Without the keyboard Spotlight is no use, and nothing would put it away.
            if !got && tries == 0 {
                hide();
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CARET_TIMER => {
            with(|s| {
                s.caret_on = !s.caret_on;
                s.draw();
            });
            LRESULT(0)
        }
        WM_GATHERED => {
            with(|s| {
                if s.visible {
                    s.search();
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(spotlight_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniSpotlight"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_searches_are_encoded() {
        assert_eq!(url_encode("rust & c++"), "rust+%26+c%2B%2B");
        assert_eq!(url_encode("café"), "caf%C3%A9");
    }
}
