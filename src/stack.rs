//! A folder's stack in the Dock, drawn the way macOS draws Downloads: its newest files either
//! fan up from the icon in a gentle curve, each with its name beside it, or sit in a grid on a
//! dark panel with previews of what they hold. `show` runs until a file is chosen or the stack
//! is put away (a click elsewhere, Esc, or another app coming to the front).

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Once;

use tiny_skia::{Color, FillRule, Paint, Pixmap, PixmapPaint, Stroke, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST,
    IDC_ARROW, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos, TranslateMessage, WA_INACTIVE, WM_ACTIVATE,
    WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, w};

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// How a stack opens, as macOS's "View content as".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Fan,
    Grid,
    List,
}

impl View {
    pub const ALL: [View; 3] = [View::Fan, View::Grid, View::List];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            View::Fan => "fan",
            View::Grid => "grid",
            View::List => "list",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            View::Fan => "Fan",
            View::Grid => "Grid",
            View::List => "List",
        }
    }

    pub fn from_key(key: &str) -> Option<View> {
        View::ALL.into_iter().find(|v| v.key() == key)
    }

    /// How many files the view shows.
    pub fn most(self) -> usize {
        match self {
            View::Fan => 10,
            View::Grid => 20,
            View::List => 12,
        }
    }
}

/// What was chosen in a stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// The file at this place in the list given.
    File(usize),
    /// The folder itself, to open in File Explorer.
    Folder,
}

/// Something the pointer can land on.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    File(usize),
    Folder,
}

struct Entry {
    name: String,
    picture: Option<Pixmap>,
}

struct State {
    hwnd: HWND,
    view: View,
    title: String,
    entries: Vec<Entry>,
    scale: f32,
    surface: Option<Surface>,
    /// The window's top-left corner on the screen, and its size.
    position: POINT,
    size: (i32, i32),
    /// Where each target sits in the window.
    targets: Vec<(Target, RECT)>,
    hovered: Option<Target>,
    answer: Option<Option<Choice>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Fan: the files' pictures, and the room between them.
const FAN_ICON: f32 = 48.0;
const FAN_ROW: f32 = 56.0;
/// Fan: how far right the top of the fan leans.
const FAN_LEAN: f32 = 44.0;
const FAN_LABEL: f32 = 240.0;
/// Grid: each cell, its picture, and how many to a row.
const CELL_W: f32 = 92.0;
const CELL_H: f32 = 98.0;
const GRID_ICON: f32 = 60.0;
const COLUMNS: usize = 5;
/// Room around what's drawn for its shadow.
const MARGIN: f32 = 20.0;

/// Shows the stack of `files` in `view`, rising from the dock icon whose top centre is at
/// `anchor`, and returns what was chosen. `title` names the folder.
pub fn show(files: &[PathBuf], title: &str, view: View, anchor: POINT) -> Option<Choice> {
    if STATE.with_borrow(|s| s.is_some()) {
        return None;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let picture_size = match view {
        View::Grid => GRID_ICON,
        _ => FAN_ICON,
    } * scale;
    let entries: Vec<Entry> = files
        .iter()
        .take(view.most())
        .map(|path| Entry {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            picture: picture(path, picture_size.round() as u32),
        })
        .collect();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniStack"),
            w!("Limani"),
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
    }
    .ok()?;
    let mut state = State {
        hwnd,
        view,
        title: title.to_owned(),
        entries,
        scale,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        targets: Vec::new(),
        hovered: None,
        answer: None,
    };
    state.lay_out(anchor);
    state.surface = Surface::new(state.size.0 as u32, state.size.1 as u32);
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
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
        let _ = SetForegroundWindow(hwnd);
        // Every click comes here, so one outside the stack puts it away.
        SetCapture(hwnd);
    }
    let answer = loop {
        if let Some(answer) = STATE.with_borrow(|s| s.as_ref().and_then(|s| s.answer)) {
            break answer;
        }
        let mut msg = MSG::default();
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            // Leave the quit for the app's own loop.
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            break None;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };
    // Take the state away first: destroying the window sends it messages.
    STATE.with_borrow_mut(|s| *s = None);
    unsafe {
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    answer
}

/// A file's preview, or its icon.
fn picture(path: &std::path::Path, size: u32) -> Option<Pixmap> {
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    crate::icons::thumbnail(&item, size)
}

/// The work area of the screen around `point`.
fn work_area(point: POINT) -> RECT {
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcMonitor
    }
}

fn rect(left: f32, top: f32, width: f32, height: f32) -> RECT {
    RECT {
        left: left.round() as i32,
        top: top.round() as i32,
        right: (left + width).round() as i32,
        bottom: (top + height).round() as i32,
    }
}

