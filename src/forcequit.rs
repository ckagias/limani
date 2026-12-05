//! The Force Quit window, as macOS's Force Quit Applications (Cmd+Option+Esc): every running
//! app with its icon, "(Not Responding)" beside any that hangs, and a Force Quit button that
//! asks first and then ends the chosen app. Opened from the system menu or Ctrl+Alt+Esc;
//! closed with Esc or by clicking elsewhere. The list is read again every second.

use std::cell::RefCell;
use std::sync::Once;

use tiny_skia::{Color, FillRule, Paint, Pixmap, PixmapPaint, Stroke, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetForegroundWindow, GetMessageW, HWND_TOPMOST, IDC_ARROW, IsHungAppWindow, KillTimer,
    LoadCursorW, MSG, PostQuitMessage, RegisterClassExW, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetTimer, SetWindowPos, TranslateMessage, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::switcher::Entry;
use crate::text;

/// Panel width, in points.
const WIDTH: f32 = 360.0;
/// Room around the panel for its shadow, in points.
const MARGIN: f32 = 24.0;
const ROW: f32 = 26.0;
/// Rows the list shows at once; more scroll.
const ROWS: usize = 10;
const BUTTON_HEIGHT: f32 = 28.0;
const BUTTON_WIDTH: f32 = 110.0;
const REFRESH_TIMER: usize = 1;
const REFRESH_MS: u32 = 1000;

const TITLE: &str = "Force Quit Applications";
const MESSAGE: &str =
    "If an app doesn't respond for a while, select its name and click Force Quit.";
const HINT: &str = "Ctrl+Alt+Esc opens this window.";

struct State {
    hwnd: HWND,
    scale: f32,
    surface: Option<Surface>,
    position: POINT,
    apps: Vec<Entry>,
    /// Whether each app's front window has stopped answering.
    hung: Vec<bool>,
    selected: usize,
    /// The first row shown, when the list is longer than the box.
    top: usize,
    button_hovered: bool,
    button_pressed: bool,
    /// Asking before force quitting: losing the front to that question doesn't close it.
    asking: bool,
    /// Force Quit was chosen for this app.
    quit: Option<usize>,
    done: bool,
    /// Gives the running apps again.
    gather: fn() -> Vec<Entry>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows the window until it's closed, keeping the rest of the app running meanwhile.
/// `gather` gives the running apps; nothing may be borrowed while it runs. If the window is
/// open already, it comes to the front instead.
pub fn show(gather: fn() -> Vec<Entry>) {
    if let Some(hwnd) = STATE.with_borrow(|s| s.as_ref().map(|s| s.hwnd)) {
        crate::running::activate(hwnd);
        return;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniForceQuit"),
            w!("Force Quit Applications"),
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
    }) else {
        return;
    };
    let mut state = State {
        hwnd,
        scale,
        surface: None,
        position: POINT::default(),
        apps: Vec::new(),
        hung: Vec::new(),
        selected: 0,
        top: 0,
        button_hovered: false,
        button_pressed: false,
        asking: false,
        quit: None,
        done: false,
        gather,
    };
    state.take(gather());
    let (width, height) = state.size();
    let margin = state.px(MARGIN);
    state.surface = Surface::new((width + 2 * margin) as u32, (height + 2 * margin) as u32);
    let screen = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    };
    state.position = POINT {
        x: (screen.left + screen.right) / 2 - width / 2 - margin,
        y: screen.top + (screen.bottom - screen.top) / 5 - margin,
    };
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
        crate::running::activate(hwnd);
        let _ = SetFocus(Some(hwnd));
        SetTimer(Some(hwnd), REFRESH_TIMER, REFRESH_MS, None);
    }
    loop {
        if let Some(index) = with(|s| s.quit.take()).flatten() {
            confirm_and_quit(index);
            continue;
        }
        if STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done)) {
            break;
        }
        let mut msg = MSG::default();
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            // Leave the quit for the app's own loop.
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // Take the state away first: destroying the window sends it messages.
    STATE.with_borrow_mut(|s| *s = None);
    unsafe {
        let _ = KillTimer(Some(hwnd), REFRESH_TIMER);
        let _ = DestroyWindow(hwnd);
    }
}

