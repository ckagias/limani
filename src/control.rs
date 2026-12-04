//! Control Center, as on macOS: a panel under the menu bar with Wi-Fi and Bluetooth switches,
//! Do Not Disturb, each display's brightness, the sound volume and what's playing. `show` runs
//! until the panel is put away (a click elsewhere, Esc, or another app coming to the front).
//!
//! The radios and the monitors' brightness are slow to read and set, so that happens on other
//! threads, which post `WM_READ` to the panel when they have an answer.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use tiny_skia::{
    Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_TOPMOST,
    IDC_ARROW, KillTimer, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetTimer, SetWindowPos,
    TranslateMessage, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::media::{self, NowPlaying};
use crate::render::rounded_rect;
use crate::status::{self, Network, Volume};
use crate::surface::Surface;
use crate::text;

/// What the menu bar already knows when the panel opens.
pub struct Info {
    pub network: Network,
    /// The Wi-Fi network the computer is on.
    pub wifi_name: Option<String>,
}

/// A radio's switch: None when the computer has no such radio.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Radios {
    wifi: Option<bool>,
    bluetooth: Option<bool>,
}

/// A monitor whose brightness can be set, as its slider shows it.
#[derive(Clone, Debug, PartialEq)]
struct Display {
    /// Its place among all the physical monitors, as `with_monitors` lists them.
    index: usize,
    /// "Display" when it's the only one; otherwise where it sits, as "Left Display".
    name: String,
    /// From 0 to 1.
    level: f32,
}

/// What the other threads found out, waiting for the panel to take it.
#[derive(Default)]
struct Readings {
    radios: Option<Radios>,
    /// The monitors whose brightness can be set; empty when none can.
    brightness: Option<Vec<Display>>,
}

static READINGS: Mutex<Readings> = Mutex::new(Readings {
    radios: None,
    brightness: None,
});

/// Posted to the panel when `READINGS` has something new.
const WM_READ: u32 = WM_APP + 1;
/// Reads the volume and what's playing again, in case they changed elsewhere.
const REFRESH_TIMER: usize = 1;
const REFRESH_MS: u32 = 1000;

/// Something in the panel the pointer can land on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// The round switch, and the rest of the row (which opens its settings).
    WifiSwitch,
    WifiRow,
    BluetoothSwitch,
    BluetoothRow,
    DoNotDisturb,
    QuickSettings,
    /// The brightness slider of the display at this place in `State::displays`.
    Brightness(usize),
    Volume,
    Previous,
    PlayPause,
    Next,
}

/// What to do once the panel is put away.
#[derive(Clone, Copy, Debug, PartialEq)]
enum After {
    Open(PCWSTR),
    WinKey(u8),
}