impl State {
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    fn name_style(&self) -> text::Style {
        text::Style {
            size: 12.0 * self.scale,
            bold: false,
        }
    }

    /// Works out where everything goes and where the window sits, for a stack rising from
    /// `anchor`.
    fn lay_out(&mut self, anchor: POINT) {
        let screen = work_area(anchor);
        let m = self.px(MARGIN);
        self.targets.clear();
        match self.view {
            View::Fan | View::List => {
                // Newest at the bottom, nearest the Dock; "Open in File Explorer" on top.
                let rows = self.entries.len() + 1;
                let (row, icon, lean, label) = (
                    self.px(FAN_ROW),
                    self.px(FAN_ICON),
                    self.px(FAN_LEAN),
                    self.px(FAN_LABEL),
                );
                let width = m + label + self.px(10.0) + icon + lean + m;
                let height = m + rows as f32 * row + m;
                // The pictures' column starts over the dock icon and leans right going up.
                let column = m + label + self.px(10.0);
                let left = anchor.x as f32 - column - icon / 2.0;
                let top = anchor.y as f32 - self.px(6.0) - height + m;
                for i in 0..rows {
                    let rise = i as f32 / rows.max(2) as f32;
                    let x = column + lean * rise * rise;
                    let y = height - m - (i + 1) as f32 * row + (row - icon) / 2.0;
                    let target = if i == rows - 1 {
                        Target::Folder
                    } else {
                        Target::File(i)
                    };
                    // The label and the picture both count, as one.
                    self.targets.push((
                        target,
                        rect(
                            x - label - self.px(10.0),
                            y,
                            label + self.px(10.0) + icon,
                            icon,
                        ),
                    ));
                }
                self.size = (width.round() as i32, height.round() as i32);
                self.position = POINT {
                    x: (left.round() as i32)
                        .clamp(screen.left, (screen.right - self.size.0).max(screen.left)),
                    y: (top.round() as i32).max(screen.top),
                };
            }
            View::Grid => {
                let count = self.entries.len();
                let columns = count.clamp(1, COLUMNS);
                let rows = count.div_ceil(COLUMNS).max(1);
                let (cell_w, cell_h) = (self.px(CELL_W), self.px(CELL_H));
                let (header, footer, pad) = (self.px(40.0), self.px(40.0), self.px(14.0));
                let panel_w = (pad * 2.0 + columns as f32 * cell_w).max(self.px(300.0));
                let panel_h = header + rows as f32 * cell_h + footer;
                let grid_left = m + (panel_w - columns as f32 * cell_w) / 2.0;
                for i in 0..count {
                    let (column, row) = (i % COLUMNS, i / COLUMNS);
                    self.targets.push((
                        Target::File(i),
                        rect(
                            grid_left + column as f32 * cell_w,
                            m + header + row as f32 * cell_h,
                            cell_w,
                            cell_h,
                        ),
                    ));
                }
                let footer_top = m + header + rows as f32 * cell_h;
                self.targets.push((
                    Target::Folder,
                    rect(
                        m + pad,
                        footer_top + self.px(6.0),
                        panel_w - 2.0 * pad,
                        self.px(28.0),
                    ),
                ));
                self.size = (
                    (panel_w + 2.0 * m).round() as i32,
                    (panel_h + 2.0 * m).round() as i32,
                );
                let left = anchor.x - self.size.0 / 2;
                self.position = POINT {
                    x: left.clamp(screen.left, (screen.right - self.size.0).max(screen.left)),
                    y: (anchor.y - self.px(6.0).round() as i32 - self.size.1 + m.round() as i32)
                        .max(screen.top),
                };
            }
        }
    }

