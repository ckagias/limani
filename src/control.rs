//! Control Center, as on macOS: a panel under the menu bar laid out as macOS Tahoe's, on a
//! grid four round buttons wide. Wi-Fi, Bluetooth and Nearby Sharing down the left, what's
//! playing beside them, Task View, Screen Mirroring, Dark Mode, Screenshot and Do Not
//! Disturb below, then each display's brightness and the sound volume. Edit Controls, under
//! the panel, adds, removes and moves them (see `control_layout`). `show` runs until the
//! panel is put away (a click elsewhere, Esc, or another app coming to the front).
//!
//! The radios and the monitors' brightness are slow to read and set, so that happens on other
//! threads, which post `WM_READ` to the panel when they have an answer.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tiny_skia::{BlendMode, Color, LineCap, Paint, PathBuilder, Pixmap, Stroke};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, HWND_BROADCAST, PostMessageW, SMTO_ABORTIFHUNG, SWP_SHOWWINDOW,
    SendMessageTimeoutW, SetForegroundWindow, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_SETTINGCHANGE,
    WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

use crate::control_layout::{self, Controls, Kind, default_controls};
use crate::focus::State as FocusState;
use crate::media::{self, NowPlaying};
use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::render::{blit, circle, fill_rounded, paint};
use crate::status::{self, Network, Volume};
use crate::surface::Surface;
use crate::text;

/// What the menu bar already knows when the panel opens.
pub struct Info {
    pub network: Network,
    /// The Wi-Fi network the computer is on.
    pub wifi_name: Option<String>,
    /// The controls to show, in order.
    pub controls: Controls,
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
    NearbySharing,
    TaskView,
    ScreenMirroring,
    DarkMode,
    QuickSettings,
    Screenshot,
    FocusSwitch,
    FocusRow,
    /// The brightness slider of the display at this place in `State::displays`.
    Brightness(usize),
    Volume,
    Previous,
    PlayPause,
    Next,
    /// The button under the panel that starts editing.
    Edit,
    /// The buttons that end it, and put the controls back as they came.
    Done,
    Reset,
    /// The way back from Nearby Sharing's choices, a choice (as in `State::sharing`), and
    /// its settings page.
    Back,
    Share(u32),
    SharingSettings,
    /// A control's remove badge, and the button that adds a removed one back.
    Remove(Kind),
    Add(Kind),
}

impl Target {
    /// Whether it's one of the buttons of editing, which are all that answer while editing.
    fn edits(self) -> bool {
        matches!(
            self,
            Target::Done | Target::Reset | Target::Remove(_) | Target::Add(_)
        )
    }
}

/// What to do once the panel is put away.
#[derive(Clone, Copy, Debug, PartialEq)]
enum After {
    Open(PCWSTR),
    WinKey(u8),
    Screenshot,
}

/// Draws a button's picture: centre, scale and colour.
type Icon = fn(&mut Pixmap, f32, f32, f32, Color);

struct State {
    hwnd: HWND,
    /// The screen's scale, or less where the panel wouldn't fit below the menu bar.
    scale: f32,
    /// The screen's scale.
    full_scale: f32,
    /// What the button went down on: it's clicked only if let go there too.
    pressed: Option<Target>,
    surface: Option<Surface>,
    position: POINT,
    size: (i32, i32),
    targets: Vec<(Target, RECT)>,
    /// Each tile: where it is in the window, its corners' radius, and what lights it up.
    tiles: Vec<Tile>,
    hovered: Option<Target>,
    /// The slider being dragged.
    dragging: Option<Target>,
    info: Info,
    /// Do Not Disturb; None until read, or where Windows won't say.
    focus: Option<crate::focus::State>,
    /// None until read.
    radios: Option<Radios>,
    /// Windows is in its dark mode.
    windows_dark: bool,
    /// Who Nearby Sharing takes files from: 0 off, 1 the user's own devices, 2 everyone.
    sharing: u32,
    /// The tile with what's playing, in the window, while it's shown.
    music: Option<[f32; 4]>,
    /// Where each control shown is, in the window.
    placed: Vec<(Kind, [f32; 4])>,
    /// The controls are being added, removed and moved.
    editing: bool,
    /// Nearby Sharing's choices are showing in the controls' place.
    sharing_open: bool,
    /// The control being dragged to another place.
    moving: Option<Kind>,
    /// The control it last changed places with, until the pointer is off it: without this
    /// they would swap back and forth.
    swapped: Option<Kind>,
    /// The monitors whose brightness can be set, left to right; empty until read, and when
    /// none can.
    displays: Vec<Display>,
    volume: Option<Volume>,
    now: Option<NowPlaying>,
    anchor: POINT,
    done: bool,
    after: Option<After>,
    /// A glass under each tile, as macOS's Control Center has no panel behind them.
    glasses: Vec<crate::glass::Glass>,
    /// It opened over an app: every tile's glass is flat.
    flat: bool,
    /// What was on the screen where the panel opened, which its tiles bend.
    behind: Option<crate::lens::Picture>,
}

#[derive(Clone, Copy)]
struct Tile {
    area: [f32; 4],
    radius: f32,
    /// The target that lights the whole tile when the pointer is on it.
    lit_by: Option<Target>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The room around and between the tiles, and room for the panel's shadow.
const PAD: f32 = 12.0;
/// A round button's size, which is also a pill's height: the grid is four of them wide.
const UNIT: f32 = 64.0;
const PANEL_W: f32 = 4.0 * UNIT + 5.0 * PAD;
const SLIDER_TILE_H: f32 = 62.0;
const TILE_RADIUS: f32 = 22.0;
const MARGIN: f32 = 20.0;
/// How far the panel stays from the screen's right edge, which puts its tiles 16 from it, as
/// on macOS.
const EDGE: f32 = 4.0;

/// How the panel was left.
#[derive(Clone, Copy, PartialEq)]
pub enum Left {
    /// Put away, with nothing else to come.
    Closed,
    /// Something of Windows' was opened from it, which has the keyboard now.
    Opened,
    /// By the screenshot button: the caller takes the screenshot, once nothing of the panel or
    /// its menu bar highlight is left to be in the picture.
    Screenshot,
}

/// The height of the buttons of editing.
const BUTTON_H: f32 = 30.0;
/// The button that starts editing, Notification Center's too: small, as macOS's, and only
/// as wide as its words and the room at their ends.
pub const EDIT_H: f32 = 23.0;
pub const EDIT_TEXT: f32 = 11.0;
const EDIT_END: f32 = 11.0;

/// How wide the button that starts editing is with `words` on it, at screen scale `s`.
pub fn edit_width(words: &str, s: f32) -> f32 {
    let style = text::Style {
        size: EDIT_TEXT * s,
        bold: true,
    };
    let used = text::render(words, &style, 1024).map_or(0, |(_, used)| used);
    used as f32 + 2.0 * EDIT_END * s
}
/// A remove badge's radius.
const BADGE: f32 = 9.0;
/// A row of Nearby Sharing's choices, the room above and below them all, and the gap with a
/// line across it before the settings row.
const ROW_H: f32 = 34.0;
const CARD_END: f32 = 8.0;
const LINE_GAP: f32 = 9.0;
/// Nearby Sharing's choices, by the number Windows keeps for each.
const SHARING: [&str; 3] = ["Off", "My devices only", "Everyone nearby"];

/// Shows the panel until it's put away, and says how it was left and which controls it has
/// then. As on macOS, it hangs at
/// the right end of the menu bar whichever item opened it: `anchor` says which screen's, and
/// where the bar ends.
pub fn show(anchor: POINT, info: Info) -> (Left, Controls) {
    let mut controls = info.controls;
    if STATE.with_borrow(|s| s.is_some()) {
        return (Left::Closed, controls);
    }
    register_class();
    let scale = crate::shell::primary_scale();
    let Ok(hwnd) = crate::win::popup(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        w!("LimaniControlCenter"),
        w!("Control Center"),
    ) else {
        return (Left::Closed, controls);
    };
    if let Ok(mut readings) = READINGS.lock() {
        *readings = Readings::default();
    }
    let mut state = State {
        hwnd,
        scale,
        full_scale: scale,
        pressed: None,
        surface: None,
        position: POINT::default(),
        size: (0, 0),
        targets: Vec::new(),
        tiles: Vec::new(),
        hovered: None,
        dragging: None,
        info,
        radios: None,
        windows_dark: crate::theme::windows_dark(),
        sharing: nearby_sharing(),
        focus: focus_seen(),
        music: None,
        placed: Vec::new(),
        editing: false,
        sharing_open: false,
        moving: None,
        swapped: None,
        displays: Vec::new(),
        volume: status::volume(),
        now: media::now_playing(),
        anchor,
        done: false,
        after: None,
        glasses: Vec::new(),
        flat: false,
        behind: None,
    };
    state.lay_out();
    // Before anything of the panel shows. It grows downwards as readings come in, so the
    // picture reaches the bottom of the screen.
    if crate::lens::on() {
        let m = state.px(MARGIN) as i32;
        state.flat = crate::lens::over_app(RECT {
            left: state.position.x + m,
            top: state.position.y + m,
            right: state.position.x + state.size.0 - m,
            bottom: state.position.y + state.size.1 - m,
        });
        state.take_picture();
    }
    state.draw();
    crate::win::raise(hwnd, SWP_SHOWWINDOW);
    for glass in &state.glasses {
        glass.restack(hwnd);
    }
    STATE.with_borrow_mut(|s| *s = Some(state));
    read_radios(hwnd);
    read_brightness(hwnd);
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        // Every click comes here, so one outside the panel puts it away.
        SetCapture(hwnd);
        crate::win::start_timer(hwnd, REFRESH_TIMER, REFRESH_MS);
    }
    loop {
        if STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done)) {
            break;
        }
        if !crate::win::pump() {
            break;
        }
    }
    // Take the state away first: destroying the window sends it messages.
    let after = STATE.with_borrow_mut(|s| {
        s.take().and_then(|s| {
            controls = s.info.controls;
            s.after
        })
    });
    unsafe {
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    match after {
        Some(After::Open(target)) => crate::shell::open(target),
        Some(After::WinKey(key)) => crate::shell::press_win_key(key),
        Some(After::Screenshot) => return (Left::Screenshot, controls),
        None => return (Left::Closed, controls),
    }
    (Left::Opened, controls)
}

