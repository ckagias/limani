//! The Force Quit window, as macOS's Force Quit Applications (Cmd+Option+Esc): every running
//! app with its icon, "(Not Responding)" beside any that hangs, and a Force Quit button that
//! asks first and then ends the chosen app. Opened from the system menu or Ctrl+Alt+Esc;
//! closed with Esc or by clicking elsewhere. The list is read again every second.

use std::cell::RefCell;

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, DefWindowProcW, GetForegroundWindow, IDC_ARROW, IDC_HAND, IsHungAppWindow,
    WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW,
};
use windows::core::w;

use crate::dialog::{Buttons, Dialog, Look, MARGIN, Shown, line_height};
use crate::render::rounded_rect;
use crate::switcher::Entry;
use crate::text;

/// Panel width, in points.
const WIDTH: f32 = 360.0;
const ROW: f32 = 26.0;
/// Rows the list shows at once; more scroll.
const ROWS: usize = 10;
const BUTTON_HEIGHT: f32 = 28.0;
const BUTTON_WIDTH: f32 = 110.0;
const REFRESH_TIMER: usize = 1;
const REFRESH_MS: u32 = 1000;
const FRAME_TIMER: usize = 9;
const FRAME_MS: u32 = 15;

const TITLE: &str = "Force Quit Applications";
const MESSAGE: &str =
    "If an app doesn't respond for a while, select its name and click Force Quit.";
const HINT: &str = "Ctrl+Alt+Esc opens this window.";

struct State {
    d: Dialog,
    apps: Vec<Entry>,
    /// Whether each app's front window has stopped answering.
    hung: Vec<bool>,
    selected: usize,
    /// The first row shown, when the list is longer than the box.
    top: usize,
    /// The Force Quit button, the only one.
    button: Buttons<()>,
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
    if let Some(hwnd) = STATE.with_borrow(|s| s.as_ref().map(|s| s.d.hwnd)) {
        crate::running::activate(hwnd);
        return;
    }
    crate::win::register(WNDCLASSEXW {
        style: CS_DBLCLKS,
        ..crate::win::class(w!("LimaniForceQuit"), force_quit_proc)
    });
    let Some(d) = Dialog::new(w!("LimaniForceQuit"), w!("Force Quit Applications")) else {
        return;
    };
    let hwnd = d.hwnd;
    let mut state = State::new(d, gather);
    state.take(gather());
    state.d.place(state.size(), 5);
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
    crate::dialog::show(hwnd);
    crate::win::start_timer(hwnd, REFRESH_TIMER, REFRESH_MS);
    crate::win::start_timer(hwnd, FRAME_TIMER, FRAME_MS);
    crate::dialog::run(|| {
        if let Some(index) = with(|s| s.quit.take()).flatten() {
            confirm_and_quit(index);
        }
        STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done))
    });
    STATE.with_borrow_mut(|s| *s = None);
    crate::dialog::close(hwnd);
}

/// Asks, as macOS does, before ending the app with `windows`, and ends it on a yes. Shows its
/// own window and loop, so nothing may be borrowed.
pub fn ask_and_quit(name: &str, icon: Option<Pixmap>, windows: &[HWND]) {
    let yes = crate::alert::ask(crate::alert::Alert {
        title: format!("Do you want to force “{name}” to quit?"),
        message: Box::new(|_| "You will lose any unsaved changes.".to_owned()),
        confirm: "Force Quit",
        cancel: Some("Cancel"),
        other: None,
        countdown: None,
        icon: icon.clone(),
    });
    if yes {
        quit_now(name, icon, windows);
    }
}