    fn target_at(&self, x: i32, y: i32) -> Option<Target> {
        self.targets
            .iter()
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(t, _)| *t)
    }

    fn draw(&self) {
        let Some(surface) = &self.surface else { return };
        if let Some(canvas) = self.render() {
            surface.present(self.hwnd, &canvas, self.position);
        }
    }

    /// The stack as it looks now, the size of the window.
    fn render(&self) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(self.size.0 as u32, self.size.1 as u32)?;
        match self.view {
            View::Grid => self.draw_grid(&mut canvas),
            _ => self.draw_fan(&mut canvas),
        }
        Some(canvas)
    }

    fn draw_fan(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let style = self.name_style();
        let label_width = self.px(FAN_LABEL);
        for &(target, area) in &self.targets {
            let lit = self.hovered == Some(target);
            let icon = self.px(FAN_ICON);
            let picture_left = area.right as f32 - icon;
            let mid = (area.top + area.bottom) as f32 / 2.0;
            // The name in a dark pill, right-aligned against the picture.
            let name = match target {
                Target::File(i) => self.entries[i].name.as_str(),
                Target::Folder => "Open in File Explorer",
            };
            if let Some((text, used)) =
                text::render(name, &style, (label_width - self.px(20.0)) as u32)
            {
                let pill_w = used as f32 + self.px(20.0);
                let pill_h = self.px(22.0);
                let pill_left = picture_left - self.px(10.0) - pill_w;
                let colour = if lit {
                    Color::from_rgba8(10, 132, 255, 240)
                } else {
                    Color::from_rgba8(30, 30, 34, 225)
                };
                fill(
                    canvas,
                    pill_left,
                    mid - pill_h / 2.0,
                    pill_w,
                    pill_h,
                    pill_h / 2.0,
                    colour,
                );
                blit(
                    canvas,
                    &text,
                    pill_left + self.px(10.0),
                    mid - text.height() as f32 / 2.0,
                    1.0,
                );
            }
            match target {
                Target::File(i) => {
                    if let Some(picture) = &self.entries[i].picture {
                        let (w, h) = (picture.width() as f32, picture.height() as f32);
                        blit(
                            canvas,
                            picture,
                            picture_left + (icon - w) / 2.0,
                            area.top as f32 + (icon - h) / 2.0,
                            if lit { 1.0 } else { 0.97 },
                        );
                    }
                }
                Target::Folder => {
                    // A round button with an arrow, as macOS's "Open in Finder".
                    let r = icon * 0.36;
                    let cx = picture_left + icon / 2.0;
                    let colour = if lit {
                        Color::from_rgba8(10, 132, 255, 240)
                    } else {
                        Color::from_rgba8(30, 30, 34, 225)
                    };
                    fill(canvas, cx - r, mid - r, 2.0 * r, 2.0 * r, r, colour);
                    arrow(canvas, cx, mid, 7.0 * s);
                }
            }
        }
    }

    fn draw_grid(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let m = self.px(MARGIN);
        let (w, h) = (self.size.0 as f32 - 2.0 * m, self.size.1 as f32 - 2.0 * m);
        // A soft shadow, then the panel.
        for i in 0..8 {
            let grow = (8 - i) as f32 * 1.5 * s;
            fill(
                canvas,
                m - grow,
                m - grow + 4.0 * s,
                w + 2.0 * grow,
                h + 2.0 * grow,
                14.0 * s + grow,
                Color::from_rgba8(0, 0, 0, 9),
            );
        }
        fill(
            canvas,
            m,
            m,
            w,
            h,
            14.0 * s,
            Color::from_rgba8(36, 36, 40, 240),
        );
        if let Some(panel) = rounded_rect(m + 0.5, m + 0.5, w - 1.0, h - 1.0, 14.0 * s) {
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(Color::from_rgba8(255, 255, 255, 40));
            canvas.stroke_path(
                &panel,
                &paint,
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
        let title = text::Style {
            size: 14.0 * s,
            bold: true,
        };
        if let Some((text, used)) = text::render(&self.title, &title, (w - 40.0 * s) as u32) {
            blit(
                canvas,
                &text,
                m + (w - used as f32) / 2.0,
                m + 12.0 * s,
                1.0,
            );
        }
        let style = self.name_style();
        let icon = self.px(GRID_ICON);
        for &(target, area) in &self.targets {
            let lit = self.hovered == Some(target);
            let (left, top) = (area.left as f32, area.top as f32);
            let cell_w = (area.right - area.left) as f32;
            match target {
                Target::File(i) => {
                    if lit {
                        fill(
                            canvas,
                            left + 4.0 * s,
                            top,
                            cell_w - 8.0 * s,
                            (area.bottom - area.top) as f32 - 4.0 * s,
                            8.0 * s,
                            Color::from_rgba8(255, 255, 255, 34),
                        );
                    }
                    let entry = &self.entries[i];
                    if let Some(picture) = &entry.picture {
                        let (pw, ph) = (picture.width() as f32, picture.height() as f32);
                        blit(
                            canvas,
                            picture,
                            left + (cell_w - pw) / 2.0,
                            top + 6.0 * s + (icon - ph) / 2.0,
                            1.0,
                        );
                    }
                    let room = (cell_w - 10.0 * s) as u32;
                    if let Some((text, used)) = text::render(&entry.name, &style, room) {
                        blit(
                            canvas,
                            &text,
                            left + (cell_w - used as f32) / 2.0,
                            top + 12.0 * s + icon,
                            1.0,
                        );
                    }
                }
                Target::Folder => {
                    let colour = if lit {
                        Color::from_rgba8(255, 255, 255, 46)
                    } else {
                        Color::from_rgba8(255, 255, 255, 22)
                    };
                    let height = (area.bottom - area.top) as f32;
                    fill(canvas, left, top, cell_w, height, 7.0 * s, colour);
                    if let Some((text, used)) =
                        text::render("Open in File Explorer", &style, cell_w as u32)
                    {
                        blit(
                            canvas,
                            &text,
                            left + (cell_w - used as f32) / 2.0,
                            top + (height - text.height() as f32) / 2.0,
                            1.0,
                        );
                    }
                }
            }
        }
    }
}

fn fill(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, colour: Color) {
    if let Some(shape) = rounded_rect(x, y, w, h, r) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(colour);
        canvas.fill_path(
            &shape,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn blit(canvas: &mut Pixmap, image: &Pixmap, x: f32, y: f32, opacity: f32) {
    canvas.draw_pixmap(
        x.round() as i32,
        y.round() as i32,
        image.as_ref(),
        &PixmapPaint {
            opacity,
            ..PixmapPaint::default()
        },
        Transform::identity(),
        None,
    );
}

/// An arrow pointing up and right, for opening the folder.
fn arrow(canvas: &mut Pixmap, cx: f32, cy: f32, size: f32) {
    let mut path = tiny_skia::PathBuilder::new();
    path.move_to(cx - size * 0.6, cy + size * 0.6);
    path.line_to(cx + size * 0.6, cy - size * 0.6);
    path.move_to(cx - size * 0.2, cy - size * 0.6);
    path.line_to(cx + size * 0.6, cy - size * 0.6);
    path.line_to(cx + size * 0.6, cy + size * 0.2);
    let Some(path) = path.finish() else { return };
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(Color::WHITE);
    canvas.stroke_path(
        &path,
        &paint,
        &Stroke {
            width: size * 0.28,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
}

/// Runs `f` on the stack's state, if it's showing; never while it's already borrowed.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn stack_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || {
        (
            (lparam.0 & 0xFFFF) as i16 as i32,
            ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    match message {
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                let hovered = s.target_at(x, y);
                if hovered != s.hovered {
                    s.hovered = hovered;
                    s.draw();
                }
            });
            LRESULT(0)
        }
        // A press outside puts the stack away straight off; on a file, the release opens it.
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = point();
            with(|s| {
                if s.target_at(x, y).is_none() {
                    s.answer = Some(None);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if let Some(target) = s.target_at(x, y) {
                    s.answer = Some(Some(match target {
                        Target::File(i) => Choice::File(i),
                        Target::Folder => Choice::Folder,
                    }));
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            with(|s| s.answer = Some(None));
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            with(|s| s.answer = Some(None));
            LRESULT(0)
        }
        // Something else took the mouse (a menu, a switch of apps): put the stack away.
        WM_CAPTURECHANGED if lparam.0 as isize != hwnd.0 as isize => {
            with(|s| s.answer = Some(None));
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
            lpfnWndProc: Some(stack_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniStack"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the Downloads folder as a fan and as a grid, on a plain backdrop, for a look.
    #[test]
    #[ignore = "reads this PC's Downloads and writes stack-*.png"]
    fn preview_downloads() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        let folder = std::env::var("USERPROFILE").unwrap() + "\\Downloads";
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let files: Vec<PathBuf> = files.into_iter().map(|(_, p)| p).collect();
        for view in [View::Fan, View::Grid] {
            let scale = 1.0;
            let size = match view {
                View::Grid => GRID_ICON,
                _ => FAN_ICON,
            };
            let mut state = State {
                hwnd: HWND::default(),
                view,
                title: "Downloads".into(),
                entries: files
                    .iter()
                    .take(view.most())
                    .map(|path| Entry {
                        name: path.file_name().unwrap().to_string_lossy().into_owned(),
                        picture: picture(path, size as u32),
                    })
                    .collect(),
                scale,
                surface: None,
                position: POINT::default(),
                size: (0, 0),
                targets: Vec::new(),
                hovered: Some(Target::File(1)),
                answer: None,
            };
            state.lay_out(POINT { x: 960, y: 1020 });
            let stack = state.render().unwrap();
            let mut sheet = Pixmap::new(stack.width(), stack.height()).unwrap();
            sheet.fill(Color::from_rgba8(150, 156, 160, 255));
            blit(&mut sheet, &stack, 0.0, 0.0, 1.0);
            sheet.save_png(format!("stack-{}.png", view.key())).unwrap();
        }
    }

    #[test]
    fn every_view_reads_back_from_its_key() {
        for view in View::ALL {
            assert_eq!(View::from_key(view.key()), Some(view));
        }
        assert_eq!(View::from_key("automatic"), None);
    }
}