/// Closes Control Center if it's open; says whether it was.
pub fn put_away() -> bool {
    with(|s| s.done = true).is_some()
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

    /// Whether there is anything to show for `kind` on this computer.
    fn has(&self, kind: Kind) -> bool {
        match kind {
            Kind::Display => !self.displays.is_empty(),
            Kind::Sound => self.volume.is_some(),
            _ => true,
        }
    }

    /// Works out where every tile goes and where the window sits. Called again when the
    /// panel gains or loses a tile.
    fn lay_out(&mut self) {
        self.scale = self.full_scale;
        self.arrange();
        // Too tall for the screen, as on a small one while editing: everything smaller.
        let room = (crate::shell::screen_at(self.anchor).monitor.bottom - self.anchor.y) as f32;
        let tall = self.size.1 as f32 - 2.0 * self.px(MARGIN) + self.px(PAD);
        if tall > room && room > 0.0 {
            self.scale *= room / tall;
            self.arrange();
        }
    }

    /// Lays everything out at the present scale.
    fn arrange(&mut self) {
        if self.sharing_open {
            return self.lay_out_sharing();
        }
        let m = self.px(MARGIN);
        let pad = self.px(PAD);
        let width = self.px(PANEL_W);
        let unit = self.px(UNIT);
        let wide = 2.0 * unit + pad;
        let round = unit / 2.0;
        let corner = self.px(TILE_RADIUS);
        let mut targets = Vec::new();
        let mut tiles = Vec::new();
        let mut tile = |area: [f32; 4], radius: f32, lit_by: Option<Target>| {
            tiles.push(Tile {
                area,
                radius,
                lit_by,
            });
        };

        // The controls, each in the first free place of the grid.
        let kinds: Vec<Kind> = self
            .info
            .controls
            .shown()
            .iter()
            .copied()
            .filter(|&kind| self.has(kind))
            .collect();
        let spans: Vec<(usize, usize)> = kinds
            .iter()
            .map(|&kind| match kind {
                Kind::Display => (control_layout::COLUMNS, self.displays.len()),
                _ => kind.span(),
            })
            .collect();
        let places = control_layout::pack(&spans);
        // A slider's row is a little lower than the others.
        let rows = places
            .iter()
            .zip(&spans)
            .map(|(&(_, row), &(_, tall))| row + tall)
            .max()
            .unwrap_or(0);
        let mut heights = vec![unit; rows];
        for ((&kind, &(_, row)), &(_, tall)) in kinds.iter().zip(&places).zip(&spans) {
            if matches!(kind, Kind::Display | Kind::Sound) {
                heights[row..row + tall].fill(self.px(SLIDER_TILE_H));
            }
        }
        let column = |i: usize| m + pad + i as f32 * (unit + pad);
        let row = |i: usize| m + pad + heights[..i].iter().map(|h| h + pad).sum::<f32>();

        let disc = self.px(36.0);
        let mut music = None;
        let mut placed = Vec::new();
        for ((&kind, &(at_column, at_row)), &(across, down)) in
            kinds.iter().zip(&places).zip(&spans)
        {
            let (x, y) = (column(at_column), row(at_row));
            let size = [
                across as f32 * (unit + pad) - pad,
                row(at_row + down) - pad - y,
            ];
            let area = [x, y, size[0], size[1]];
            placed.push((kind, area));
            let whole = rect(x, y, size[0], size[1]);
            // A pill: its round switch comes before the rest of it.
            let mut pill = |switch: Option<Target>, target: Target| {
                if let Some(switch) = switch {
                    let (x, y) = (x + self.px(14.0), y + (unit - disc) / 2.0);
                    targets.push((switch, rect(x, y, disc, disc)));
                }
                targets.push((target, whole));
                tile(area, round, Some(target));
            };
            match kind {
                Kind::Wifi => pill(Some(Target::WifiSwitch), Target::WifiRow),
                Kind::Bluetooth => pill(Some(Target::BluetoothSwitch), Target::BluetoothRow),
                Kind::Nearby => pill(None, Target::NearbySharing),
                Kind::Focus => pill(Some(Target::FocusSwitch), Target::FocusRow),
                Kind::TaskView => pill(None, Target::TaskView),
                Kind::Mirroring => pill(None, Target::ScreenMirroring),
                Kind::DarkMode => pill(None, Target::DarkMode),
                Kind::Screenshot => pill(None, Target::Screenshot),
                Kind::QuickSettings => pill(None, Target::QuickSettings),
                // What's playing, two rows tall, with its buttons while something is.
                Kind::Music => {
                    music = Some(area);
                    tile(area, corner, None);
                    if self.now.is_some() {
                        let button = self.px(34.0);
                        let top = y + self.px(112.0) - button / 2.0;
                        let previous = [Target::Previous, Target::PlayPause, Target::Next];
                        for (i, target) in previous.into_iter().enumerate() {
                            let x =
                                x + wide / 2.0 + (i as f32 - 1.0) * self.px(41.0) - button / 2.0;
                            targets.push((target, rect(x, top, button, button)));
                        }
                    }
                }
                // A thin track between its two pictures, on a wide tile.
                Kind::Display | Kind::Sound => {
                    let sliders: Vec<Target> = if kind == Kind::Sound {
                        vec![Target::Volume]
                    } else {
                        (0..self.displays.len()).map(Target::Brightness).collect()
                    };
                    for (i, slider) in sliders.into_iter().enumerate() {
                        let (top, cy) = (row(at_row + i), row(at_row + i) + self.px(42.0));
                        targets.push((
                            slider,
                            rect(
                                x + self.px(36.0),
                                cy - self.px(11.0),
                                size[0] - self.px(72.0),
                                self.px(22.0),
                            ),
                        ));
                        tile([x, top, size[0], self.px(SLIDER_TILE_H)], corner, None);
                    }
                }
            }
        }

        // Under them: the button that starts editing, or what editing offers.
        let mut top = row(rows);
        let button = self.px(BUTTON_H);
        if self.editing {
            let hidden: Vec<Kind> = self
                .info
                .controls
                .hidden()
                .into_iter()
                .filter(|&kind| self.has(kind))
                .collect();
            for pair in hidden.chunks(2) {
                for (i, &kind) in pair.iter().enumerate() {
                    let area = [column(2 * i), top, wide, button];
                    targets.push((Target::Add(kind), rect(area[0], top, wide, button)));
                    tile(area, button / 2.0, Some(Target::Add(kind)));
                }
                top += button + pad;
            }
            for (i, target) in [Target::Reset, Target::Done].into_iter().enumerate() {
                let area = [column(2 * i), top, wide, button];
                targets.push((target, rect(area[0], top, wide, button)));
                tile(area, button / 2.0, Some(target));
            }
            top += button + pad;
            for &(kind, [x, y, ..]) in &placed {
                let r = self.px(BADGE);
                // A little past the badge, so it's easy to press.
                let reach = r + self.px(3.0);
                let area = rect(x + r - reach, y + r - reach, 2.0 * reach, 2.0 * reach);
                targets.push((Target::Remove(kind), area));
            }
        } else {
            let (narrow, low) = (edit_width("Edit Controls", self.scale), self.px(EDIT_H));
            let area = [(m + (width - narrow) / 2.0).round(), top, narrow, low];
            targets.push((Target::Edit, rect(area[0], top, narrow, low)));
            tile(area, low / 2.0, Some(Target::Edit));
            top += low + pad;
        }

        (self.targets, self.tiles, self.music, self.placed) = (targets, tiles, music, placed);
        self.place(top);
    }

    /// Nearby Sharing's choices, on one tile in the controls' place.
    fn lay_out_sharing(&mut self) {
        let m = self.px(MARGIN);
        let pad = self.px(PAD);
        let left = m + pad;
        let full = self.px(PANEL_W) - 2.0 * pad;
        let row = self.px(ROW_H);
        let mut y = m + pad + self.px(CARD_END);
        let mut targets = Vec::new();
        let rows = [Target::Back]
            .into_iter()
            .chain((0..SHARING.len() as u32).map(Target::Share))
            .chain([Target::SharingSettings]);
        for target in rows {
            if target == Target::SharingSettings {
                y += self.px(LINE_GAP);
            }
            targets.push((target, rect(left, y, full, row)));
            y += row;
        }
        let height = y + self.px(CARD_END) - (m + pad);
        self.tiles = vec![Tile {
            area: [left, m + pad, full, height],
            radius: self.px(TILE_RADIUS),
            lit_by: None,
        }];
        (self.targets, self.music, self.placed) = (targets, None, Vec::new());
        self.place(m + pad + height + pad);
    }

    /// Sizes the window to tiles that end at `top` less the room between them, and places it.
    fn place(&mut self, top: f32) {
        let m = self.px(MARGIN);
        let pad = self.px(PAD);
        let width = self.px(PANEL_W);
        let height = top.max(m + 2.0 * pad) + m;
        self.size = ((width + 2.0 * m).round() as i32, height.round() as i32);

        let screen = crate::shell::screen_at(self.anchor).monitor;
        let left = screen.right - self.size.0 + (m - self.px(EDGE)).round() as i32;
        self.position = POINT {
            x: left.max(screen.left - m.round() as i32),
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

    /// The control under `(x, y)`.
    fn control_at(&self, x: i32, y: i32) -> Option<Kind> {
        let (x, y) = (x as f32, y as f32);
        self.placed
            .iter()
            .find(|(_, [left, top, w, h])| x >= *left && x < left + w && y >= *top && y < top + h)
            .map(|(kind, _)| *kind)
    }

    /// Takes hold of the control under `(x, y)`, to move it.
    fn start_moving(&mut self, x: i32, y: i32) {
        self.moving = self.control_at(x, y);
        self.swapped = None;
        if self.moving.is_some() {
            self.draw();
        }
    }

    /// Moves the held control to the place under `(x, y)`; below them all, to the end.
    fn move_over(&mut self, x: i32, y: i32) {
        let Some(moving) = self.moving else { return };
        let before = self.info.controls;
        match self.control_at(x, y) {
            Some(over) if over == moving => self.swapped = None,
            Some(over) if self.swapped != Some(over) => {
                self.info.controls.move_to(moving, over);
                self.swapped = Some(over);
            }
            Some(_) => {}
            None => {
                let bottom = self
                    .placed
                    .iter()
                    .map(|(_, a)| a[1] + a[3])
                    .fold(0.0, f32::max);
                if y as f32 >= bottom {
                    self.info.controls.move_to_end(moving);
                }
            }
        }
        if self.info.controls != before {
            self.lay_out();
            self.draw();
        }
    }

    /// Shows Nearby Sharing's choices, or goes back to the controls.
    fn show_sharing(&mut self, open: bool) {
        self.sharing_open = open;
        self.hovered = None;
        self.lay_out();
        self.draw();
    }

    /// Starts or ends editing.
    fn set_editing(&mut self, editing: bool) {
        self.editing = editing;
        self.moving = None;
        self.hovered = None;
        self.lay_out();
        self.draw();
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
            .filter(|(t, _)| !self.editing || t.edits())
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
        let (from, to) = (area.left as f32, area.right as f32);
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
        // The radios are read as the panel opens: a switch clicked before they're known has
        // nothing to switch, and isn't a sign that there is no radio.
        if self.radios.is_none() && matches!(target, Target::WifiSwitch | Target::BluetoothSwitch) {
            return;
        }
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
            Target::FocusSwitch => match self.focus {
                Some(state @ (FocusState::Off | FocusState::On)) => {
                    let on = state == FocusState::Off;
                    crate::devices::set_focus(on);
                    self.focus = Some(if on { FocusState::On } else { FocusState::Off });
                }
                // Held by a rule, or Windows won't say: its own switch is in the
                // notification centre.
                _ => self.close_then(After::WinKey(b'N')),
            },
            Target::FocusRow => self.close_then(After::Open(w!("ms-settings:notifications"))),
            Target::QuickSettings => self.close_then(After::WinKey(b'A')),
            Target::Screenshot => self.close_then(After::Screenshot),
            Target::BluetoothRow => self.close_then(After::Open(w!("ms-settings:bluetooth"))),
            Target::NearbySharing => return self.show_sharing(true),
            Target::Back => return self.show_sharing(false),
            Target::Share(who) => {
                set_nearby_sharing(who);
                self.sharing = nearby_sharing();
                return self.show_sharing(false);
            }
            Target::SharingSettings => self.close_then(After::Open(w!("ms-settings:crossdevice"))),
            // Win+Tab.
            Target::TaskView => self.close_then(After::WinKey(0x09)),
            // Windows' own Cast panel.
            Target::ScreenMirroring => self.close_then(After::WinKey(b'K')),
            Target::DarkMode => {
                self.windows_dark = !self.windows_dark;
                set_windows_dark(self.hwnd, self.windows_dark);
            }
            Target::PlayPause => {
                media::send(media::Command::PlayPause);
                if let Some(now) = &mut self.now {
                    now.playing = !now.playing;
                }
            }
            Target::Next => media::send(media::Command::Next),
            Target::Previous => media::send(media::Command::Previous),
            Target::Brightness(_) | Target::Volume => {}
            Target::Edit => return self.set_editing(true),
            Target::Done => return self.set_editing(false),
            Target::Reset => {
                self.info.controls = default_controls();
                self.lay_out();
            }
            Target::Remove(kind) => {
                self.info.controls.remove(kind);
                self.lay_out();
            }
            Target::Add(kind) => {
                self.info.controls.add(kind);
                self.lay_out();
            }
        }
        self.draw();
    }

    fn close_then(&mut self, after: After) {
        self.after = Some(after);
        self.done = true;
    }

    /// Takes the picture of what's behind the panel, which the glass bends; none over an app,
    /// where it's flat.
    fn take_picture(&mut self) {
        let area = crate::lens::widened(RECT {
            left: self.position.x,
            top: self.position.y,
            right: self.position.x + self.size.0,
            bottom: crate::shell::screen_at(self.anchor).monitor.bottom,
        });
        self.behind = if self.flat {
            None
        } else {
            crate::lens::behind(area, crate::lens::TILE)
        };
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
        // Light and dark changed while it was open: the glass's picture is tinted for the other.
        if self
            .behind
            .as_ref()
            .is_some_and(crate::lens::Picture::outdated)
        {
            self.take_picture();
        }
        self.windows_dark = crate::theme::windows_dark();
        self.sharing = nearby_sharing();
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
        // It can be switched elsewhere while the panel is open.
        let focus = focus_seen();
        if focus != self.focus {
            self.focus = focus;
            self.draw();
        }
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

    fn draw(&mut self) {
        let Some(surface) = &self.surface else { return };
        if let Some(mut canvas) = self.render() {
            if let Some(behind) = &self.behind {
                for tile in &self.tiles {
                    let [left, top, width, height] = tile.area;
                    let bar = crate::glass::Bar {
                        left,
                        top,
                        width,
                        height,
                        radius: tile.radius,
                    };
                    let style = crate::lens::TILE;
                    crate::lens::paint(&mut canvas, behind, self.position, &bar, style, self.scale);
                }
            }
            surface.present(self.hwnd, &canvas, self.position);
            let size = (canvas.width(), canvas.height());
            while self.glasses.len() < self.tiles.len() {
                self.glasses
                    .push(crate::glass::Glass::new(crate::glass::TILE));
            }
            for (i, glass) in self.glasses.iter_mut().enumerate() {
                match self.tiles.get(i) {
                    Some(tile) => {
                        let [left, top, width, height] = tile.area;
                        let bar = crate::glass::Bar {
                            left,
                            top,
                            width,
                            height,
                            radius: tile.radius,
                        };
                        glass.set_flat(self.flat);
                        glass.sync_panel(self.hwnd, self.position, size, bar);
                    }
                    None => glass.hide(),
                }
            }
        }
    }

    fn render(&self) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(self.size.0 as u32, self.size.1 as u32)?;
        let s = self.scale;
        let m = self.px(MARGIN);
        let (w, h) = (self.size.0 as f32 - 2.0 * m, self.size.1 as f32 - 2.0 * m);
        let canvas_ref = &mut canvas;

        // A soft shadow, the panel, and a thin light edge. With glass there's no panel: each
        // tile is a piece of glass of its own, as in macOS's Control Center.
        if !crate::glass::on() {
            crate::render::shadow(
                canvas_ref,
                m,
                m,
                w,
                h,
                16.0 * s,
                crate::render::Shadow {
                    steps: 8,
                    spread: 1.5 * s,
                    drop: 4.0 * s,
                    alpha: 9,
                },
            );
            fill_rounded(
                canvas_ref,
                m,
                m,
                w,
                h,
                16.0 * s,
                crate::theme::rgba([34, 34, 38, 242], [246, 246, 248, 242]),
            );
            if let Some(edge) = rounded_rect(m + 0.5, m + 0.5, w - 1.0, h - 1.0, 16.0 * s) {
                crate::render::edge(canvas_ref, &edge, 40);
            }
        }

        // Each tile: over glass, which draws its background, only kept clickable; otherwise a
        // faint fill. A tile lights up a little while the pointer is on it.
        let glass = crate::glass::on();
        for tile in &self.tiles {
            let [x, y, w, h] = tile.area;
            let held = self.placed.iter().any(|&(kind, [left, top, w, h])| {
                self.moving == Some(kind) && x >= left && y >= top && x < left + w && y < top + h
            });
            let lit = held || tile.lit_by.is_some() && tile.lit_by == self.hovered;
            let fill = match (glass, lit) {
                (true, false) => Color::from_rgba8(0, 0, 0, 1),
                (true, true) => crate::theme::ink(18),
                (false, false) => crate::theme::ink(20),
                (false, true) => crate::theme::ink(32),
            };
            fill_rounded(canvas_ref, x, y, w, h, tile.radius, fill);
        }

        // The Wi-Fi pill: its round switch, then its name and what it's connected to.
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
        let net_icon = if wired { draw_wired } else { draw_wifi };
        self.pill(
            canvas_ref,
            Target::WifiRow,
            Target::WifiSwitch,
            (net_title, &net_sub),
            net_on,
            net_icon,
        );
        let bt = radios.and_then(|r| r.bluetooth);
        self.pill(
            canvas_ref,
            Target::BluetoothRow,
            Target::BluetoothSwitch,
            ("Bluetooth", if bt == Some(true) { "On" } else { "Off" }),
            bt == Some(true),
            draw_bluetooth,
        );
        let sharing = match self.sharing {
            0 => "Off",
            1 => "My devices",
            _ => "Everyone",
        };
        self.pill(
            canvas_ref,
            Target::NearbySharing,
            Target::NearbySharing,
            ("Nearby", sharing),
            self.sharing != 0,
            draw_sharing,
        );
        self.draw_music(canvas_ref);

        // The round buttons. Dark Mode turns white while Windows is dark, as a switch that's
        // on does.
        let buttons: [(Target, Icon); 5] = [
            (Target::TaskView, draw_task_view),
            (Target::ScreenMirroring, draw_mirroring),
            (Target::DarkMode, draw_dark_mode),
            (Target::Screenshot, draw_screenshot),
            (Target::QuickSettings, draw_tune),
        ];
        for (target, icon) in buttons {
            let Some(area) = self.area(target) else {
                continue;
            };
            let (cx, cy) = centre(&area);
            let ink = if target == Target::DarkMode && self.windows_dark {
                self.disc(canvas_ref, &area, true, self.hovered == Some(target))
            } else {
                crate::theme::ink(255)
            };
            icon(canvas_ref, cx, cy, 1.25 * s, ink);
        }

        // The Focus pill: Do Not Disturb.
        if let Some(area) = self.area(Target::FocusRow) {
            let side = 36.0 * s;
            let (cx, cy) = (
                area.left as f32 + 14.0 * s + side / 2.0,
                (area.top + area.bottom) as f32 / 2.0,
            );
            let half = side / 2.0;
            let round = RECT {
                left: (cx - half).round() as i32,
                top: (cy - half).round() as i32,
                right: (cx + half).round() as i32,
                bottom: (cy + half).round() as i32,
            };
            // Lit as the other switches are while it's on.
            let ink = self.disc(
                canvas_ref,
                &round,
                matches!(self.focus, Some(FocusState::On | FocusState::Held)),
                self.hovered == Some(Target::FocusSwitch),
            );
            draw_moon(canvas_ref, cx, cy, 1.1 * s, ink);
            let text_x = cx + side / 2.0 + 8.0 * s;
            let room = area.right as f32 - text_x - 10.0 * s;
            self.label(canvas_ref, "Do Not", true, text_x, cy - 18.0 * s, room, 1.0);
            self.label(canvas_ref, "Disturb", true, text_x, cy - 1.0 * s, room, 1.0);
        }

        self.draw_sliders(canvas_ref);
        self.draw_editing(canvas_ref);
        self.draw_choices(canvas_ref);
        Some(canvas)
    }

    /// Nearby Sharing's choices: a way back, the three with a tick on the one in force, and
    /// under a line its settings.
    fn draw_choices(&self, canvas: &mut Pixmap) {
        if !self.sharing_open {
            return;
        }
        let s = self.scale;
        for &(target, area) in &self.targets {
            let (left, right) = (area.left as f32, area.right as f32);
            let (_, cy) = centre(&area);
            if self.hovered == Some(target) {
                let (x, w) = (left + 6.0 * s, right - left - 12.0 * s);
                let h = (area.bottom - area.top) as f32;
                fill_rounded(
                    canvas,
                    x,
                    area.top as f32,
                    w,
                    h,
                    8.0 * s,
                    crate::theme::ink(30),
                );
            }
            let text_x = left + 18.0 * s;
            let room = right - text_x - 36.0 * s;
            let words = |canvas: &mut Pixmap, words: &str, bold: bool, x: f32| {
                self.label(canvas, words, bold, x, cy - 9.0 * s, room, 1.0);
            };
            match target {
                Target::Back => {
                    let ink = crate::theme::ink(255);
                    crate::glyphs::chevron(canvas, text_x + 3.0 * s, cy, s, ink, true);
                    words(canvas, "Nearby Sharing", true, text_x + 16.0 * s);
                }
                Target::Share(who) => {
                    words(canvas, SHARING[who as usize], false, text_x);
                    if who == self.sharing {
                        let x = right - 24.0 * s;
                        let mut tick = PathBuilder::new();
                        tick.move_to(x - 5.0 * s, cy);
                        tick.line_to(x - 1.5 * s, cy + 3.5 * s);
                        tick.line_to(x + 5.0 * s, cy - 4.0 * s);
                        stroke_with(canvas, tick, crate::theme::accent(255), 2.0 * s);
                    }
                }
                Target::SharingSettings => {
                    let y = area.top as f32 - LINE_GAP / 2.0 * s;
                    let (x, w) = (text_x, right - left - 36.0 * s);
                    fill_rounded(
                        canvas,
                        x,
                        y.floor(),
                        w,
                        s.max(1.0),
                        0.0,
                        crate::theme::ink(40),
                    );
                    words(canvas, "Nearby Sharing Settings…", false, text_x);
                }
                _ => {}
            }
        }
    }

    /// The buttons under the panel, and while editing a remove badge on each control.
    fn draw_editing(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        for &(target, area) in &self.targets {
            let words = match target {
                Target::Edit => "Edit Controls".to_owned(),
                Target::Done => "Done".to_owned(),
                Target::Reset => "Reset".to_owned(),
                Target::Add(kind) => format!("+  {}", kind.name()),
                _ => continue,
            };
            let size = if target == Target::Edit {
                EDIT_TEXT
            } else {
                12.0
            };
            let style = text::Style {
                size: size * s,
                bold: true,
            };
            let room = (area.right - area.left) as u32;
            if let Some((image, used)) = text::render(&words, &style, room) {
                let (cx, cy) = centre(&area);
                let left = (cx - used as f32 / 2.0).round();
                let top = (cy - image.height() as f32 / 2.0).round();
                crate::render::blit_text(canvas, &image, left, top, 1.0);
            }
        }
        for &(target, area) in &self.targets {
            if !matches!(target, Target::Remove(_)) {
                continue;
            }
            let (cx, cy) = centre(&area);
            let grey = if self.hovered == Some(target) {
                Color::from_rgba8(232, 232, 237, 255)
            } else {
                Color::from_rgba8(190, 190, 196, 255)
            };
            circle(canvas, cx, cy, BADGE * s, grey);
            let mut minus = PathBuilder::new();
            minus.move_to(cx - 4.0 * s, cy);
            minus.line_to(cx + 4.0 * s, cy);
            stroke_with(canvas, minus, Color::from_rgba8(40, 40, 44, 255), 2.0 * s);
        }
    }

    /// The round part of a switch: white with a sign in the accent while it's on, faint otherwise, and
    /// a little brighter under the pointer. Returns the sign's colour.
    fn disc(&self, canvas: &mut Pixmap, area: &RECT, on: bool, lit: bool) -> Color {
        let fill = match (on, lit) {
            (true, false) => Color::WHITE,
            (true, true) => Color::from_rgba8(230, 232, 238, 255),
            (false, false) => crate::theme::ink(40),
            (false, true) => crate::theme::ink(60),
        };
        let (cx, cy) = centre(area);
        circle(canvas, cx, cy, (area.right - area.left) as f32 / 2.0, fill);
        if on {
            crate::theme::accent(255)
        } else {
            crate::theme::ink(255)
        }
    }

    /// A pill: its round switch, then its name over its state. `switch` is what lights the
    /// round part alone; a pill without a switch of its own names itself.
    fn pill(
        &self,
        canvas: &mut Pixmap,
        whole: Target,
        switch: Target,
        (title, sub): (&str, &str),
        on: bool,
        icon: fn(&mut Pixmap, f32, f32, f32, Color),
    ) {
        let Some(row) = self.area(whole) else { return };
        let s = self.scale;
        let side = 36.0 * s;
        let area = rect(
            row.left as f32 + 14.0 * s,
            (row.top + row.bottom) as f32 / 2.0 - side / 2.0,
            side,
            side,
        );
        let lit = switch != whole && self.hovered == Some(switch);
        let ink = self.disc(canvas, &area, on, lit);
        let (cx, cy) = centre(&area);
        icon(canvas, cx, cy, 1.1 * s, ink);
        let text_x = area.right as f32 + 8.0 * s;
        let room = row.right as f32 - text_x - 10.0 * s;
        self.label(canvas, title, true, text_x, cy - 18.0 * s, room, 1.0);
        self.label(canvas, sub, false, text_x, cy - 1.0 * s, room, 0.6);
    }

    /// What's playing: its picture, its name and the buttons, which are faint and do nothing
    /// while nothing is.
    fn draw_music(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let Some([x, y, w, _]) = self.music else {
            return;
        };
        let (left, top, side) = (x + 14.0 * s, y + 14.0 * s, 40.0 * s);
        let art = self.now.as_ref().and_then(|now| now.art.as_ref());
        match art {
            Some(art) => crate::render::rounded_picture(canvas, art, left, top, side, 8.0 * s),
            None => fill_rounded(
                canvas,
                left,
                top,
                side,
                side,
                8.0 * s,
                crate::theme::ink(28),
            ),
        }
        let text_x = x + 14.0 * s;
        let room = w - 28.0 * s;
        match &self.now {
            Some(now) if !now.artist.is_empty() => {
                self.label(canvas, &now.title, true, text_x, y + 60.0 * s, room, 1.0);
                self.label(canvas, &now.artist, false, text_x, y + 77.0 * s, room, 0.6);
            }
            Some(now) => self.label(canvas, &now.title, true, text_x, y + 69.0 * s, room, 1.0),
            None => self.label(canvas, "Not Playing", true, text_x, y + 69.0 * s, room, 0.7),
        }
        let playing = self.now.as_ref().is_some_and(|now| now.playing);
        let ink = crate::theme::ink(if self.now.is_some() { 235 } else { 90 });
        let buttons = [
            (Target::Previous, media::Command::Previous),
            (Target::PlayPause, media::Command::PlayPause),
            (Target::Next, media::Command::Next),
        ];
        for (i, (target, command)) in buttons.into_iter().enumerate() {
            let (cx, cy) = (x + w / 2.0 + (i as f32 - 1.0) * 41.0 * s, y + 112.0 * s);
            if self.hovered == Some(target) {
                circle(canvas, cx, cy, 16.0 * s, crate::theme::ink(30));
            }
            draw_media_button(canvas, cx, cy, s, command, playing, ink);
        }
    }

    /// The sliders, each named at the top of its tile.
    fn draw_sliders(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let left = self.px(MARGIN) + self.px(PAD);
        let right = left + self.px(PANEL_W) - 2.0 * self.px(PAD);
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
            let cy = (area.top + area.bottom) as f32 / 2.0;
            let name_x = left + 14.0 * s;
            let name_y = cy - 33.0 * s;
            self.label(canvas, title, true, name_x, name_y, right - name_x, 1.0);
            let ink = crate::theme::ink(220);
            if slider == Target::Volume {
                let speaker = crate::glyphs::speaker;
                speaker(canvas, left + 17.75 * s, cy, s, ink, 0, false);
                speaker(canvas, right - 26.8 * s, cy, s, ink, 3, false);
            } else {
                draw_sun(canvas, left + 22.0 * s, cy, 0.75 * s, ink);
                draw_sun(canvas, right - 20.0 * s, cy, 1.05 * s, ink);
            }
            let held = self.dragging == Some(slider) || self.hovered == Some(slider);
            self.draw_slider(canvas, &area, value, held);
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
            crate::render::blit_text(canvas, &image, x, y, opacity);
        }
    }

    /// A thin track, filled as far as the value, with a knob while the pointer is on it.
    fn draw_slider(&self, canvas: &mut Pixmap, area: &RECT, value: f32, held: bool) {
        let s = self.scale;
        let (left, w) = (area.left as f32, (area.right - area.left) as f32);
        let cy = (area.top + area.bottom) as f32 / 2.0;
        let h = 4.0 * s;
        let top = cy - h / 2.0;
        fill_rounded(canvas, left, top, w, h, h / 2.0, crate::theme::ink(50));
        if value > 0.0 {
            let filled = (value * w).max(h);
            let colour = crate::theme::rgba([255, 255, 255, 240], [28, 28, 30, 220]);
            fill_rounded(canvas, left, top, filled, h, h / 2.0, colour);
        }
        if held {
            let (x, r) = (left + value * w, 7.0 * s);
            circle(canvas, x, cy, r, Color::WHITE);
            if let Some(ring) = PathBuilder::from_circle(x, cy, r - 0.5) {
                canvas.stroke_shape(&ring, &paint(Color::from_rgba8(0, 0, 0, 50)), &line(1.0));
            }
        }
    }
}