/// Asks, as macOS does, before ending app `index`; then ends it and reads the list again.
fn confirm_and_quit(index: usize) {
    let Some((name, icon, windows, hwnd)) = with(|s| {
        let app = s.apps.get(index)?;
        s.asking = true;
        Some((
            app.name.clone(),
            app.icon.clone(),
            app.windows.clone(),
            s.hwnd,
        ))
    })
    .flatten() else {
        return;
    };
    let yes = crate::alert::ask(crate::alert::Alert {
        title: format!("Do you want to force “{name}” to quit?"),
        message: |_| "You will lose any unsaved changes.".to_owned(),
        confirm: "Force Quit",
        countdown: None,
        icon,
    });
    if yes {
        crate::running::force_quit(&windows);
    }
    let gather = with(|s| {
        s.asking = false;
        s.gather
    });
    if let Some(gather) = gather {
        let apps = gather();
        with(|s| {
            s.take(apps);
            s.draw();
        });
    }
    crate::running::activate(hwnd);
}

impl State {
    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    /// Takes a fresh list of apps, keeping the same app selected if it's still there.
    fn take(&mut self, apps: Vec<Entry>) {
        let chosen = self.apps.get(self.selected).map(|a| a.name.clone());
        self.hung = apps
            .iter()
            .map(|app| {
                app.windows
                    .first()
                    .is_some_and(|&w| unsafe { IsHungAppWindow(w) }.as_bool())
            })
            .collect();
        self.apps = apps;
        if let Some(name) = chosen
            && let Some(at) = self.apps.iter().position(|a| a.name == name)
        {
            self.selected = at;
        }
        self.selected = self.selected.min(self.apps.len().saturating_sub(1));
        self.show_selected();
    }

    /// Scrolls the list so the selected row shows.
    fn show_selected(&mut self) {
        if self.selected < self.top {
            self.top = self.selected;
        } else if self.selected >= self.top + ROWS {
            self.top = self.selected + 1 - ROWS;
        }
        self.top = self.top.min(self.apps.len().saturating_sub(ROWS));
    }

    fn title_style(&self) -> text::Style {
        text::Style {
            size: 13.0 * self.scale,
            bold: true,
        }
    }

    fn small_style(&self) -> text::Style {
        text::Style {
            size: 11.5 * self.scale,
            bold: false,
        }
    }

    fn row_style(&self) -> text::Style {
        text::Style {
            size: 12.5 * self.scale,
            bold: false,
        }
    }

    fn text_width(&self) -> u32 {
        self.px(WIDTH - 40.0) as u32
    }

    fn line_height(style: &text::Style) -> i32 {
        (style.size * 1.45).ceil() as i32
    }

    fn message_lines(&self) -> Vec<String> {
        crate::alert::wrap(MESSAGE, &self.small_style(), self.text_width())
    }

    /// The list box, from the panel's top left: left, top, width, height.
    fn list_box(&self) -> (i32, i32, i32, i32) {
        let top = self.px(18.0)
            + Self::line_height(&self.title_style())
            + self.px(4.0)
            + self.message_lines().len() as i32 * Self::line_height(&self.small_style())
            + self.px(12.0);
        (
            self.px(20.0),
            top,
            self.px(WIDTH - 40.0),
            self.px(ROW * ROWS as f32 + 8.0),
        )
    }

    /// The button, from the panel's top left: left, top, width, height.
    fn button(&self) -> (i32, i32, i32, i32) {
        let (_, top, _, height) = self.list_box();
        (
            self.px(WIDTH - 20.0 - BUTTON_WIDTH),
            top + height + self.px(14.0),
            self.px(BUTTON_WIDTH),
            self.px(BUTTON_HEIGHT),
        )
    }

    /// Panel size in pixels.
    fn size(&self) -> (i32, i32) {
        let (_, top, _, height) = self.button();
        (self.px(WIDTH), top + height + self.px(18.0))
    }