/// Ends the app with `windows` without asking, and says so if Windows didn't let Limani. That
/// shows its own window and loop, so nothing may be borrowed.
pub fn quit_now(name: &str, icon: Option<Pixmap>, windows: &[HWND]) {
    if !crate::running::force_quit(windows) {
        crate::alert::ask(crate::alert::Alert {
            title: format!("“{name}” couldn’t be force quit."),
            message: Box::new(|_| {
                "Windows didn’t let Limani end it, most likely because it runs as \
                 administrator. Try Task Manager."
                    .to_owned()
            }),
            confirm: "OK",
            cancel: None,
            other: None,
            countdown: None,
            icon,
        });
    }
}

/// Asks before ending app `index`; then ends it and reads the list again.
fn confirm_and_quit(index: usize) {
    let Some((name, icon, windows, hwnd)) = with(|s| {
        let app = s.apps.get(index)?;
        s.asking = true;
        Some((
            app.name.clone(),
            app.icon.clone(),
            app.windows.clone(),
            s.d.hwnd,
        ))
    })
    .flatten() else {
        return;
    };
    ask_and_quit(&name, icon, &windows);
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
    fn new(d: Dialog, gather: fn() -> Vec<Entry>) -> Self {
        Self {
            d,
            apps: Vec::new(),
            hung: Vec::new(),
            selected: 0,
            top: 0,
            button: Buttons::default(),
            asking: false,
            quit: None,
            done: false,
            gather,
        }
    }

    fn px(&self, v: f32) -> i32 {
        self.d.px(v)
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
            size: 13.0 * self.d.scale,
            bold: true,
        }
    }

    fn small_style(&self) -> text::Style {
        text::Style {
            size: 11.5 * self.d.scale,
            bold: false,
        }
    }

    fn row_style(&self) -> text::Style {
        text::Style {
            size: 12.5 * self.d.scale,
            bold: false,
        }
    }

    fn text_width(&self) -> u32 {
        self.px(WIDTH - 40.0) as u32
    }

    fn message_lines(&self) -> Vec<String> {
        crate::dialog::wrap(MESSAGE, &self.small_style(), self.text_width())
    }

    /// The list box, from the panel's top left: left, top, width, height.
    fn list_box(&self) -> (i32, i32, i32, i32) {
        let top = self.px(18.0)
            + line_height(&self.title_style())
            + self.px(4.0)
            + self.message_lines().len() as i32 * line_height(&self.small_style())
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

    /// The Force Quit button, if it's at a point in the window and there's an app to quit.
    fn button_at(&self, x: i32, y: i32) -> Option<()> {
        let margin = self.px(MARGIN);
        let (left, top, width, height) = self.button();
        let (x, y) = (x - margin, y - margin);
        (x >= left && x < left + width && y >= top && y < top + height && !self.apps.is_empty())
            .then_some(())
    }

    fn draw(&self) {
        self.d.present(|sw, sh| self.paint(sw, sh));
    }

    /// The window's picture, `sw` by `sh` pixels with the shadow's margin around the panel.
    fn paint(&self, sw: u32, sh: u32) -> Option<Pixmap> {
        let size = self.size();
        let mut canvas = self.d.panel((sw, sh), size, 12.0)?;
        let s = self.d.scale;
        let m = self.px(MARGIN) as f32;
        let width = size.0 as f32;
        let cx = m + width / 2.0;

        // The title, then what to do, centred.
        let mut y = m + 18.0 * s;
        let room = self.text_width();
        crate::dialog::centred(&mut canvas, TITLE, &self.title_style(), room, cx, y, 1.0);
        y += (line_height(&self.title_style()) + self.px(4.0)) as f32;
        for line in self.message_lines() {
            crate::dialog::centred(&mut canvas, &line, &self.small_style(), room, cx, y, 0.75);
            y += line_height(&self.small_style()) as f32;
        }

        // The list: a darker box, one row per app, the chosen one in the accent.
        let (left, top, list_width, list_height) = self.list_box();
        let (lx, ly) = (m + left as f32, m + top as f32);
        if let Some(shape) = rounded_rect(lx, ly, list_width as f32, list_height as f32, 6.0 * s) {
            crate::render::Canvas::fill_shape(
                &mut canvas,
                &shape,
                &crate::render::paint(crate::theme::rgba([0, 0, 0, 70], [255, 255, 255, 255])),
            );
            crate::render::edge(&mut canvas, &shape, 24);
        }
        let row_h = ROW * s;
        let icon = 18.0 * s;
        for (shown, i) in (self.top..self.apps.len()).take(ROWS).enumerate() {
            let app = &self.apps[i];
            let ry = ly + 4.0 * s + shown as f32 * row_h;
            if i == self.selected {
                crate::render::fill_rounded(
                    &mut canvas,
                    lx + 4.0 * s,
                    ry,
                    list_width as f32 - 8.0 * s,
                    row_h,
                    5.0 * s,
                    crate::theme::accent(255),
                );
            }
            if let Some(pixmap) = &app.icon {
                let y = ry + (row_h - icon) / 2.0;
                crate::render::draw_scaled(&mut canvas, pixmap, lx + 12.0 * s, y, icon, 1.0);
            }
            let name = if self.hung.get(i).copied().unwrap_or(false) {
                format!("{} (Not Responding)", app.name)
            } else {
                app.name.clone()
            };
            let room = (list_width as f32 - 50.0 * s) as u32;
            if let Some((text, _)) = text::render(&name, &self.row_style(), room) {
                let ty = ry + (row_h - text.height() as f32) / 2.0;
                let chosen = i == self.selected;
                crate::render::blit_text_on(&mut canvas, &text, lx + 38.0 * s, ty, 1.0, chosen);
            }
        }
        if self.apps.is_empty()
            && let Some((text, used)) =
                text::render("No apps are open.", &self.small_style(), self.text_width())
        {
            let ty = ly + (list_height as f32 - text.height() as f32) / 2.0;
            crate::render::blit_text(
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
            crate::render::blit_text(&mut canvas, &text, lx, ty, 0.5);
        }
        let shown = if self.apps.is_empty() {
            Shown::Off
        } else {
            self.button.shown(())
        };
        let at = (bx, by, bw as f32, bh as f32);
        self.d
            .button(&mut canvas, at, "Force Quit", Look::Accent(shown));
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
    let point = || crate::win::point(lparam);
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
                if s.button.hover(s.button_at(x, y)) {
                    s.draw();
                }
            });
            LRESULT(0)
        }
        // A hand over what can be clicked, as in the rest of Limani.
        WM_SETCURSOR if crate::win::over_inside(lparam) => {
            let (x, y) = crate::win::cursor_in(hwnd);
            let over = with(|s| s.button_at(x, y).is_some()).unwrap_or(false);
            crate::win::show_pointer(if over { IDC_HAND } else { IDC_ARROW })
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
            with(|s| {
                if let Some(row) = s.row_at(x, y) {
                    s.selected = row;
                    if double {
                        s.quit = Some(row);
                    }
                } else {
                    s.button.press(hwnd, s.button_at(x, y));
                }
                s.draw();
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if s.button.release(s.button_at(x, y)).is_some() {
                    s.quit = Some(s.selected);
                }
                s.draw();
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FRAME_TIMER => {
            // The Dock keeps moving: this window's loop runs in place of the main one.
            crate::step_frame();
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
                if !s.asking && front != s.d.hwnd {
                    s.done = true;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "writes force-quit.png"]
    fn preview_force_quit() {
        let mut state = State::new(Dialog::offscreen(), Vec::new);
        state.selected = 1;
        state.apps = ["Brave", "Visual Studio Code", "Discord", "File Explorer"]
            .iter()
            .map(|name| Entry {
                name: (*name).to_owned(),
                icon: None,
                windows: Vec::new(),
            })
            .collect();
        state.hung = vec![false, false, true, false];
        let (sw, sh) = state.d.window_size(state.size());
        let canvas = state.paint(sw, sh).unwrap();
        canvas.save_png("force-quit.png").unwrap();
    }
}