fn centre(r: &RECT) -> (f32, f32) {
    (
        (r.left + r.right) as f32 / 2.0,
        (r.top + r.bottom) as f32 / 2.0,
    )
}

fn line(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Stroke::default()
    }
}

fn stroke_with(canvas: &mut Pixmap, path: PathBuilder, colour: Color, width: f32) {
    if let Some(path) = path.finish() {
        canvas.stroke_shape(&path, &paint(colour), &line(width));
    }
}

fn fill_with(canvas: &mut Pixmap, path: PathBuilder, colour: Color) {
    if let Some(path) = path.finish() {
        canvas.fill_shape(&path, &paint(colour));
    }
}

fn draw_wifi(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    crate::glyphs::wifi(canvas, cx, cy, s, 3, ink, ink);
}

fn draw_wired(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    crate::glyphs::wired(canvas, cx, cy, s, ink);
}

/// A screen in front of another, for mirroring to one.
pub fn draw_mirroring(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let mut behind = PathBuilder::new();
    behind.move_to(cx - 5.0 * s, cy + 2.5 * s);
    behind.line_to(cx - 8.0 * s, cy + 2.5 * s);
    behind.line_to(cx - 8.0 * s, cy - 7.0 * s);
    behind.line_to(cx + 4.0 * s, cy - 7.0 * s);
    behind.line_to(cx + 4.0 * s, cy - 3.0 * s);
    stroke_with(canvas, behind, ink, 1.5 * s);
    if let Some(front) = rounded_rect(cx - 5.0 * s, cy - 3.0 * s, 13.0 * s, 10.0 * s, 1.5 * s) {
        canvas.stroke_shape(&front, &paint(ink), &line(1.5 * s));
    }
}