    /// The list row at a point in the window.
    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let margin = self.px(MARGIN);
        let (left, top, width, height) = self.list_box();
        let (x, y) = (x - margin - left, y - margin - top - self.px(4.0));
        if x < 0 || x >= width || y < 0 || y >= height - self.px(8.0) {
            return None;
        }
        let row = self.top + (y / self.px(ROW)) as usize;
        (row < self.apps.len()).then_some(row)
    }

    fn on_button(&self, x: i32, y: i32) -> bool {
        let margin = self.px(MARGIN);
        let (left, top, width, height) = self.button();
        let (x, y) = (x - margin, y - margin);
        x >= left && x < left + width && y >= top && y < top + height && !self.apps.is_empty()
    }

    fn draw(&self) {
        let Some(surface) = &self.surface else { return };
        let (sw, sh) = surface.size();
        if let Some(canvas) = self.paint(sw, sh) {
            surface.present(self.hwnd, &canvas, self.position);
        }
    }

    /// The window's picture, `sw` by `sh` pixels with the shadow's margin around the panel.
    fn paint(&self, sw: u32, sh: u32) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(sw, sh)?;
        let s = self.scale;
        let m = self.px(MARGIN) as f32;
        let (width, height) = self.size();
        let (width, height) = (width as f32, height as f32);
        let id = Transform::identity();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };

        for i in 0..10 {
            let grow = (10 - i) as f32 * 2.0 * s;
            if let Some(shape) = rounded_rect(
                m - grow,
                m - grow + 6.0 * s,
                width + 2.0 * grow,
                height + 2.0 * grow,
                12.0 * s + grow,
            ) {
                paint.set_color(Color::from_rgba8(0, 0, 0, 10));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
        }
        let panel = rounded_rect(m + 0.5, m + 0.5, width - 1.0, height - 1.0, 12.0 * s)?;
        paint.set_color(Color::from_rgba8(40, 40, 44, 245));
        canvas.fill_path(&panel, &paint, FillRule::Winding, id, None);
        paint.set_color(Color::from_rgba8(255, 255, 255, 40));
        let hairline = Stroke {
            width: 1.0,
            ..Stroke::default()
        };
        canvas.stroke_path(&panel, &paint, &hairline, id, None);

        let put = |canvas: &mut Pixmap, text: &Pixmap, x: f32, y: f32, opacity: f32| {
            canvas.draw_pixmap(
                x.round() as i32,
                y.round() as i32,
                text.as_ref(),
                &PixmapPaint {
                    opacity,
                    ..PixmapPaint::default()
                },
                id,
                None,
            );
        };

        // The title, then what to do, centred.
        let mut y = m + 18.0 * s;
        if let Some((text, used)) = text::render(TITLE, &self.title_style(), self.text_width()) {
            put(&mut canvas, &text, m + (width - used as f32) / 2.0, y, 1.0);
        }
        y += (Self::line_height(&self.title_style()) + self.px(4.0)) as f32;
        for line in self.message_lines() {
            if let Some((text, used)) = text::render(&line, &self.small_style(), self.text_width())
            {
                put(&mut canvas, &text, m + (width - used as f32) / 2.0, y, 0.75);
            }
            y += Self::line_height(&self.small_style()) as f32;
        }

        // The list: a darker box, one row per app, the chosen one in blue.
        let (left, top, list_width, list_height) = self.list_box();
        let (lx, ly) = (m + left as f32, m + top as f32);
        if let Some(shape) = rounded_rect(lx, ly, list_width as f32, list_height as f32, 6.0 * s) {
            paint.set_color(Color::from_rgba8(0, 0, 0, 70));
            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            paint.set_color(Color::from_rgba8(255, 255, 255, 24));
            canvas.stroke_path(&shape, &paint, &hairline, id, None);
        }
        let row_h = ROW * s;
        let icon = 18.0 * s;
        for (shown, i) in (self.top..self.apps.len()).take(ROWS).enumerate() {
            let app = &self.apps[i];
            let ry = ly + 4.0 * s + shown as f32 * row_h;
            if i == self.selected
                && let Some(shape) = rounded_rect(
                    lx + 4.0 * s,
                    ry,
                    list_width as f32 - 8.0 * s,
                    row_h,
                    5.0 * s,
                )
            {
                paint.set_color(Color::from_rgba8(10, 132, 255, 255));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
            if let Some(pixmap) = &app.icon {
                let scale = icon / pixmap.width().max(pixmap.height()).max(1) as f32;
                canvas.draw_pixmap(
                    0,
                    0,
                    pixmap.as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bicubic,
                        ..PixmapPaint::default()
                    },
                    Transform::from_scale(scale, scale)
                        .post_translate(lx + 12.0 * s, ry + (row_h - icon) / 2.0),
                    None,
                );
            }
            let name = if self.hung.get(i).copied().unwrap_or(false) {
                format!("{} (Not Responding)", app.name)
            } else {
                app.name.clone()
            };
            let room = (list_width as f32 - 50.0 * s) as u32;
            if let Some((text, _)) = text::render(&name, &self.row_style(), room) {
                let ty = ry + (row_h - text.height() as f32) / 2.0;
                put(&mut canvas, &text, lx + 38.0 * s, ty, 1.0);
            }
        }
        if self.apps.is_empty()
            && let Some((text, used)) =
                text::render("No apps are open.", &self.small_style(), self.text_width())
        {
            let ty = ly + (list_height as f32 - text.height() as f32) / 2.0;
            put(
                &mut canvas,
                &text,
                lx + (list_width as f32 - used as f32) / 2.0,
                ty,
                0.6,
            );
        }

        // How to open it again, then the button.
        let (bx, by, bw, bh) = self.button();
        let (bx, by) = (m + bx as f32, m + by as f32);
        let hint_room = (bx - lx - 8.0 * s) as u32;
        if let Some((text, _)) = text::render(HINT, &self.small_style(), hint_room) {
            let ty = by + (bh as f32 - text.height() as f32) / 2.0;
            put(&mut canvas, &text, lx, ty, 0.5);
        }
        let enabled = !self.apps.is_empty();
        let (r, g, b, a) = match (enabled, self.button_pressed, self.button_hovered) {
            (false, _, _) => (255, 255, 255, 30),
            (true, true, _) => (0, 100, 210, 255),
            (true, _, true) => (40, 150, 255, 255),
            _ => (10, 132, 255, 255),
        };
        if let Some(shape) = rounded_rect(bx, by, bw as f32, bh as f32, 7.0 * s) {
            paint.set_color(Color::from_rgba8(r, g, b, a));
            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
        }
        let label = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        if let Some((text, used)) = text::render("Force Quit", &label, bw as u32) {
            let tx = bx + (bw as f32 - used as f32) / 2.0;
            let ty = by + (bh as f32 - text.height() as f32) / 2.0;
            put(&mut canvas, &text, tx, ty, if enabled { 1.0 } else { 0.4 });
        }
        Some(canvas)
    }
}