struct State {
    hwnd: HWND,
    scale: f32,
    surface: Option<Surface>,
    position: POINT,
    size: (i32, i32),
    targets: Vec<(Target, RECT)>,
    hovered: Option<Target>,
    /// The slider being dragged.
    dragging: Option<Target>,
    info: Info,
    /// None until read.
    radios: Option<Radios>,
    /// The monitors whose brightness can be set, left to right; empty until read, and when
    /// none can.
    displays: Vec<Display>,
    volume: Option<Volume>,
    now: Option<NowPlaying>,
    anchor: POINT,
    done: bool,
    after: Option<After>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The panel's width, the room around and between its tiles, and room for its shadow.
const PANEL_W: f32 = 300.0;
const PAD: f32 = 10.0;
const TOP_H: f32 = 124.0;
const SLIDER_TILE_H: f32 = 62.0;
const PLAYING_H: f32 = 60.0;
const MARGIN: f32 = 20.0;

const BLUE: (u8, u8, u8) = (10, 132, 255);

/// Shows Control Center hanging from the menu bar, its right edge at `anchor` (the bottom
/// right corner of the menu bar item that opened it).
pub fn show(anchor: POINT, info: Info) {
    if STATE.with_borrow(|s| s.is_some()) {
        return;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniControlCenter"),
            w!("Control Center"),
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
    if let Ok(mut readings) = READINGS.lock() {
        *readings = Readings::default();
    }
    let mut state = State {
        hwnd,
        scale,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        targets: Vec::new(),
        hovered: None,
        dragging: None,
        info,
        radios: None,
        displays: Vec::new(),
        volume: status::volume(),
        now: media::now_playing(),
        anchor,
        done: false,
        after: None,
    };
    state.lay_out();
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
    read_radios(hwnd);
    read_brightness(hwnd);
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
        // Every click comes here, so one outside the panel puts it away.
        SetCapture(hwnd);
        SetTimer(Some(hwnd), REFRESH_TIMER, REFRESH_MS, None);
    }
    loop {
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
    let after = STATE.with_borrow_mut(|s| s.take().and_then(|s| s.after));
    unsafe {
        let _ = KillTimer(Some(hwnd), REFRESH_TIMER);
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    match after {
        Some(After::Open(target)) => crate::shell::open(target),
        Some(After::WinKey(key)) => crate::shell::press_win_key(key),
        None => {}
    }
}

/// The screen around `point`.
fn monitor_at(point: POINT) -> RECT {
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

fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

impl State {
    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// Works out where every tile goes and where the window sits. Called again when the
    /// panel gains or loses a tile.
    fn lay_out(&mut self) {
        let m = self.px(MARGIN);
        let pad = self.px(PAD);
        let width = self.px(PANEL_W);
        let half = (width - 3.0 * pad) / 2.0;
        let top_h = self.px(TOP_H);
        self.targets.clear();

        // Top left: the network and Bluetooth, each a switch and a row.
        let (x, y) = (m + pad, m + pad);
        let row = top_h / 2.0;
        for (i, (switch, whole)) in [
            (Target::WifiSwitch, Target::WifiRow),
            (Target::BluetoothSwitch, Target::BluetoothRow),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + i as f32 * row;
            let r = self.px(15.0);
            let cx = x + self.px(12.0) + r;
            let cy = top + row / 2.0;
            self.targets
                .push((switch, rect(cx - r, cy - r, 2.0 * r, 2.0 * r)));
            self.targets.push((whole, rect(x, top, half, row)));
        }
        // Top right: Do Not Disturb, and Windows' own quick settings.
        let x = m + 2.0 * pad + half;
        let small = (top_h - pad) / 2.0;
        self.targets
            .push((Target::DoNotDisturb, rect(x, y, half, small)));
        self.targets
            .push((Target::QuickSettings, rect(x, y + small + pad, half, small)));

        // Then the sliders and what's playing, each a full-width tile.
        let mut top = y + top_h + pad;
        let sliders: Vec<Target> = (0..self.displays.len())
            .map(Target::Brightness)
            .chain(self.volume.map(|_| Target::Volume))
            .collect();
        let full = width - 2.0 * pad;
        for slider in sliders {
            let tile_h = self.px(SLIDER_TILE_H);
            self.targets.push((
                slider,
                rect(
                    m + pad + self.px(12.0),
                    top + self.px(30.0),
                    full - self.px(24.0),
                    self.px(22.0),
                ),
            ));
            top += tile_h + pad;
        }
        if self.now.is_some() {
            let tile_h = self.px(PLAYING_H);
            let button = self.px(30.0);
            let right = m + pad + full - self.px(8.0);
            for (i, target) in [Target::Next, Target::PlayPause, Target::Previous]
                .into_iter()
                .enumerate()
            {
                self.targets.push((
                    target,
                    rect(
                        right - (i + 1) as f32 * button,
                        top + (tile_h - button) / 2.0,
                        button,
                        button,
                    ),
                ));
            }
            top += tile_h + pad;
        }
        let height = top - pad + pad + m;
        self.size = ((width + 2.0 * m).round() as i32, height.round() as i32);

        let screen = monitor_at(self.anchor);
        let left = self.anchor.x - self.size.0 + m.round() as i32;
        self.position = POINT {
            x: left.clamp(
                screen.left - m.round() as i32,
                (screen.right - self.size.0 + m.round() as i32).max(screen.left),
            ),
            y: self.anchor.y + self.px(5.0).round() as i32 - m.round() as i32,
        };
        let size_changed = self
            .surface
            .as_ref()
            .is_none_or(|s| s.size() != (self.size.0 as u32, self.size.1 as u32));
        if size_changed {
            self.surface = Surface::new(self.size.0 as u32, self.size.1 as u32);
        }
    }

    fn area(&self, target: Target) -> Option<RECT> {
        self.targets
            .iter()
            .find(|(t, _)| *t == target)
            .map(|(_, r)| *r)
    }

    /// The target under `(x, y)`: a switch before its row, a button before its tile.
    fn target_at(&self, x: i32, y: i32) -> Option<Target> {
        self.targets
            .iter()
            .find(|(_, r)| contains(r, x, y))
            .map(|(t, _)| *t)
    }

    /// Whether `(x, y)` is on the panel at all.
    fn on_panel(&self, x: i32, y: i32) -> bool {
        let m = self.px(MARGIN).round() as i32;
        x >= m && x < self.size.0 - m && y >= m && y < self.size.1 - m
    }

    /// The slider value at `x` across `slider`, from 0 to 1.
    fn slider_value(&self, slider: Target, x: i32) -> Option<f32> {
        let area = self.area(slider)?;
        let knob = self.px(22.0);
        let (from, to) = (
            area.left as f32 + knob / 2.0,
            area.right as f32 - knob / 2.0,
        );
        Some(((x as f32 - from) / (to - from)).clamp(0.0, 1.0))
    }

    /// Moves `slider` to `x` and sets what it controls.
    fn slide(&mut self, slider: Target, x: i32) {
        let Some(value) = self.slider_value(slider, x) else {
            return;
        };
        match slider {
            Target::Brightness(i) => {
                let Some(display) = self.displays.get_mut(i) else {
                    return;
                };
                display.level = value;
                set_brightness(display.index, value);
            }
            Target::Volume => {
                self.volume = Some(Volume {
                    level: value,
                    muted: value <= 0.0,
                });
                status::set_volume(value);
            }
            _ => return,
        }
        self.draw();
    }

    /// A click let go on `target`.
    fn click(&mut self, target: Target) {
        let radios = self.radios.unwrap_or_default();
        match target {
            Target::WifiSwitch => match radios.wifi {
                Some(on) => {
                    self.radios = Some(Radios {
                        wifi: Some(!on),
                        ..radios
                    });
                    set_radio(self.hwnd, RadioKind::WiFi, !on);
                }
                None => self.close_then(After::Open(w!("ms-settings:network"))),
            },
            Target::WifiRow => self.close_then(After::Open(if radios.wifi.is_some() {
                w!("ms-settings:network-wifi")
            } else {
                w!("ms-settings:network")
            })),
            Target::BluetoothSwitch => match radios.bluetooth {
                Some(on) => {
                    self.radios = Some(Radios {
                        bluetooth: Some(!on),
                        ..radios
                    });
                    set_radio(self.hwnd, RadioKind::Bluetooth, !on);
                }
                None => self.close_then(After::Open(w!("ms-settings:bluetooth"))),
            },
            Target::BluetoothRow => self.close_then(After::Open(w!("ms-settings:bluetooth"))),
            // Windows has no way for other apps to turn Do Not Disturb on, so this opens the
            // notification centre, where its switch is.
            Target::DoNotDisturb => self.close_then(After::WinKey(b'N')),
            Target::QuickSettings => self.close_then(After::WinKey(b'A')),
            Target::PlayPause => {
                media::send(media::Command::PlayPause);
                if let Some(now) = &mut self.now {
                    now.playing = !now.playing;
                }
            }
            Target::Next => media::send(media::Command::Next),
            Target::Previous => media::send(media::Command::Previous),
            Target::Brightness(_) | Target::Volume => {}
        }
        self.draw();
    }

    fn close_then(&mut self, after: After) {
        self.after = Some(after);
        self.done = true;
    }

    /// Takes what the other threads found out.
    fn take_readings(&mut self) {
        let Ok(mut readings) = READINGS.lock() else {
            return;
        };
        if let Some(radios) = readings.radios.take() {
            self.radios = Some(radios);
        }
        if let Some(displays) = readings.brightness.take()
            && !matches!(self.dragging, Some(Target::Brightness(_)))
        {
            self.displays = displays;
        }
        drop(readings);
        self.lay_out();
        self.draw();
    }

    /// Reads the volume and what's playing again.
    fn refresh(&mut self) {
        let volume = if self.dragging == Some(Target::Volume) {
            self.volume
        } else {
            status::volume()
        };
        let now = media::now_playing();
        if (volume, &now) != (self.volume, &self.now) {
            let tiles_changed =
                volume.is_some() != self.volume.is_some() || now.is_some() != self.now.is_some();
            (self.volume, self.now) = (volume, now);
            if tiles_changed {
                self.lay_out();
            }
            self.draw();
        }
    }

    fn draw(&self) {
        let Some(surface) = &self.surface else { return };
        if let Some(canvas) = self.render() {
            surface.present(self.hwnd, &canvas, self.position);
        }
    }

    fn render(&self) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(self.size.0 as u32, self.size.1 as u32)?;
        let s = self.scale;
        let m = self.px(MARGIN);
        let (w, h) = (self.size.0 as f32 - 2.0 * m, self.size.1 as f32 - 2.0 * m);
        let canvas_ref = &mut canvas;

        // A soft shadow, the panel, and a thin light edge.
        for i in 0..8 {
            let grow = (8 - i) as f32 * 1.5 * s;
            fill(
                canvas_ref,
                m - grow,
                m - grow + 4.0 * s,
                w + 2.0 * grow,
                h + 2.0 * grow,
                16.0 * s + grow,
                Color::from_rgba8(0, 0, 0, 9),
            );
        }
        fill(
            canvas_ref,
            m,
            m,
            w,
            h,
            16.0 * s,
            Color::from_rgba8(34, 34, 38, 242),
        );
        if let Some(edge) = rounded_rect(m + 0.5, m + 0.5, w - 1.0, h - 1.0, 16.0 * s) {
            canvas_ref.stroke_path(
                &edge,
                &paint(Color::from_rgba8(255, 255, 255, 40)),
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }

        let pad = self.px(PAD);
        let half = (self.px(PANEL_W) - 3.0 * pad) / 2.0;
        let full = self.px(PANEL_W) - 2.0 * pad;
        let tile = Color::from_rgba8(255, 255, 255, 20);
        let tile_lit = Color::from_rgba8(255, 255, 255, 32);

        // The network and Bluetooth tile.
        let (x, y) = (m + pad, m + pad);
        fill(canvas_ref, x, y, half, self.px(TOP_H), 12.0 * s, tile);
        let radios = self.radios;
        let wifi_radio = radios.and_then(|r| r.wifi);
        let (net_title, net_on, net_sub) = match (radios, wifi_radio) {
            (_, Some(on)) => (
                "Wi-Fi",
                on,
                match (on, &self.info.wifi_name) {
                    (false, _) => "Off".to_owned(),
                    (true, Some(name)) if !name.is_empty() => name.clone(),
                    (true, _) => "On".to_owned(),
                },
            ),
            // No Wi-Fi radio, or not read yet: the connection as the menu bar shows it.
            (_, None) => match self.info.network {
                Network::WiFi(_) => (
                    "Wi-Fi",
                    true,
                    self.info
                        .wifi_name
                        .clone()
                        .unwrap_or_else(|| "On".to_owned()),
                ),
                Network::Wired => ("Network", true, "Ethernet".to_owned()),
                Network::Offline => ("Network", false, "Not connected".to_owned()),
            },
        };
        let wired = wifi_radio.is_none() && !matches!(self.info.network, Network::WiFi(_));
        let (bt_on, bt_sub) = match radios.map(|r| r.bluetooth) {
            Some(Some(on)) => (on, if on { "On" } else { "Off" }),
            Some(None) => (false, "Not available"),
            None => (false, ""),
        };
        for (switch, row, title, on, sub) in [
            (
                Target::WifiSwitch,
                Target::WifiRow,
                net_title,
                net_on,
                net_sub.as_str(),
            ),
            (
                Target::BluetoothSwitch,
                Target::BluetoothRow,
                "Bluetooth",
                bt_on,
                bt_sub,
            ),
        ] {
            let Some(area) = self.area(switch) else {
                continue;
            };
            let row_area = self.area(row).unwrap_or(area);
            if self.hovered == Some(row) {
                fill(
                    canvas_ref,
                    row_area.left as f32 + 4.0 * s,
                    row_area.top as f32 + 4.0 * s,
                    (row_area.right - row_area.left) as f32 - 8.0 * s,
                    (row_area.bottom - row_area.top) as f32 - 8.0 * s,
                    9.0 * s,
                    Color::from_rgba8(255, 255, 255, 14),
                );
            }
            let colour = self.switch_colour(on, self.hovered == Some(switch));
            let (cx, cy) = centre(&area);
            let r = (area.right - area.left) as f32 / 2.0;
            circle(canvas_ref, cx, cy, r, colour);
            match switch {
                Target::WifiSwitch if wired => draw_wired(canvas_ref, cx, cy, s),
                Target::WifiSwitch => draw_wifi(canvas_ref, cx, cy, s),
                _ => draw_bluetooth(canvas_ref, cx, cy, s),
            }
            let text_x = area.right as f32 + 10.0 * s;
            let room = row_area.right as f32 - text_x - 6.0 * s;
            self.label(canvas_ref, title, true, text_x, cy - 15.0 * s, room, 1.0);
            self.label(canvas_ref, sub, false, text_x, cy + 1.0 * s, room, 0.6);
        }

        // Do Not Disturb and Quick Settings.
        for target in [Target::DoNotDisturb, Target::QuickSettings] {
            let Some(area) = self.area(target) else {
                continue;
            };
            let (left, top) = (area.left as f32, area.top as f32);
            let (aw, ah) = (
                (area.right - area.left) as f32,
                (area.bottom - area.top) as f32,
            );
            let lit = self.hovered == Some(target);
            fill(
                canvas_ref,
                left,
                top,
                aw,
                ah,
                12.0 * s,
                if lit { tile_lit } else { tile },
            );
            let r = 13.0 * s;
            let (cx, cy) = (left + 10.0 * s + r, top + ah / 2.0);
            let colour = Color::from_rgba8(255, 255, 255, 40);
            circle(canvas_ref, cx, cy, r, colour);
            // On two lines, as the tile is narrow.
            let title = if target == Target::DoNotDisturb {
                draw_moon(canvas_ref, cx, cy, s, lit);
                ["Do Not", "Disturb"]
            } else {
                draw_tune(canvas_ref, cx, cy, s);
                ["Quick", "Settings"]
            };
            let text_x = cx + r + 8.0 * s;
            let room = left + aw - text_x - 6.0 * s;
            self.label(canvas_ref, title[0], true, text_x, cy - 18.0 * s, room, 1.0);
            self.label(canvas_ref, title[1], true, text_x, cy - 1.0 * s, room, 1.0);
        }

        // The sliders.
        let sliders = self
            .displays
            .iter()
            .enumerate()
            .map(|(i, d)| (Target::Brightness(i), d.name.as_str(), d.level))
            .chain(self.volume.map(|v| {
                let level = if v.muted { 0.0 } else { v.level };
                (Target::Volume, "Sound", level)
            }));
        for (slider, title, value) in sliders {
            let Some(area) = self.area(slider) else {
                continue;
            };
            let tile_top = area.top as f32 - 30.0 * s;
            fill(
                canvas_ref,
                m + pad,
                tile_top,
                full,
                self.px(SLIDER_TILE_H),
                12.0 * s,
                tile,
            );
            self.label(
                canvas_ref,
                title,
                true,
                m + pad + 12.0 * s,
                tile_top + 7.0 * s,
                full,
                1.0,
            );
            self.draw_slider(canvas_ref, &area, value, slider);
        }

        // What's playing.
        if let Some(now) = &self.now
            && let Some(button) = self.area(Target::Previous)
        {
            let tile_h = self.px(PLAYING_H);
            let tile_top = button.top as f32 - (tile_h - (button.bottom - button.top) as f32) / 2.0;
            fill(canvas_ref, m + pad, tile_top, full, tile_h, 12.0 * s, tile);
            let text_x = m + pad + 14.0 * s;
            let room = button.left as f32 - text_x - 8.0 * s;
            let mid = tile_top + tile_h / 2.0;
            if now.artist.is_empty() {
                self.label(
                    canvas_ref,
                    &now.title,
                    true,
                    text_x,
                    mid - 9.0 * s,
                    room,
                    1.0,
                );
            } else {
                self.label(
                    canvas_ref,
                    &now.title,
                    true,
                    text_x,
                    mid - 18.0 * s,
                    room,
                    1.0,
                );
                self.label(
                    canvas_ref,
                    &now.artist,
                    false,
                    text_x,
                    mid + 1.0 * s,
                    room,
                    0.6,
                );
            }
            for target in [Target::Previous, Target::PlayPause, Target::Next] {
                let Some(area) = self.area(target) else {
                    continue;
                };
                let (cx, cy) = centre(&area);
                if self.hovered == Some(target) {
                    circle(
                        canvas_ref,
                        cx,
                        cy,
                        14.0 * s,
                        Color::from_rgba8(255, 255, 255, 30),
                    );
                }
                draw_media_button(canvas_ref, cx, cy, s, target, now.playing);
            }
        }
        Some(canvas)
    }

    /// Blue when on, a light grey when off; a little brighter under the pointer.
    fn switch_colour(&self, on: bool, lit: bool) -> Color {
        match (on, lit) {
            (true, false) => Color::from_rgba8(BLUE.0, BLUE.1, BLUE.2, 255),
            (true, true) => Color::from_rgba8(60, 160, 255, 255),
            (false, false) => Color::from_rgba8(255, 255, 255, 40),
            (false, true) => Color::from_rgba8(255, 255, 255, 60),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn label(
        &self,
        canvas: &mut Pixmap,
        words: &str,
        bold: bool,
        x: f32,
        y: f32,
        room: f32,
        opacity: f32,
    ) {
        if words.is_empty() || room <= 0.0 {
            return;
        }
        let style = text::Style {
            size: if bold { 13.0 } else { 12.0 } * self.scale,
            bold,
        };
        if let Some((image, _)) = text::render(words, &style, room as u32) {
            blit(canvas, &image, x, y, opacity);
        }
    }

    /// A rounded track, white up to the knob, with the slider's picture at its left.
    fn draw_slider(&self, canvas: &mut Pixmap, area: &RECT, value: f32, slider: Target) {
        let s = self.scale;
        let (left, top) = (area.left as f32, area.top as f32);
        let (w, h) = (
            (area.right - area.left) as f32,
            (area.bottom - area.top) as f32,
        );
        let r = h / 2.0;
        fill(
            canvas,
            left,
            top,
            w,
            h,
            r,
            Color::from_rgba8(255, 255, 255, 38),
        );
        let knob_x = left + r + value * (w - h);
        fill(
            canvas,
            left,
            top,
            knob_x + r - left,
            h,
            r,
            Color::from_rgba8(255, 255, 255, 235),
        );
        circle(
            canvas,
            knob_x,
            top + r,
            r,
            Color::from_rgba8(255, 255, 255, 255),
        );
        if let Some(ring) = PathBuilder::from_circle(knob_x, top + r, r - 0.5) {
            canvas.stroke_path(
                &ring,
                &paint(Color::from_rgba8(0, 0, 0, 40)),
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
        let ink = Color::from_rgba8(90, 90, 96, 255);
        let (cx, cy) = (left + r, top + r);
        match slider {
            Target::Brightness(_) => draw_sun(canvas, cx, cy, s, ink),
            _ => draw_speaker(canvas, cx, cy, s, ink),
        }
    }
}

fn centre(r: &RECT) -> (f32, f32) {
    (
        (r.left + r.right) as f32 / 2.0,
        (r.top + r.bottom) as f32 / 2.0,
    )
}

fn paint(colour: Color) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(colour);
    paint
}

fn line(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Stroke::default()
    }
}

fn fill(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, colour: Color) {
    if let Some(shape) = rounded_rect(x, y, w, h, r.min(w / 2.0).min(h / 2.0)) {
        canvas.fill_path(
            &shape,
            &paint(colour),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn circle(canvas: &mut Pixmap, cx: f32, cy: f32, r: f32, colour: Color) {
    if let Some(shape) = PathBuilder::from_circle(cx, cy, r) {
        canvas.fill_path(
            &shape,
            &paint(colour),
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

fn stroke_with(canvas: &mut Pixmap, path: PathBuilder, colour: Color, width: f32) {
    if let Some(path) = path.finish() {
        canvas.stroke_path(
            &path,
            &paint(colour),
            &line(width),
            Transform::identity(),
            None,
        );
    }
}

fn fill_with(canvas: &mut Pixmap, path: PathBuilder, colour: Color) {
    if let Some(path) = path.finish() {
        canvas.fill_path(
            &path,
            &paint(colour),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// An arc around `(cx, cy)` from angle `from` to `to`, in degrees counter-clockwise from the
/// right, with y pointing down on screen.
fn arc(path: &mut PathBuilder, cx: f32, cy: f32, radius: f32, from: f32, to: f32) {
    let steps = 16;
    for i in 0..=steps {
        let angle = (from + (to - from) * i as f32 / steps as f32).to_radians();
        let (x, y) = (cx + radius * angle.cos(), cy - radius * angle.sin());
        if i == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
}

fn draw_wifi(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32) {
    let base = cy + 5.0 * s;
    circle(canvas, cx, base - 1.0 * s, 1.6 * s, Color::WHITE);
    let mut path = PathBuilder::new();
    for radius in [4.5, 8.0, 11.5] {
        arc(&mut path, cx, base - 1.0 * s, radius * s, 45.0, 135.0);
    }
    stroke_with(canvas, path, Color::WHITE, 1.8 * s);
}

/// A small screen on a stand, for a cable.
fn draw_wired(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32) {
    if let Some(screen) = rounded_rect(cx - 6.5 * s, cy - 6.0 * s, 13.0 * s, 9.0 * s, 1.5 * s) {
        canvas.stroke_path(
            &screen,
            &paint(Color::WHITE),
            &line(1.5 * s),
            Transform::identity(),
            None,
        );
    }
    let mut stand = PathBuilder::new();
    stand.move_to(cx - 3.5 * s, cy + 6.0 * s);
    stand.line_to(cx + 3.5 * s, cy + 6.0 * s);
    stroke_with(canvas, stand, Color::WHITE, 1.5 * s);
}

/// The Bluetooth rune.
fn draw_bluetooth(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32) {
    let (a, b) = (4.0 * s, 8.0 * s);
    let mut path = PathBuilder::new();
    path.move_to(cx - a, cy - a);
    path.line_to(cx + a, cy + a);
    path.line_to(cx, cy + b);
    path.line_to(cx, cy - b);
    path.line_to(cx + a, cy - a);
    path.line_to(cx - a, cy + a);
    stroke_with(canvas, path, Color::WHITE, 1.6 * s);
}

/// A crescent moon: a white disc with a bite of the round button's colour taken out of it.
/// The button is see-through, so the bite is the colour it comes to over its tile.
fn draw_moon(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, lit_tile: bool) {
    circle(canvas, cx, cy, 6.5 * s, Color::WHITE);
    let bite = if lit_tile { 92 } else { 83 };
    circle(
        canvas,
        cx + 3.5 * s,
        cy - 3.0 * s,
        5.2 * s,
        Color::from_rgba8(bite, bite, bite + 4, 255),
    );
}

/// Two sliders, for Windows' own quick settings.
fn draw_tune(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32) {
    let mut path = PathBuilder::new();
    for (dy, knob) in [(-3.5, 2.5), (3.5, -2.5)] {
        path.move_to(cx - 6.5 * s, cy + dy * s);
        path.line_to(cx + 6.5 * s, cy + dy * s);
        circle(canvas, cx + knob * s, cy + dy * s, 2.6 * s, Color::WHITE);
    }
    stroke_with(canvas, path, Color::WHITE, 1.5 * s);
}

fn draw_sun(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    circle(canvas, cx, cy, 3.2 * s, ink);
    let mut rays = PathBuilder::new();
    for i in 0..8 {
        let angle = (i as f32 * 45.0).to_radians();
        let (dx, dy) = (angle.cos(), angle.sin());
        rays.move_to(cx + dx * 5.5 * s, cy + dy * 5.5 * s);
        rays.line_to(cx + dx * 7.5 * s, cy + dy * 7.5 * s);
    }
    stroke_with(canvas, rays, ink, 1.4 * s);
}

fn draw_speaker(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let left = cx - 6.0 * s;
    let mut body = PathBuilder::new();
    body.move_to(left, cy - 2.2 * s);
    body.line_to(left + 3.0 * s, cy - 2.2 * s);
    body.line_to(left + 6.5 * s, cy - 5.5 * s);
    body.line_to(left + 6.5 * s, cy + 5.5 * s);
    body.line_to(left + 3.0 * s, cy + 2.2 * s);
    body.line_to(left, cy + 2.2 * s);
    body.close();
    fill_with(canvas, body, ink);
    let mut wave = PathBuilder::new();
    arc(&mut wave, left + 6.5 * s, cy, 3.5 * s, -50.0, 50.0);
    stroke_with(canvas, wave, ink, 1.4 * s);
}

/// Previous and next as two triangles; play as one; pause as two bars.
fn draw_media_button(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, target: Target, playing: bool) {
    let mut path = PathBuilder::new();
    let h = 6.0 * s;
    let triangle = |path: &mut PathBuilder, tip: f32, back: f32| {
        path.move_to(back, cy - h);
        path.line_to(tip, cy);
        path.line_to(back, cy + h);
        path.close();
    };
    match target {
        Target::PlayPause if playing => {
            for left in [cx - 5.0 * s, cx + 1.5 * s] {
                if let Some(bar) = rounded_rect(left, cy - 7.0 * s, 3.5 * s, 14.0 * s, 1.0 * s) {
                    path.push_path(&bar);
                }
            }
        }
        Target::PlayPause => triangle(&mut path, cx + 7.0 * s, cx - 5.0 * s),
        Target::Next => {
            triangle(&mut path, cx + 1.0 * s, cx - 8.0 * s);
            triangle(&mut path, cx + 9.0 * s, cx);
        }
        _ => {
            triangle(&mut path, cx - 1.0 * s, cx + 8.0 * s);
            triangle(&mut path, cx - 9.0 * s, cx);
        }
    }
    fill_with(canvas, path, Color::from_rgba8(255, 255, 255, 235));
}

/// Hands `READINGS` to the panel at `hwnd`.
fn post_readings(hwnd: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_READ, WPARAM(0), LPARAM(0));
    }
}

/// The computer's Wi-Fi and Bluetooth radios, and whether each is on.
fn radios() -> Radios {
    let mut found = Radios::default();
    let Ok(list) = Radio::GetRadiosAsync().and_then(|op| op.join()) else {
        return found;
    };
    for i in 0..list.Size().unwrap_or(0) {
        let Ok(radio) = list.GetAt(i) else { continue };
        let on = radio.State().is_ok_and(|state| state == RadioState::On);
        match radio.Kind() {
            Ok(RadioKind::WiFi) => found.wifi = Some(found.wifi.unwrap_or(false) || on),
            Ok(RadioKind::Bluetooth) => {
                found.bluetooth = Some(found.bluetooth.unwrap_or(false) || on)
            }
            _ => {}
        }
    }
    found
}

/// Reads the radios on another thread and tells the panel at `hwnd`.
fn read_radios(hwnd: HWND) {
    let hwnd = hwnd.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let found = radios();
        if let Ok(mut readings) = READINGS.lock() {
            readings.radios = Some(found);
        }
        post_readings(hwnd);
    });
}

/// Turns every radio of `kind` on or off, then reads them all again for the panel at `hwnd`.
fn set_radio(hwnd: HWND, kind: RadioKind, on: bool) {
    let hwnd = hwnd.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _ = Radio::RequestAccessAsync().and_then(|op| op.join());
        if let Ok(list) = Radio::GetRadiosAsync().and_then(|op| op.join()) {
            let state = if on { RadioState::On } else { RadioState::Off };
            for i in 0..list.Size().unwrap_or(0) {
                let Ok(radio) = list.GetAt(i) else { continue };
                if radio.Kind().is_ok_and(|k| k == kind) {
                    let _ = radio.SetStateAsync(state).and_then(|op| op.join());
                }
            }
        }
        let found = radios();
        if let Ok(mut readings) = READINGS.lock() {
            readings.radios = Some(found);
        }
        post_readings(hwnd);
    });
}

/// A physical monitor, with the screen it shows and whether that's the main one.
struct Monitor {
    physical: PHYSICAL_MONITOR,
    screen: RECT,
    main: bool,
}

/// Every physical monitor attached, for `f` to use; they're let go afterwards.
fn with_monitors<R>(f: impl FnOnce(&[Monitor]) -> R) -> R {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> windows::core::BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
        list.push(monitor);
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut handles as *mut _ as isize),
        );
    }
    let mut monitors = Vec::new();
    for handle in handles {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = unsafe { GetMonitorInfoW(handle, &mut info) };
        let mut count = 0;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(handle, &mut count) }.is_err()
            || count == 0
        {
            continue;
        }
        let mut found = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(handle, &mut found) }.is_ok() {
            monitors.extend(found.into_iter().map(|physical| Monitor {
                physical,
                screen: info.rcMonitor,
                // MONITORINFOF_PRIMARY
                main: info.dwFlags & 1 != 0,
            }));
        }
    }
    let result = f(&monitors);
    let physical: Vec<PHYSICAL_MONITOR> = monitors.iter().map(|m| m.physical).collect();
    if !physical.is_empty() {
        let _ = unsafe { DestroyPhysicalMonitors(&physical) };
    }
    result
}

/// A monitor's brightness range and where it is now, if it answers.
fn brightness_of(monitor: &Monitor) -> Option<(u32, u32, u32)> {
    let (mut low, mut now, mut high) = (0, 0, 0);
    let answered = unsafe {
        GetMonitorBrightness(
            monitor.physical.hPhysicalMonitor,
            &mut low,
            &mut now,
            &mut high,
        )
    } != 0;
    (answered && high > low).then_some((low, now, high))
}

/// Names for displays on `screens` (each one's screen, and whether it's the main one): just
/// "Display" for one; otherwise the main one is "Main Display" and the rest are named for
/// where they sit beside it, numbered if two would share a name.
fn display_names(screens: &[(RECT, bool)]) -> Vec<String> {
    if screens.len() == 1 {
        return vec!["Display".to_owned()];
    }
    let centre = |r: &RECT| ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let main = screens
        .iter()
        .find(|(_, main)| *main)
        .map_or((0, 0), |(r, _)| centre(r));
    let names: Vec<&str> = screens
        .iter()
        .map(|(r, is_main)| {
            let (x, y) = centre(r);
            let (dx, dy) = (x - main.0, y - main.1);
            match () {
                _ if *is_main => "Main Display",
                _ if dx.abs() >= dy.abs() && dx < 0 => "Left Display",
                _ if dx.abs() >= dy.abs() => "Right Display",
                _ if dy < 0 => "Upper Display",
                _ => "Lower Display",
            }
        })
        .collect();
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            if names.iter().filter(|n| *n == name).count() == 1 {
                name.to_string()
            } else {
                let nth = names[..=i].iter().filter(|n| *n == name).count();
                format!("{name} {nth}")
            }
        })
        .collect()
}

/// Every monitor whose brightness can be set, left to right. Monitors answer over their
/// cable (DDC/CI), which takes a moment, and some don't answer at all.
fn displays() -> Vec<Display> {
    let found: Vec<(usize, RECT, bool, f32)> = with_monitors(|monitors| {
        monitors
            .iter()
            .enumerate()
            .filter_map(|(index, monitor)| {
                let (low, now, high) = brightness_of(monitor)?;
                let level = now.saturating_sub(low) as f32 / (high - low) as f32;
                Some((index, monitor.screen, monitor.main, level.clamp(0.0, 1.0)))
            })
            .collect()
    });
    let screens: Vec<(RECT, bool)> = found.iter().map(|f| (f.1, f.2)).collect();
    let mut displays: Vec<(i32, Display)> = found
        .iter()
        .zip(display_names(&screens))
        .map(|(&(index, screen, _, level), name)| (screen.left, Display { index, name, level }))
        .collect();
    displays.sort_by_key(|(left, display)| (*left, display.index));
    displays.into_iter().map(|(_, display)| display).collect()
}

/// Reads the brightness on another thread and tells the panel at `hwnd`.
fn read_brightness(hwnd: HWND) {
    let hwnd = hwnd.0 as usize;
    std::thread::spawn(move || {
        let found = displays();
        if let Ok(mut readings) = READINGS.lock() {
            readings.brightness = Some(found);
        }
        post_readings(hwnd);
    });
}

/// The brightness waiting to be set for each monitor (by its index), and whether a thread
/// is setting it.
static WANTED_BRIGHTNESS: Mutex<Vec<(usize, f32)>> = Mutex::new(Vec::new());
static SETTING_BRIGHTNESS: AtomicBool = AtomicBool::new(false);

/// Sets the monitor at `index` to `value`, from 0 to 1. Setting takes a while, so a slider
/// dragged quickly only sends the latest value once the last one is done.
fn set_brightness(index: usize, value: f32) {
    if let Ok(mut wanted) = WANTED_BRIGHTNESS.lock() {
        wanted.retain(|(i, _)| *i != index);
        wanted.push((index, value));
    }
    if SETTING_BRIGHTNESS.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        loop {
            let next = WANTED_BRIGHTNESS
                .lock()
                .map(|mut w| std::mem::take(&mut *w))
                .unwrap_or_default();
            if next.is_empty() {
                SETTING_BRIGHTNESS.store(false, Ordering::Release);
                // A value may have come in just before the flag went down.
                let more = WANTED_BRIGHTNESS.lock().is_ok_and(|w| !w.is_empty());
                if more && !SETTING_BRIGHTNESS.swap(true, Ordering::AcqRel) {
                    continue;
                }
                return;
            }
            with_monitors(|monitors| {
                for (index, value) in next {
                    let Some(monitor) = monitors.get(index) else {
                        continue;
                    };
                    if let Some((low, _, high)) = brightness_of(monitor) {
                        let level = low + ((high - low) as f32 * value).round() as u32;
                        unsafe { SetMonitorBrightness(monitor.physical.hPhysicalMonitor, level) };
                    }
                }
            });
        }
    });
}

/// Runs `f` on the panel's state, if it's showing; never while it's already borrowed.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn control_proc(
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
                if let Some(slider) = s.dragging {
                    s.slide(slider, x);
                    return;
                }
                let hovered = s.target_at(x, y);
                if hovered != s.hovered {
                    s.hovered = hovered;
                    s.draw();
                }
            });
            LRESULT(0)
        }
        // A press off the panel puts it away; on a slider it starts a drag.
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = point();
            with(|s| {
                if !s.on_panel(x, y) {
                    s.done = true;
                    return;
                }
                if message == WM_LBUTTONDOWN
                    && let Some(slider @ (Target::Brightness(_) | Target::Volume)) =
                        s.target_at(x, y)
                {
                    s.dragging = Some(slider);
                    s.slide(slider, x);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if s.dragging.take().is_some() {
                    return;
                }
                if let Some(target) = s.target_at(x, y) {
                    s.click(target);
                }
            });
            LRESULT(0)
        }
        WM_READ => {
            with(|s| s.take_readings());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == REFRESH_TIMER => {
            with(|s| s.refresh());
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            with(|s| s.done = true);
            LRESULT(0)
        }
        // Something else took the mouse (a menu, a switch of apps): put the panel away.
        WM_CAPTURECHANGED if lparam.0 as isize != hwnd.0 as isize => {
            with(|s| s.done = true);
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
            lpfnWndProc: Some(control_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniControlCenter"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(levels: &[f32], now: Option<NowPlaying>) -> State {
        let screens: Vec<(RECT, bool)> = (0..levels.len())
            .map(|i| {
                let left = i as i32 * 1920;
                (
                    RECT {
                        left,
                        top: 0,
                        right: left + 1920,
                        bottom: 1080,
                    },
                    i == 0,
                )
            })
            .collect();
        let mut state = State {
            hwnd: HWND::default(),
            scale: 1.0,
            surface: None,
            position: POINT::default(),
            size: (0, 0),
            targets: Vec::new(),
            hovered: None,
            dragging: None,
            info: Info {
                network: Network::Wired,
                wifi_name: None,
            },
            radios: Some(Radios {
                wifi: None,
                bluetooth: Some(true),
            }),
            displays: levels
                .iter()
                .zip(display_names(&screens))
                .enumerate()
                .map(|(index, (&level, name))| Display { index, name, level })
                .collect(),
            volume: Some(Volume {
                level: 0.4,
                muted: false,
            }),
            now,
            anchor: POINT { x: 1900, y: 28 },
            done: false,
            after: None,
        };
        state.lay_out();
        state
    }

    #[test]
    fn tiles_come_and_go_with_what_the_computer_has() {
        let bare = panel(&[], None);
        assert!(bare.area(Target::Brightness(0)).is_none());
        assert!(bare.area(Target::PlayPause).is_none());
        assert!(bare.area(Target::Volume).is_some());
        let full = panel(
            &[0.5],
            Some(NowPlaying {
                title: "Song".into(),
                artist: "Band".into(),
                app: String::new(),
                playing: true,
            }),
        );
        assert!(full.area(Target::Brightness(0)).is_some());
        assert!(full.area(Target::Brightness(1)).is_none());
        let two = panel(&[0.5, 0.2], None);
        assert!(two.area(Target::Brightness(1)).is_some());
        assert!(full.area(Target::PlayPause).is_some());
        assert!(full.size.1 > bare.size.1, "more tiles make a taller panel");
    }

    #[test]
    fn a_switch_is_found_before_its_row_and_sliders_run_end_to_end() {
        let state = panel(&[0.5], None);
        let switch = state.area(Target::WifiSwitch).unwrap();
        let (cx, cy) = centre(&switch);
        assert_eq!(
            state.target_at(cx as i32, cy as i32),
            Some(Target::WifiSwitch)
        );
        let row = state.area(Target::WifiRow).unwrap();
        assert_eq!(
            state.target_at(row.right - 5, cy as i32),
            Some(Target::WifiRow)
        );
        let slider = state.area(Target::Volume).unwrap();
        assert_eq!(
            state.slider_value(Target::Volume, slider.left - 50),
            Some(0.0)
        );
        assert_eq!(
            state.slider_value(Target::Volume, slider.right + 50),
            Some(1.0)
        );
    }

    /// Draws the panel on a plain backdrop, for a look.
    #[test]
    #[ignore = "writes control-center.png"]
    fn preview() {
        let mut state = panel(
            &[0.7, 0.3],
            Some(NowPlaying {
                title: "A rather long song title that goes on".into(),
                artist: "Some Band".into(),
                app: String::new(),
                playing: true,
            }),
        );
        state.hovered = Some(Target::BluetoothRow);
        let image = state.render().unwrap();
        let mut sheet = Pixmap::new(image.width(), image.height()).unwrap();
        sheet.fill(Color::from_rgba8(150, 156, 160, 255));
        blit(&mut sheet, &image, 0.0, 0.0, 1.0);
        sheet.save_png("control-center.png").unwrap();
    }

    /// Reads this computer's radios and brightness, to see what the panel would find.
    #[test]
    #[ignore = "reads this PC's hardware"]
    fn read_this_pc() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        println!("radios: {:?}", radios());
        println!("displays: {:?}", displays());
    }

    fn screen(left: i32, top: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + 1920,
            bottom: top + 1080,
        }
    }

    #[test]
    fn displays_are_named_for_where_they_sit() {
        assert_eq!(display_names(&[(screen(0, 0), true)]), ["Display"]);
        assert_eq!(
            display_names(&[(screen(0, 0), true), (screen(-1920, 0), false)]),
            ["Main Display", "Left Display"]
        );
        assert_eq!(
            display_names(&[
                (screen(0, 0), true),
                (screen(1920, 0), false),
                (screen(3840, 0), false),
                (screen(0, -1080), false),
            ]),
            [
                "Main Display",
                "Right Display 1",
                "Right Display 2",
                "Upper Display"
            ]
        );
    }
}