/// A circle with one half filled, macOS's sign for Dark Mode.
fn draw_dark_mode(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let mut ring = PathBuilder::new();
    ring.push_circle(cx, cy, 7.5 * s);
    stroke_with(canvas, ring, ink, 1.5 * s);
    let mut half = PathBuilder::new();
    crate::render::arc(&mut half, cx, cy, 5.0 * s, 90.0, 270.0, 24);
    half.close();
    fill_with(canvas, half, ink);
}

/// The Bluetooth rune.
pub fn draw_bluetooth(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let (a, b) = (4.0 * s, 8.0 * s);
    let mut path = PathBuilder::new();
    path.move_to(cx - a, cy - a);
    path.line_to(cx + a, cy + a);
    path.line_to(cx, cy + b);
    path.line_to(cx, cy - b);
    path.line_to(cx + a, cy - a);
    path.line_to(cx - a, cy + a);
    stroke_with(canvas, path, ink, 1.6 * s);
}

/// A crescent moon: a disc with a bite cleared out of it. Drawn on its own first, so the bite
/// takes nothing from the button under it, which glass shows through.
pub fn draw_moon(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let side = (18.0 * s).ceil() as u32;
    let Some(mut moon) = Pixmap::new(side, side) else {
        return;
    };
    let half = side as f32 / 2.0;
    let (x, y) = ((cx - half).floor(), (cy - half).floor());
    let (cx, cy) = (cx - x, cy - y);
    circle(&mut moon, cx, cy, 6.5 * s, ink);
    if let Some(bite) = PathBuilder::from_circle(cx + 3.5 * s, cy - 3.0 * s, 5.2 * s) {
        let clear = Paint {
            blend_mode: BlendMode::Clear,
            ..Paint::default()
        };
        moon.fill_shape(&bite, &clear);
    }
    blit(canvas, &moon, x, y, 1.0);
}