/// Runs `f` on the window's state, if it's showing; never while it's already borrowed.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn force_quit_proc(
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
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            with(|s| {
                if key == VK_ESCAPE.0 {
                    s.done = true;
                } else if key == VK_RETURN.0 && !s.apps.is_empty() {
                    s.quit = Some(s.selected);
                } else if key == VK_DOWN.0 && s.selected + 1 < s.apps.len() {
                    s.selected += 1;
                    s.show_selected();
                    s.draw();
                } else if key == VK_UP.0 && s.selected > 0 {
                    s.selected -= 1;
                    s.show_selected();
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                let hovered = s.on_button(x, y);
                if hovered != s.button_hovered {
                    s.button_hovered = hovered;
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let notches = (wparam.0 >> 16) as i16 as i32 / 120;
            with(|s| {
                let most = s.apps.len().saturating_sub(ROWS) as i32;
                s.top = (s.top as i32 - notches).clamp(0, most) as usize;
                s.draw();
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = point();
            let double = message == WM_LBUTTONDBLCLK;
            let capture = with(|s| {
                if let Some(row) = s.row_at(x, y) {
                    s.selected = row;
                    if double {
                        s.quit = Some(row);
                    }
                    s.draw();
                    return false;
                }
                s.button_pressed = s.on_button(x, y);
                s.draw();
                s.button_pressed
            });
            if capture == Some(true) {
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if std::mem::take(&mut s.button_pressed) && s.on_button(x, y) {
                    s.quit = Some(s.selected);
                }
                s.draw();
            });
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == REFRESH_TIMER => {
            // Read outside the borrow: gathering asks the dock, which may draw.
            if let Some(gather) = with(|s| (!s.asking).then_some(s.gather)).flatten() {
                let apps = gather();
                with(|s| {
                    s.take(apps);
                    s.draw();
                });
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            // Clicking elsewhere closes it, unless the question before force quitting took
            // the front. Asked a moment later, once the new front window is known.
            with(|s| {
                let front = unsafe { GetForegroundWindow() };
                if !s.asking && front != s.hwnd {
                    s.done = true;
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
            style: CS_DBLCLKS,
            lpfnWndProc: Some(force_quit_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniForceQuit"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes force-quit.png"]
    fn preview_force_quit() {
        let mut state = State {
            hwnd: HWND::default(),
            scale: 1.0,
            surface: None,
            position: POINT::default(),
            apps: Vec::new(),
            hung: Vec::new(),
            selected: 1,
            top: 0,
            button_hovered: false,
            button_pressed: false,
            asking: false,
            quit: None,
            done: false,
            gather: Vec::new,
        };
        state.apps = ["Brave", "Visual Studio Code", "Discord", "File Explorer"]
            .iter()
            .map(|name| Entry {
                name: (*name).to_owned(),
                icon: None,
                windows: Vec::new(),
            })
            .collect();
        state.hung = vec![false, false, true, false];
        let (width, height) = state.size();
        let margin = state.px(MARGIN);
        let canvas = state
            .paint((width + 2 * margin) as u32, (height + 2 * margin) as u32)
            .unwrap();
        canvas.save_png("force-quit.png").unwrap();
    }
}