/// Two sliders, for Windows' own quick settings.
fn draw_tune(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let mut path = PathBuilder::new();
    for (dy, knob) in [(-3.5, 2.5), (3.5, -2.5)] {
        path.move_to(cx - 6.5 * s, cy + dy * s);
        path.line_to(cx + 6.5 * s, cy + dy * s);
        circle(canvas, cx + knob * s, cy + dy * s, 2.6 * s, ink);
    }
    stroke_with(canvas, path, ink, 1.5 * s);
}

/// A camera between the four corners of a viewfinder, for screenshots.
fn draw_screenshot(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    let mut corners = PathBuilder::new();
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let (at_x, at_y) = (cx + x * 8.0 * s, cy + y * 7.0 * s);
        corners.move_to(at_x, at_y - y * 3.5 * s);
        corners.line_to(at_x, at_y);
        corners.line_to(at_x - x * 3.5 * s, at_y);
    }
    stroke_with(canvas, corners, ink, 1.4 * s);
    let mut camera = PathBuilder::new();
    camera.move_to(cx - 1.8 * s, cy - 2.6 * s);
    camera.line_to(cx - 0.9 * s, cy - 4.0 * s);
    camera.line_to(cx + 0.9 * s, cy - 4.0 * s);
    camera.line_to(cx + 1.8 * s, cy - 2.6 * s);
    if let Some(body) = rounded_rect(cx - 4.8 * s, cy - 2.6 * s, 9.6 * s, 6.4 * s, 1.6 * s) {
        camera.push_path(&body);
    }
    stroke_with(canvas, camera, ink, 1.2 * s);
    let mut lens = PathBuilder::new();
    crate::render::arc(&mut lens, cx, cy + 0.6 * s, 1.6 * s, 0.0, 360.0, 20);
    stroke_with(canvas, lens, ink, 1.1 * s);
}

pub(crate) fn draw_sun(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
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

/// Rings open at the bottom round a dot, for sharing and for sound sent elsewhere.
fn draw_sharing(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    circle(canvas, cx, cy, 1.8 * s, ink);
    let mut rings = PathBuilder::new();
    for radius in [4.8, 8.2] {
        crate::render::arc(&mut rings, cx, cy, radius * s, -45.0, 225.0, 28);
    }
    stroke_with(canvas, rings, ink, 1.5 * s);
}

/// A window with the others listed beside it, for Task View.
fn draw_task_view(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, ink: Color) {
    for dy in [-4.5, 0.0, 4.5] {
        circle(canvas, cx - 7.0 * s, cy + dy * s, 1.4 * s, ink);
    }
    if let Some(window) = rounded_rect(cx - 3.0 * s, cy - 6.0 * s, 11.0 * s, 12.0 * s, 2.0 * s) {
        canvas.stroke_shape(&window, &paint(ink), &line(1.5 * s));
    }
}

/// Previous and next as two triangles; play as one; pause as two bars.
#[allow(clippy::too_many_arguments)]
pub fn draw_media_button(
    canvas: &mut Pixmap,
    cx: f32,
    cy: f32,
    s: f32,
    command: media::Command,
    playing: bool,
    ink: Color,
) {
    let mut path = PathBuilder::new();
    let h = 6.0 * s;
    let triangle = |path: &mut PathBuilder, tip: f32, back: f32| {
        path.move_to(back, cy - h);
        path.line_to(tip, cy);
        path.line_to(back, cy + h);
        path.close();
    };
    match command {
        media::Command::PlayPause if playing => {
            for left in [cx - 5.0 * s, cx + 1.5 * s] {
                if let Some(bar) = rounded_rect(left, cy - 7.0 * s, 3.5 * s, 14.0 * s, 1.0 * s) {
                    path.push_path(&bar);
                }
            }
        }
        media::Command::PlayPause => triangle(&mut path, cx + 7.0 * s, cx - 5.0 * s),
        media::Command::Next => {
            triangle(&mut path, cx + 1.0 * s, cx - 8.0 * s);
            triangle(&mut path, cx + 9.0 * s, cx);
        }
        media::Command::Previous => {
            triangle(&mut path, cx - 1.0 * s, cx + 8.0 * s);
            triangle(&mut path, cx - 9.0 * s, cx);
        }
    }
    fill_with(canvas, path, ink);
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

/// Whether the Wi-Fi radio is on; None on a computer without one.
pub fn wifi_on() -> Option<bool> {
    // Windows answers on a thread of the multithreaded kind. It isn't waited on for long: a
    // stuck radio service mustn't hold up the menu bar.
    let (answer, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let _ = answer.send(radios().wifi);
    });
    answered
        .recv_timeout(std::time::Duration::from_millis(700))
        .ok()
        .flatten()
}

/// Turns the Wi-Fi radio on or off, without waiting for it.
pub fn set_wifi(on: bool) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        switch_radios(RadioKind::WiFi, on);
    });
}

/// What was last read of Do Not Disturb, asking for it to be read again.
fn focus_seen() -> Option<FocusState> {
    let wanted = crate::devices::Wanted {
        focus: true,
        ..Default::default()
    };
    crate::devices::refresh(wanted, HWND::default(), 0);
    crate::devices::seen().focus
}

/// Turns Bluetooth on or off, without waiting for it.
pub fn set_bluetooth(on: bool) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        switch_radios(RadioKind::Bluetooth, on);
        // So the menu bar doesn't go on showing how it was.
        let wanted = crate::devices::Wanted {
            bluetooth: true,
            ..Default::default()
        };
        crate::devices::refresh(wanted, HWND::default(), 0);
    });
}

/// Turns every radio of `kind` on or off.
fn switch_radios(kind: RadioKind, on: bool) {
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
}

/// Turns every radio of `kind` on or off, then reads them all again for the panel at `hwnd`.
fn set_radio(hwnd: HWND, kind: RadioKind, on: bool) {
    let hwnd = hwnd.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        switch_radios(kind, on);
        let found = radios();
        if let Ok(mut readings) = READINGS.lock() {
            readings.radios = Some(found);
        }
        post_readings(hwnd);
    });
}

/// Who Nearby Sharing takes files from, as Settings → System → Nearby sharing has it.
fn nearby_sharing() -> u32 {
    let mut who = 0u32;
    let mut size = size_of::<u32>() as u32;
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\CDP"),
            w!("NearShareChannelUserAuthzPolicy"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut who).cast()),
            Some(&mut size),
        )
    };
    who
}

/// Sets who Nearby Sharing takes files from, numbered as `nearby_sharing` reads it, writing
/// what Settings does: the choice, and while it's on two copies of it, which switching it
/// off leaves as they were.
fn set_nearby_sharing(who: u32) {
    let cdp = w!(r"Software\Microsoft\Windows\CurrentVersion\CDP");
    let page = w!(r"Software\Microsoft\Windows\CurrentVersion\CDP\SettingsPage");
    let choice = w!("NearShareChannelUserAuthzPolicy");
    let mut writes = vec![(cdp, choice)];
    if who != 0 {
        writes.push((cdp, w!("CdpSessionUserAuthzPolicy")));
        writes.push((page, choice));
    }
    for (key, name) in writes {
        let _ = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_DWORD.0,
                Some((&raw const who).cast()),
                size_of::<u32>() as u32,
            )
        };
    }
}

/// Puts Windows, apps and taskbar alike, in its dark mode or its light one, as Settings →
/// Personalization → Colors does, then tells the panel at `hwnd`.
fn set_windows_dark(hwnd: HWND, dark: bool) {
    let hwnd = hwnd.0 as usize;
    std::thread::spawn(move || {
        let light = u32::from(!dark);
        for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
            let _ = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                    name,
                    REG_DWORD.0,
                    Some((&raw const light).cast()),
                    size_of::<u32>() as u32,
                )
            };
        }
        // Everything looks again, Limani too; the panel is told once they all have.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                200,
                None,
            );
        }
        post_readings(hwnd);
    });
}

/// A physical monitor, with the screen it shows and whether that's the main one.
struct Monitor {
    physical: PHYSICAL_MONITOR,
    screen: RECT,
    main: bool,
    /// Windows' name for that screen, as `\\.\DISPLAY1`.
    device: [u16; 32],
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
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // Its size says that there's room for the device's name too.
        let _ = unsafe { GetMonitorInfoW(handle, (&raw mut info).cast::<MONITORINFO>()) };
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
                screen: info.monitorInfo.rcMonitor,
                // MONITORINFOF_PRIMARY
                main: info.monitorInfo.dwFlags & 1 != 0,
                device: info.szDevice,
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

/// Every screen whose brightness can be set, left to right. Monitors answer over their
/// cable (DDC/CI), which takes a moment, and some don't answer at all; a laptop's own screen
/// is asked through Windows (see `backlight`).
fn displays() -> Vec<Display> {
    let found: Vec<(usize, RECT, bool, f32)> = with_monitors(|monitors| {
        // The screen whose built-in panel is listed, so it isn't listed twice.
        let mut built_in = None;
        monitors
            .iter()
            .enumerate()
            .filter_map(|(index, monitor)| {
                let level = match brightness_of(monitor) {
                    Some((low, now, high)) => now.saturating_sub(low) as f32 / (high - low) as f32,
                    None if built_in != Some(monitor.device) => {
                        let level = crate::backlight::level(&monitor.device)?;
                        built_in = Some(monitor.device);
                        level
                    }
                    None => return None,
                };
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

/// Each monitor whose brightness can be set, left to right: its index for `set_brightness`,
/// its name and its level from 0 to 1. Monitors are slow to answer, so the wait is bounded.
pub fn brightness() -> Vec<(usize, String, f32)> {
    let (answer, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer.send(displays());
    });
    answered
        .recv_timeout(std::time::Duration::from_millis(1500))
        .unwrap_or_default()
        .into_iter()
        .map(|d| (d.index, d.name, d.level))
        .collect()
}

/// The brightness waiting to be set for each monitor (by its index), and whether a thread
/// is setting it.
static WANTED_BRIGHTNESS: Mutex<Vec<(usize, f32)>> = Mutex::new(Vec::new());
static SETTING_BRIGHTNESS: AtomicBool = AtomicBool::new(false);

/// Sets the monitor at `index` to `value`, from 0 to 1. Setting takes a while, so a slider
/// dragged quickly only sends the latest value once the last one is done.
pub fn set_brightness(index: usize, value: f32) {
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
                    } else {
                        crate::backlight::set(&monitor.device, value);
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
    let point = || crate::win::point(lparam);
    match message {
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                if let Some(slider) = s.dragging {
                    s.slide(slider, x);
                    return;
                }
                if s.moving.is_some() {
                    s.move_over(x, y);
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
                    if message == WM_LBUTTONDOWN {
                        crate::win::pressed_outside(crate::win::cursor());
                    }
                    s.done = true;
                    return;
                }
                if message == WM_LBUTTONDOWN {
                    s.pressed = s.target_at(x, y);
                }
                if s.editing {
                    if message == WM_LBUTTONDOWN && s.target_at(x, y).is_none() {
                        s.start_moving(x, y);
                    }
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
                let pressed = s.pressed.take();
                if s.dragging.take().is_some() {
                    return;
                }
                if s.moving.take().is_some() {
                    s.draw();
                    return;
                }
                if let Some(target) = s.target_at(x, y)
                    && pressed == Some(target)
                {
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
            with(|s| {
                if s.sharing_open {
                    s.show_sharing(false);
                } else if s.editing {
                    s.set_editing(false);
                } else {
                    s.done = true;
                }
            });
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
    crate::win::register(crate::win::class(w!("LimaniControlCenter"), control_proc));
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
            full_scale: 1.0,
            pressed: None,
            surface: None,
            position: POINT::default(),
            size: (0, 0),
            targets: Vec::new(),
            tiles: Vec::new(),
            hovered: None,
            dragging: None,
            focus: Some(FocusState::On),
            info: Info {
                network: Network::Wired,
                wifi_name: None,
                controls: default_controls(),
            },
            windows_dark: true,
            sharing: 0,
            music: None,
            placed: Vec::new(),
            editing: false,
            sharing_open: false,
            moving: None,
            swapped: None,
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
            glasses: Vec::new(),
            flat: false,
            behind: None,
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
                art: None,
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
    fn the_controls_sit_on_a_grid_of_four_as_on_macos() {
        let state = panel(&[0.5], None);
        let at = |target| state.area(target).unwrap();
        // Three pills down the left, then two round buttons.
        let (wifi, bluetooth, sharing) = (
            at(Target::WifiRow),
            at(Target::BluetoothRow),
            at(Target::NearbySharing),
        );
        assert_eq!((wifi.left, wifi.right), (sharing.left, sharing.right));
        assert!(wifi.bottom < bluetooth.top && bluetooth.bottom < sharing.top);
        let (task_view, mirroring) = (at(Target::TaskView), at(Target::ScreenMirroring));
        assert_eq!((task_view.top, mirroring.top), (sharing.top, sharing.top));
        // Two round buttons under the first pill, and Do Not Disturb beside them.
        let (dark, screenshot, focus) = (
            at(Target::DarkMode),
            at(Target::Screenshot),
            at(Target::FocusRow),
        );
        assert_eq!((dark.left, screenshot.right), (wifi.left, wifi.right));
        assert_eq!((focus.left, focus.right), (task_view.left, mirroring.right));
        // Nothing playing: the tile is there, its buttons aren't.
        assert_eq!(state.music.map(|m| m[0] as i32), Some(task_view.left));
        assert!(state.area(Target::PlayPause).is_none());
    }

    #[test]
    fn quick_settings_takes_the_screenshot_buttons_place() {
        let mut state = panel(&[], None);
        let screenshot = state.area(Target::Screenshot).unwrap();
        assert!(state.area(Target::QuickSettings).is_none());
        state
            .info
            .controls
            .replace(Kind::Screenshot, Kind::QuickSettings);
        state.lay_out();
        assert_eq!(state.area(Target::QuickSettings), Some(screenshot));
        assert!(state.area(Target::Screenshot).is_none());
    }

    fn middle(state: &State, target: Target) -> (i32, i32) {
        let (x, y) = centre(&state.area(target).unwrap());
        (x as i32, y as i32)
    }

    #[test]
    fn editing_removes_and_adds_controls() {
        let mut state = panel(&[0.5], None);
        assert!(state.area(Target::Done).is_none());
        let (x, y) = middle(&state, Target::Edit);
        assert_eq!(state.target_at(x, y), Some(Target::Edit));
        state.click(Target::Edit);
        // The controls don't answer while editing; their badges do.
        let (x, y) = middle(&state, Target::TaskView);
        assert_eq!(state.target_at(x, y), None);
        assert_eq!(state.control_at(x, y), Some(Kind::TaskView));
        assert!(state.area(Target::Add(Kind::QuickSettings)).is_some());
        assert!(state.area(Target::Add(Kind::Music)).is_none());
        let (x, y) = middle(&state, Target::Remove(Kind::Music));
        assert_eq!(state.target_at(x, y), Some(Target::Remove(Kind::Music)));
        state.click(Target::Remove(Kind::Music));
        assert!(state.music.is_none());
        assert!(state.area(Target::Add(Kind::Music)).is_some());
        state.click(Target::Add(Kind::Music));
        assert!(state.music.is_some());
        state.click(Target::Reset);
        assert_eq!(state.info.controls, default_controls());
        state.click(Target::Done);
        assert!(state.area(Target::Done).is_none() && state.area(Target::Edit).is_some());
    }

    #[test]
    fn a_radio_switch_clicked_before_the_radios_are_read_does_nothing() {
        let mut state = panel(&[0.5], None);
        state.radios = None;
        for target in [Target::WifiSwitch, Target::BluetoothSwitch] {
            state.click(target);
            assert!(!state.done && state.after.is_none(), "{target:?}");
            assert!(state.radios.is_none());
        }
        // Read, with no Wi-Fi radio on the computer: the switch takes to its settings.
        state.radios = Some(Radios {
            wifi: None,
            bluetooth: Some(true),
        });
        state.click(Target::WifiSwitch);
        let Some(After::Open(page)) = state.after else {
            panic!("{:?}", state.after);
        };
        assert_eq!(unsafe { page.to_string() }.unwrap(), "ms-settings:network");
    }

    #[test]
    fn nearby_sharing_opens_its_choices_and_goes_back() {
        let mut state = panel(&[0.5], None);
        let bare = state.size;
        state.click(Target::NearbySharing);
        assert!(state.area(Target::WifiRow).is_none());
        assert!(state.area(Target::Volume).is_none() && state.music.is_none());
        assert_eq!(state.tiles.len(), 1);
        for who in 0..3 {
            let (x, y) = middle(&state, Target::Share(who));
            assert_eq!(state.target_at(x, y), Some(Target::Share(who)));
        }
        assert!(state.area(Target::SharingSettings).is_some());
        assert_eq!(state.size.0, bare.0);
        state.click(Target::Back);
        assert!(state.area(Target::WifiRow).is_some());
        assert_eq!(state.size, bare);
    }

    #[test]
    fn a_dragged_control_takes_the_place_it_is_over() {
        let mut state = panel(&[], None);
        state.click(Target::Edit);
        let from = middle(&state, Target::DarkMode);
        let to = middle(&state, Target::TaskView);
        state.start_moving(from.0, from.1);
        assert_eq!(state.moving, Some(Kind::DarkMode));
        state.move_over(to.0, to.1);
        let at = |state: &State, kind| {
            let shown = state.info.controls.shown();
            shown.iter().position(|&k| k == kind).unwrap()
        };
        assert!(at(&state, Kind::DarkMode) < at(&state, Kind::TaskView));
        // Staying there doesn't swap them back.
        let settled = state.info.controls;
        state.move_over(to.0, to.1);
        state.move_over(to.0 + 1, to.1);
        assert_eq!(state.info.controls, settled);
        state.move_over(to.0, 10_000);
        assert_eq!(state.info.controls.shown().last(), Some(&Kind::DarkMode));
    }

    #[test]
    fn a_panel_too_tall_for_the_screen_is_drawn_smaller() {
        let mut state = panel(&[0.5], None);
        let bottom = crate::shell::screen_at(state.anchor).monitor.bottom;
        state.anchor.y = bottom - 380;
        state.click(Target::Edit);
        assert!(state.scale < 1.0);
        let done = state.area(Target::Done).unwrap();
        assert!(state.position.y + done.bottom <= bottom);
        // Room again, and it's its own size again.
        state.anchor.y = 28;
        state.lay_out();
        assert_eq!(state.scale, 1.0);
    }

    #[test]
    fn a_panel_with_every_control_removed_still_offers_them_back() {
        let mut state = panel(&[0.5], None);
        state.info.controls = Controls::parse("");
        state.lay_out();
        assert!(state.area(Target::Edit).is_some());
        state.click(Target::Edit);
        assert!(state.area(Target::Add(Kind::Sound)).is_some());
        assert!(state.area(Target::Done).is_some());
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
        // Do Not Disturb's moon switches it; the rest of its button opens the settings.
        let moon = state.area(Target::FocusSwitch).unwrap();
        let (cx, cy) = centre(&moon);
        assert_eq!(
            state.target_at(cx as i32, cy as i32),
            Some(Target::FocusSwitch)
        );
        let row = state.area(Target::FocusRow).unwrap();
        assert_eq!(
            state.target_at(row.right - 5, cy as i32),
            Some(Target::FocusRow)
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
        let mut art = Pixmap::new(80, 80).unwrap();
        art.fill(Color::from_rgba8(120, 60, 150, 255));
        circle(
            &mut art,
            40.0,
            40.0,
            24.0,
            Color::from_rgba8(240, 180, 90, 255),
        );
        let mut playing = panel(
            &[0.7],
            Some(NowPlaying {
                title: "A rather long song title that goes on".into(),
                artist: "Some Band".into(),
                app: String::new(),
                playing: true,
                art: Some(std::sync::Arc::new(art)),
            }),
        );
        playing.sharing = 2;
        playing.windows_dark = false;
        let mut idle = panel(&[0.7], None);
        idle.hovered = Some(Target::Volume);
        let mut editing = panel(&[0.7], None);
        editing.click(Target::Edit);
        editing.click(Target::Remove(Kind::Music));
        editing.click(Target::Remove(Kind::Nearby));
        let mut choices = panel(&[0.7], None);
        choices.sharing = 1;
        choices.click(Target::NearbySharing);
        choices.hovered = Some(Target::Share(2));
        let images = [
            playing.render().unwrap(),
            idle.render().unwrap(),
            editing.render().unwrap(),
            choices.render().unwrap(),
        ];
        let w = images[0].width();
        let h = images.iter().map(Pixmap::height).max().unwrap();
        let mut sheet = Pixmap::new(images.len() as u32 * w, h).unwrap();
        sheet.fill(Color::from_rgba8(150, 156, 160, 255));
        for (i, image) in images.iter().enumerate() {
            blit(&mut sheet, image, i as f32 * w as f32, 0.0, 1.0);
        }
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
