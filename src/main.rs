//! Limani: a macOS-style Dock and menu bar in place of the Windows 11 taskbar. This is the
//! entry point and the Dock's window, whose message loop ties every other part together.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod alert;
mod apps;
mod apps_view;
mod arrangement;
mod backlight;
mod badges;
mod buddy;
mod calc;
mod clipboard;
mod compositor;
mod control;
mod control_layout;
mod corners;
mod custom_icons;
mod desktop_click;
mod devices;
mod diagnostics;
mod dialog;
mod dock_list;
mod drag;
mod drop;
mod field;
mod figures;
mod files;
mod focus;
mod forcequit;
mod genie;
mod glass;
mod glyphs;
mod guard;
mod harbour;
mod hotkeys;
mod icon_helper;
mod icons;
mod instance;
mod jumplist;
mod label;
mod language;
mod launch;
mod lens;
mod media;
mod menu;
mod menubar;
mod mirrors;
mod network;
mod notifications;
mod pdf_helper;
mod peek;
mod picker;
mod player;
mod preview;
mod privacy;
mod quicklook;
mod quicklook_host;
mod quicklook_load;
mod recent;
mod render;
mod running;
mod screenshot;
mod search;
mod search_sources;
mod seasons;
mod settings;
mod visualizer;
use settings::{DockOn, DockSide, Extra, Feature, PreviewWhen, Shown};
mod settings_scenes;
mod settings_ui;
mod setup;
mod shake;
mod shell;
mod sky_helper;
mod sound;
mod spotlight;
mod stack;
mod stats;
mod status;
mod surface;
mod switcher;
mod text;
mod theme;
mod tiles;
mod timer;
mod traffic;
mod tray;
mod update;
mod whats_new;
mod widgets;
mod win;
mod zoom;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use surface::Surface;
use tiny_skia::{Color, Pixmap};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Threading::{GetCurrentProcess, INFINITE, TerminateProcess};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_STATECHANGE};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOTOWNER,
    GetAncestor, GetWindowRect, IDC_ARROW, IDC_HAND, IDC_SIZENS, IDC_SIZEWE, MA_NOACTIVATE, MSG,
    MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT,
    RegisterShellHookWindow, RegisterWindowMessageW, SC_MONITORPOWER, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow,
    TranslateMessage, WM_APP, WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE, WM_ENDSESSION,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETTINGCHANGE, WM_SYSCOMMAND, WM_TIMECHANGE, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

const MENU_QUIT: usize = 1;
/// Set in a mouse message's wParam while Shift is held.
const MK_SHIFT: usize = 0x0004;
const MK_CONTROL: usize = 0x0008;
const STARTUP_HIDE_TIMER: usize = 2;
const CHECK_TIMER: usize = 3;
/// Shell and settings notifications come in bursts and Explorer applies its own work area a
/// moment after announcing changes, so the dock looks once things have gone quiet.
const CHECK_MS: u32 = 500;
/// If something keeps undoing the dock's work area, it stops after this many tries in a row
/// rather than fighting forever.
const MAX_WORK_AREA_RETRIES: u32 = 4;
/// Once it has given up, the dock looks again after this long, just past the five seconds
/// that clear the count, so a run of quick changes can't leave the work area wrong for good.
const WORK_AREA_COOLDOWN_MS: u32 = 5500;
/// Its own timer: the quick looks that notifications ask for (CHECK_TIMER) would otherwise
/// replace it, and use up the one more look while the count is still at its limit.
const WORK_AREA_TIMER: usize = 64;

/// Whether to look at the work area again after the cooldown, and whether that look has
/// already been made. `skipped` says the dock gave up on a screen, `set` that it had to set
/// the work area. A look that is followed by giving up again is the last: something else is
/// in charge. It is made anew only once the work area has been found right without a set.
fn work_area_followup(skipped: bool, set: bool, looked_again: bool) -> (bool, bool) {
    if skipped {
        (!looked_again, true)
    } else if set {
        (false, looked_again)
    } else {
        (false, false)
    }
}
const SETTLE_TIMER: usize = 4;
/// After the taskbar setting changes, Explorer slides its taskbar into the new place. Hiding
/// it mid-move makes Explorer retry, resetting the work area each time and fighting the
/// dock, so the taskbar is left alone until that settles.
const SETTLE_MS: u32 = 600;
/// The same wait after a change made here: Explorer is done within about 100 ms of the call
/// coming back, and there is no burst of notifications to let go quiet first.
const OWN_SETTLE_MS: u32 = 300;
/// With auto-hide on, how long the dock stays up after launch so you can see it started.
const STARTUP_HIDE_MS: u32 = 1500;
const APPS_TIMER: usize = 5;
/// Window and pin changes come in bursts (an app opening can show and hide several windows),
/// so the dock looks once the burst has passed.
const APPS_MS: u32 = 150;
const PREVIEW_SHOW_TIMER: usize = 6;
/// How long the pointer rests on an icon before its window previews appear.
const PREVIEW_SHOW_MS: u32 = 400;
const PREVIEW_HIDE_TIMER: usize = 7;
/// Grace period after the pointer leaves the dock or the previews, long enough to travel
/// between the two without the previews closing.
const PREVIEW_HIDE_MS: u32 = 300;
/// Defined in Win32_UI_Controls in the windows crate; declared here to avoid that feature.
const SETTINGS_TIMER: usize = 8;
/// How long the pointer rests on a window preview before that window is peeked at.
const PEEK_TIMER: usize = 62;
const PEEK_MS: u32 = 400;
/// Editors often save in several steps, so the file is read once they've finished.
const SETTINGS_MS: u32 = 200;
const MENU_AUTOHIDE: usize = 2;
const MENU_MAGNIFY: usize = 3;
const MENU_DOCK_SETTINGS: usize = 4;
const CLOCK_TIMER: usize = 20;
const STATUS_TIMER: usize = 21;
const TOOLTIP_TIMER: usize = 22;
const ANIMATIONS_TIMER: usize = 23;
/// Watches for the pointer at the top of the screen and slides the menu bar.
const BAR_TIMER: usize = 24;
/// How long a window's own animations stay off after the dock zoomed it, so the restore or
/// minimize it set off has long finished.
const ANIMATIONS_OFF_MS: u32 = 600;
/// How long the pointer rests on a tray icon before its tooltip shows.
const TOOLTIP_MS: u32 = 500;
/// How often the menu bar looks at the network, volume and battery again.
const STATUS_MS: u32 = 3000;
const MENU_ABOUT: usize = 1;
const MENU_SETTINGS: usize = 2;
const MENU_TASK_MANAGER: usize = 3;
const MENU_SLEEP: usize = 4;
const MENU_RESTART: usize = 5;
const MENU_SHUT_DOWN: usize = 6;
const MENU_LOCK: usize = 7;
const MENU_LOG_OUT: usize = 8;
const MENU_LIMANI_SETTINGS: usize = 9;
const MENU_RECENT_CLEAR: usize = 10;
const MENU_FORCE_QUIT: usize = 11;
const MENU_STORE: usize = 12;
/// Recent Items' apps and documents are numbered from here.
const MENU_RECENT_APP: usize = 100;
const MENU_RECENT_DOCUMENT: usize = 200;
const MENU_HIDE_APP: usize = 1;
const MENU_QUIT_APP: usize = 2;
const MENU_HIDE_OTHERS: usize = 3;
const MENU_SHOW_ALL: usize = 4;
/// The input menu's languages are numbered from here, in Windows' order.
const MENU_LANGUAGE_FIRST: usize = 100;
const MENU_LANGUAGE_SETTINGS: usize = 99;
const MENU_EMOJI: usize = 98;
const MENU_KEYBOARD_VIEWER: usize = 97;
const MENU_MIC_SETTINGS: usize = 1;
const MENU_CAMERA_SETTINGS: usize = 2;
const MENU_SOUND_SETTINGS: usize = 99;
const MENU_HEADPHONES: usize = 98;
/// In the extra items' menus: the settings row, and where the other choices are numbered from.
const MENU_EXTRA_SETTINGS: usize = 1;
const MENU_EXTRA_FIRST: usize = 100;
const MENU_NETWORK_SETTINGS: usize = 1;
const MENU_NETWORK_OTHER: usize = 2;
const MENU_LOCATION_SETTINGS: usize = 3;
const MENU_NETWORK_FIRST: usize = 100;
const MENU_OUTPUT_FIRST: usize = 100;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The shell's app bar notifications arrive as this message.
const WM_APPBAR: u32 = WM_APP + 1;
/// Posted when windows anywhere appear, disappear, or are cloaked or uncloaked.
const WM_WINDOWS_CHANGED: u32 = WM_APP + 2;
/// A window started to minimize, however it was (wParam: the window).
const WM_WINDOW_MINIMIZED: u32 = WM_APP + 18;
const WM_FOCUS_CHANGED: u32 = WM_APP + 3;
/// An app's badge or progress bar changed.
const WM_BADGES: u32 = WM_APP + 19;
/// A check for updates, or the download of one, ended.
const WM_UPDATE: u32 = WM_APP + 20;
/// Keeps the progress bars of busy apps moving.
const BUSY_TIMER: usize = 60;
/// While the Dock's glass bends the wallpaper, it looks this often for windows over the bar.
const LENS_TIMER: usize = 61;
/// Looks at the processor, memory and network while the menu bar shows them.
const STATS_TIMER: usize = 63;
const STATS_MS: u32 = 2000;
const LENS_MS: u32 = 250;
/// The wallpaper behind the Dock has been read.
const WM_LENS: u32 = WM_APP + 21;
/// The left button went down (wparam 1) or came up (0) somewhere, for a click on the
/// wallpaper to show the desktop.
const WM_DESKTOP_CLICK: u32 = WM_APP + 22;
const BUSY_MS: u32 = 40;
/// How long a busy app's progress bar takes to sweep across.
const SWEEP_MS: u128 = 1400;
/// Sent to the menu bar when the apps' tray icons change.
const WM_TRAY_CHANGED: u32 = WM_APP + 4;
/// Win+number: wParam is the app's place in the dock, lParam 1 for a new window.
const WM_DOCK_SHORTCUT: u32 = WM_APP + 9;
/// Win+S, or a tap of the Windows key: open or close Spotlight.
const WM_SPOTLIGHT: u32 = WM_APP + 10;
/// Sent by a second copy of Limani, started from its own Dock icon or the Start menu: the
/// running one opens its settings, as a Mac app shows its window when opened again.
const WM_OPEN_SETTINGS: u32 = WM_APP + 11;
/// The pointer rested in a hot corner; wParam says which, as its place in `corners::NAMES`.
const WM_HOT_CORNER: u32 = WM_APP + 12;
/// What's playing changed; the menu bar reads it again.
const WM_NOW_PLAYING: u32 = WM_APP + 13;
/// From the keyboard hook: Alt+Tab opened the app switcher, or a key was pressed in it.
const WM_SWITCHER: u32 = WM_APP + 14;
/// From the keyboard hook: a tap of the Windows key opens or closes Apps (wParam 1 to wait
/// for Start or Search to go first).
const WM_APPS_VIEW: u32 = WM_APP + 15;
/// From the keyboard hook: a key that can switch the keyboard language was let go.
const WM_LANGUAGE: u32 = WM_APP + 16;
/// Looks at the keyboard language a moment after a key that may have switched it, once the
/// switch has reached the app in front.
const LANGUAGE_TIMER: usize = 48;
const LANGUAGE_MS: u32 = 120;
/// The input menu's choices are for the app that was in front, so they're carried out a moment
/// after it has the front back.
const HAND_BACK_TIMER: usize = 49;
const HAND_BACK_MS: u32 = 100;
/// Ticks while the timer counts down.
const COUNTDOWN_TIMER: usize = 50;
const COUNTDOWN_MS: u32 = 250;
/// Posted to the menu bar when what the extra items show has been read and changed.
const WM_EXTRAS: u32 = WM_APP + 23;
/// Windows' key for a full stop: with Win, it opens the emoji panel.
const VK_PERIOD: u8 = 0xBE;
/// Sent to the menu bar after each copy, for the clipboard history.
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
/// From the keyboard hook: one of the macOS shortcuts (wParam a `hotkeys::Shortcut` code).
const WM_SHORTCUT: u32 = WM_APP + 17;
/// Starts the screen saver, through the system menu command Windows defines for it.
const SC_SCREENSAVE: u32 = 0xF140;
const FOCUS_TIMER: usize = 9;
/// Focus changes come in small bursts (minimizing hands the front to another window), so the
/// dock looks once they've settled; short enough to feel immediate.
const FOCUS_MS: u32 = 30;
/// The pointer reached the bottom of another screen: if it's still there after this long, the
/// dock moves to that screen, as on macOS. The wait keeps passing the edge from moving it.
const FOLLOW_TIMER: usize = 26;
const FOLLOW_MS: u32 = 250;
/// Spotlight waits this long after Esc closes Start or Search, which would otherwise stay
/// above it and keep the keyboard.
const SPOTLIGHT_TIMER: usize = 27;
/// Apps opens after this, when Start or Search had to be closed first.
const APPS_VIEW_TIMER: usize = 47;
/// While an app wants attention its icon bounces twice, rests, and bounces again; this timer
/// starts each round, so the dock sleeps between them.
const ATTENTION_TIMER: usize = 28;
/// The dock stayed up only because the pointer was near the bottom, without being over the
/// dock or the edge strip (a hot corner's window covers the strip there): it looks again
/// after this long, until the pointer has gone.
const NEAR_TIMER: usize = 29;
const NEAR_MS: u32 = 250;
/// Looks where the Dock is again so the Buddy stands on it.
const BUDDY_TIMER: usize = 65;
/// Looks at how long the PC has been left alone, to start the season effect, and keeps it going.
const SEASON_TIMER: usize = 67;
const BUDDY_MS: u32 = 80;
/// Moves the Now Playing item's bars to the music, about twenty times a second.
const EQ_TIMER: usize = 66;
const EQ_MS: u32 = 50;
/// How long the bars can be out of sight before the listening stops.
const EQ_LINGER: std::time::Duration = std::time::Duration::from_secs(2);
/// The pointer has waited at the edge as long as the settings ask: the hidden Dock comes.
const REVEAL_TIMER: usize = 30;
const ATTENTION_MS: u32 = 2600;
/// Bounces in each round of an attention bounce.
const ATTENTION_BOUNCES: f32 = 2.0;
/// The shell's notice that a window flashed its taskbar button: HSHELL_REDRAW | HSHELL_HIGHBIT.
const HSHELL_FLASH: usize = 0x8006;
const SPOTLIGHT_MS: u32 = 150;

struct Dock {
    hwnd: HWND,
    /// The invisible strip along the bottom edge of the screen that reveals a hidden dock.
    edge: HWND,
    /// The invisible strip along the top of the menu bar's screen that brings a hidden menu
    /// bar down, and where it was last placed (None while hidden).
    /// A strip along the top of each menu bar's screen, and where it is while it waits for
    /// the pointer.
    bar_edges: Vec<(HWND, Option<RECT>)>,
    /// A point on the screen the dock is on (the primary screen at first).
    home: POINT,
    /// Invisible strips along the bottom of the other screens: pushing the pointer against
    /// one moves the dock there.
    follow: Vec<HWND>,
    /// Pictures of the Dock for the other screens, when it's to be on every one.
    mirrors: Vec<mirrors::Mirror>,
    /// Live previews of the hovered app's windows.
    preview: preview::Preview,
    /// The hovered preview's window, shown in place over a dimmed screen.
    peek: peek::Peek,
    /// The icon under the pointer, if any.
    hovered_icon: Option<usize>,
    /// The hovered app's name, above its icon.
    label: label::Label,
    buddy: buddy::Buddy,
    /// The power as the Buddy last saw it.
    buddy_power: BuddyPower,
    /// The season effect over the screen while the PC is left alone.
    seasons: seasons::Seasons,
    /// Listening to the music for the Now Playing item's bars, while they show.
    equalizer: Option<visualizer::Tap>,
    /// The bars are wanted, so their timer runs; `equalizer` listens only while they show.
    equalizer_on: bool,
    /// Since when they have been out of sight.
    equalizer_unseen: Option<Instant>,
    /// How far each icon is lifted by a launch bounce in the frame last drawn.
    lifts: Vec<f32>,
    /// The pointer is over the previews.
    tracking_preview: bool,
    scale: f32,
    settings: settings::Settings,
    /// The taskbar's pinned apps, reloaded when the pin list changes.
    pins: Vec<apps::App>,
    /// Pins, then running apps that aren't pinned, then the Downloads folder and the Recycle
    /// Bin: what the dock shows.
    apps: Vec<apps::App>,
    /// Downloads and the Recycle Bin.
    folders: Vec<apps::App>,
    /// The folders added to the dock, read from the list's `stacks`.
    stacks: Vec<apps::App>,
    /// Where each section after the first starts, marked by a divider.
    breaks: Vec<usize>,
    /// The dock's own order, kept apps and removed pins.
    list: dock_list::DockList,
    /// How many apps lead the dock as kept in it, before the running ones.
    docked_end: usize,
    /// Whether the Recycle Bin had anything in it, last time the dock looked.
    recycle_bin_full: bool,
    /// Keys of running, unpinned apps in the order they first appeared.
    unpinned_order: Vec<String>,
    /// The running apps that aren't kept in the dock, as of the last look; one that's gone
    /// since was closed, and joins the recent apps.
    running_unpinned: Vec<apps::App>,
    /// The system menu's Recent Items.
    recent_items: recent::Recent,
    /// The keys of the apps running at the last look, so newly opened ones join the recent
    /// items; None before the first look.
    running_keys: Option<Vec<String>>,
    /// Windows put away by Hide or Hide Others, which Show All brings back.
    hidden: Vec<HWND>,
    /// When the dock started, which the sweep of busy progress bars goes by.
    started: Instant,
    /// Taskbar windows, front to back, as of the last look.
    windows: Vec<running::Window>,
    icons: Vec<Rc<render::Icon>>,
    icon_cache: HashMap<String, Rc<render::Icon>>,
    /// While a slider is being dragged, the icons as they were loaded when it started: the
    /// Dock's icons are drawn from these, resized, until the slider is let go.
    rough_from: Option<HashMap<String, Rc<render::Icon>>>,
    /// Whether each app has a window open.
    running: Vec<bool>,
    /// How strongly each app's indicator shows it's the app in front, from 0 to 1.
    active: Vec<Animated>,
    /// The app whose window is in front, if it's in the dock.
    front: Option<usize>,
    /// The app in the front icon's group whose window is in front, when that icon is a group.
    front_member: Option<apps::App>,
    /// The app a click last started, by key, and when.
    last_launch: Option<(String, Instant)>,
    /// The icon whose stack or group has just closed: the release of the click that closed it
    /// on that icon doesn't open it again.
    popup_closed: Option<usize>,
    menubar: menubar::MenuBars,
    /// A tray icon's tooltip, under the menu bar.
    tooltip: label::Label,
    status: status::Reader,
    stats: stats::Sampler,
    layout: render::Layout,
    canvas: Pixmap,
    surface: Surface,
    position: POINT,
    frame: render::Frame,
    cursor: f32,
    tracking: bool,
    /// How magnified the icons around the cursor are.
    magnify: Animated,
    /// How far the dock has slid into view: 1 is fully shown, 0 is out of sight.
    reveal: Animated,
    /// The pointer is waiting at the edge for the reveal delay to run out.
    reveal_pending: bool,
    animating: bool,
    /// A window shrinking into or growing out of its icon.
    zoom: zoom::Zoom,
    /// A window pouring into its icon, as macOS's genie effect.
    genie: genie::Genie,
    /// The minimized windows' tiles.
    tiles: tiles::Tiles,
    /// The blurred glass under the bar.
    glass: glass::Glass,
    /// The glass bent at its edge, over a wallpaper that holds still.
    lens: lens::Lens,
    /// Minimized windows in the order they were minimized, for their tiles.
    minimized_order: Vec<HWND>,
    /// Windows whose own animations are off while the dock's zoom stands in for them.
    quiet_windows: Vec<HWND>,
    /// Windows' minimize animation was on before the dock turned it off for a zoom.
    animation_was_on: bool,
    /// Windows' own minimize animation was turned off for the genie from the title bar; and
    /// whether it was on before.
    title_genie: Option<bool>,
    /// Where the left button went down on an icon (its index and the window point), until it
    /// comes up or the press turns into a drag.
    press: Option<(usize, i32, i32)>,
    /// Dragging a divider resizes the dock, as on macOS: where on the screen the drag
    /// started, and the icon size then.
    resizing: Option<(POINT, f32)>,
    /// The room there was along the screen when a Dock down a side was last laid out.
    room: Option<u32>,
    /// The work area is narrower for a Dock down a side, to be widened again when it goes.
    took_sides: bool,
    drag: Option<Drag>,
    /// The dragged icon, floating under the pointer.
    floating: drag::Floating,
    /// A refresh came while dragging; it runs once the icon is dropped. True if the pins
    /// need reading again too.
    refresh_waiting: Option<bool>,
    /// Apps that were just launched from the dock, bouncing until their window appears,
    /// by app key.
    launches: HashMap<String, Launch>,
    /// Apps asking for attention, by key, and when their current round of bounces began.
    attention: HashMap<String, Instant>,
    /// The pointer moved since the last frame was drawn.
    dirty: bool,
    last_tick: Instant,
    /// Follows the user's "Automatically hide the taskbar" setting.
    autohide: bool,
    /// The screen a full-screen app in front fills (a game or video): the Dock stays out of
    /// the way there, and the menu bar too if it's the primary screen. Other screens keep them.
    fullscreen: Option<RECT>,
    /// The window Windows last said was a full-screen app, with its place then. Windows' word
    /// is kept while that window stays in front where it was, for games Limani's own check
    /// misses; Windows doesn't always say when it's over (not once the Dock has moved to
    /// another screen), so it lapses as soon as the window moves or another comes to the front.
    told_fullscreen: Option<(HWND, RECT)>,
    /// The screens with a maximized app window showing, or that windows fill between
    /// them. Each screen counts on its own:
    /// working on another screen doesn't uncover a maximized app on the dock's.
    front_maximized: Vec<RECT>,
    /// While the desktop is in front, the screen it was chosen on: its menu bar shows even
    /// with windows there, and the other screens' go by their own.
    /// The dock slides away until the pointer reaches the bottom of the screen; what
    /// `hides` said when last looked at.
    hiding: bool,
    /// Whether the dock has taken the bottom of the work area for itself.
    reserving: bool,
    /// Times in a row the dock has had to set the work area, and when it last did.
    work_area_retries: u32,
    last_work_area_set: Instant,
    /// The dock gave up on the work area and has looked again since.
    work_area_looked_again: bool,
}

/// What the Buddy's looks at the power have found.
#[derive(Clone, Copy, Default)]
struct BuddyPower {
    /// Whether the power adapter was plugged in; None until Windows has said.
    plugged_in: Option<bool>,
    /// The battery is running low, with nothing filling it.
    low: bool,
}

impl BuddyPower {
    /// Takes in a new reading, and says whether the adapter has just been plugged in: not
    /// the first time it's seen in, nor while it stays in.
    fn read(&mut self, power: status::Power) -> bool {
        let just_plugged = self.plugged_in == Some(false) && power.plugged_in == Some(true);
        self.plugged_in = power.plugged_in.or(self.plugged_in);
        // Low from where the menu bar's battery turns red.
        self.low = power.plugged_in != Some(true)
            && !power.battery.charging
            && power.battery.percent <= 20;
        just_plugged
    }
}

/// An icon being dragged.
struct Drag {
    /// Where it is in the dock now; kept apps move aside for it as it goes.
    index: usize,
    /// It started among the apps kept in the dock, rather than the running ones.
    from_docked: bool,
    /// Where on the icon it was picked up, as a fraction of its size.
    grab: (f32, f32),
    /// It's far enough above the dock to be removed when dropped.
    out: bool,
    /// The icon it's held over the middle of, which dropping it there makes a group with.
    onto: Option<usize>,
}

/// What dropping a dragged icon does, carried out once the dock is no longer borrowed.
enum DropAction {
    /// Take the app out of the dock.
    Remove(apps::App),
    /// Keep a running app in the dock, at this place among the kept ones.
    Keep(apps::App, usize),
    /// The kept apps are in a new order.
    Reorder,
    /// The app joins the group of another, or makes one with it.
    Group(apps::App, apps::App),
    /// Nothing changes; put everything back.
    Cancel,
}

/// A value easing towards a target. The animation timer only runs while some value is still
/// moving, so the dock is back to sleeping as soon as an animation finishes.
struct Animated {
    value: f32,
    target: f32,
    up_seconds: f32,
    down_seconds: f32,
}

impl Animated {
    fn new(value: f32, up_seconds: f32, down_seconds: f32) -> Self {
        Self {
            value,
            target: value,
            up_seconds,
            down_seconds,
        }
    }

    fn settled(&self) -> bool {
        self.value == self.target
    }

    fn step(&mut self, elapsed: f32) {
        self.value = if self.target > self.value {
            (self.value + elapsed / self.up_seconds).min(self.target)
        } else {
            (self.value - elapsed / self.down_seconds).max(self.target)
        };
    }

    fn eased(&self) -> f32 {
        let t = self.value;
        t * t * (3.0 - 2.0 * t)
    }
}

/// One bounce of a launching app's icon, up and back down.
const BOUNCE_SECONDS: f32 = 0.6;
/// How high a bounce lifts the icon, as a share of its size.
const BOUNCE_HEIGHT: f32 = 0.5;
/// Apps that take longer than this to show a window stop bouncing anyway.
const BOUNCE_GIVE_UP_SECONDS: f32 = 10.0;

/// An app launched from the dock, bouncing until a new window of it appears.
struct Launch {
    started: Instant,
    /// How many windows the app had when launched, to notice a new one.
    windows_before: usize,
    /// Seconds after `started` when the icon comes to rest: the end of the bounce in
    /// progress when the window appeared, so it lands rather than drops.
    ends: Option<f32>,
}

impl Launch {
    fn seconds(&self, now: Instant) -> f32 {
        now.duration_since(self.started).as_secs_f32()
    }

    /// Lets the bounce in progress finish, and no more.
    fn land(&mut self, now: Instant) {
        if self.ends.is_none() {
            self.ends = Some(end_of_bounce(self.seconds(now)));
        }
    }

    /// How far up the icon is now, from 0 (resting) to 1 (top of a bounce), or None once
    /// it has come to rest.
    fn height(&self, now: Instant) -> Option<f32> {
        let t = self.seconds(now);
        let ends = self
            .ends
            .unwrap_or_else(|| end_of_bounce(BOUNCE_GIVE_UP_SECONDS));
        if t >= ends {
            return None;
        }
        let phase = (t / BOUNCE_SECONDS).fract();
        // A thrown ball: quick up, slowing at the top, quick down.
        Some(4.0 * phase * (1.0 - phase))
    }
}

/// How high an attention bounce lifts the icon in the round that began at `round`, or None
/// once the round is over and the icon rests until the next.
fn attention_height(round: Instant, now: Instant) -> Option<f32> {
    let t = now.duration_since(round).as_secs_f32();
    if t >= ATTENTION_BOUNCES * BOUNCE_SECONDS {
        return None;
    }
    let phase = (t / BOUNCE_SECONDS).fract();
    Some(4.0 * phase * (1.0 - phase))
}

/// When the bounce under way at `t` seconds lands; at least one whole bounce is shown.
fn end_of_bounce(t: f32) -> f32 {
    (t / BOUNCE_SECONDS).ceil().max(1.0) * BOUNCE_SECONDS
}

/// What a click on an app icon does, worked out while the dock is borrowed and carried out
/// after, since launching and activating can send messages back to the dock.
enum Click {
    Launch(apps::App),
    /// A folder at the end of the dock: opened, with no bounce.
    Open(apps::App),
    Activate(HWND),
    /// Every open window of an app, most recent first: all come forward together.
    ActivateApp(Vec<HWND>),
    Minimize(HWND),
}

impl Dock {
    /// Nothing is moving and nothing is waiting to be drawn.
    /// Nothing moves: neither the dock nor the menu bar.
    fn settled(&self) -> bool {
        self.dock_settled() && !self.menubar.all().any(menubar::MenuBar::sliding)
    }

    /// Nothing of the dock itself moves, so it needs no new frame.
    fn dock_settled(&self) -> bool {
        self.magnify.settled()
            && self.reveal.settled()
            && self.active.iter().all(Animated::settled)
            && !self.dirty
            && self.launches.is_empty()
            && !self.attention_bouncing()
            && !self.zoom.active()
            && !self.genie.active()
            && !self.floating.poofing()
    }

    /// Whether the dock is growing, shrinking or sliding, which a pause would show as a stutter.
    fn moving(&self) -> bool {
        self.animating && !(self.magnify.settled() && self.reveal.settled())
    }

    /// How high each icon is lifted by a launch bounce, in pixels; finished bounces are dropped.
    fn lifts(&mut self) -> Vec<f32> {
        let now = Instant::now();
        self.launches
            .retain(|_, launch| launch.height(now).is_some());
        self.apps
            .iter()
            .zip(&self.frame.sizes)
            .map(|(app, &size)| {
                let key = app.key();
                let launch = self
                    .launches
                    .get(&key)
                    .and_then(|launch| launch.height(now));
                let attention = self
                    .attention
                    .get(&key)
                    .and_then(|&round| attention_height(round, now));
                launch
                    .or(attention)
                    .map_or(0.0, |h| h * size * BOUNCE_HEIGHT)
            })
            .collect()
    }

    /// Whether an attention bounce is in the air right now.
    fn attention_bouncing(&self) -> bool {
        let now = Instant::now();
        self.attention
            .values()
            .any(|&round| attention_height(round, now).is_some())
    }

    /// `window` flashed its taskbar button: its app's icon bounces until the user goes to it.
    fn want_attention(&mut self, window: HWND) {
        if !self.settings.has(Feature::AttentionBounce) {
            return;
        }
        let front = running::foreground_window();
        let root = unsafe { GetAncestor(window, GA_ROOTOWNER) };
        let owns = |w: &running::Window| w.hwnd == window || w.hwnd == root;
        let Some(app) = self
            .windows
            .iter()
            .find(|w| owns(w))
            .and_then(|w| self.apps.iter().find(|app| app.owns(w)))
        else {
            return;
        };
        // An app already in front has the user's attention.
        let in_front =
            front.is_some_and(|front| self.windows.iter().any(|w| w.hwnd == front && app.owns(w)));
        if in_front || self.attention.contains_key(&app.key()) {
            return;
        }
        self.attention.insert(app.key(), Instant::now());
        // Only a new request gets this far, not the flashes that follow it.
        self.buddy_react(buddy::Event::Attention);
        self.start_timer(ATTENTION_TIMER, ATTENTION_MS);
        self.start_animating();
    }

    /// Starts the next round of attention bounces, for the apps still waiting for the user.
    fn next_attention_round(&mut self) {
        let front = self
            .front
            .and_then(|i| self.apps.get(i))
            .map(apps::App::key);
        let apps = &self.apps;
        let windows = &self.windows;
        self.attention.retain(|key, _| {
            Some(key) != front.as_ref()
                && apps
                    .iter()
                    .find(|app| app.key() == *key)
                    .is_some_and(|app| windows.iter().any(|w| app.owns(w)))
        });
        if self.attention.is_empty() {
            self.stop_timer(ATTENTION_TIMER);
            return;
        }
        let now = Instant::now();
        for round in self.attention.values_mut() {
            *round = now;
        }
        self.start_animating();
    }

    /// Starts icon `index` bouncing while its app starts up.
    fn bounce(&mut self, index: usize) {
        if !self.settings.has(Feature::LaunchBounce) {
            return;
        }
        let Some(app) = self.apps.get(index) else {
            return;
        };
        let windows_before = self.windows.iter().filter(|w| app.owns(w)).count();
        self.launches.insert(
            app.key(),
            Launch {
                started: Instant::now(),
                windows_before,
                ends: None,
            },
        );
        self.start_animating();
    }

    /// Where icon `index` is on screen right now.
    fn icon_rect(&self, index: usize) -> Option<RECT> {
        let drop = (1.0 - self.reveal.eased()) * self.layout.hidden_drop();
        icon_place(&self.layout, &self.frame, self.position, drop, index)
    }

    /// Shrinks `window` into icon `index`; the caller minimizes it right after.
    fn zoom_minimize(&mut self, index: usize, window: HWND) {
        if !self.settings.has(Feature::MinimizeAnimation) {
            return;
        }
        let mut place = RECT::default();
        if unsafe { GetWindowRect(window, &mut place) }.is_err() {
            return;
        }
        let Some(icon) = self.icon_rect(index) else {
            return;
        };
        let started = if self.settings.has(Feature::Genie) {
            self.genie.start(window, icon, place, self.hwnd, false)
        } else {
            self.zoom.start(window, icon, place, self.hwnd)
        };
        if started {
            self.quiet(window);
            self.start_animating();
            self.clear_for_effect();
        }
    }

    /// Pours minimized `window` back out of icon `index` with the genie effect; the window
    /// itself is restored once the picture has reached its place (see `Genie::take_restore`).
    /// Returns false if the genie is off or can't play, and the caller restores it at once.
    fn genie_restore(&mut self, index: usize, window: HWND) -> bool {
        if !self.settings.has(Feature::MinimizeAnimation) || !self.settings.has(Feature::Genie) {
            return false;
        }
        // Already on its way out: another click changes nothing.
        if self.genie.restoring() == Some(window) {
            return true;
        }
        if running::on_other_desktop(window) {
            return false;
        }
        let Some(place) = running::restored_place(window) else {
            return false;
        };
        let Some(icon) = self.icon_rect(index) else {
            return false;
        };
        let started = self.genie.start(window, icon, place, self.hwnd, true);
        if started {
            self.quiet(window);
            self.start_animating();
            self.clear_for_effect();
        }
        started
    }

    /// Whether window point `(x, y)` is on a divider, where dragging resizes the dock.
    fn on_divider(&self, x: i32, y: i32) -> bool {
        if !self.shown() {
            return false;
        }
        let (_, top, _, bottom) = self.layout.bar_bounds(&self.frame);
        let (x, y) = self.layout.to_row(x, y);
        let (x, y) = (x as f32, y as f32);
        let reach = 5.0 * self.scale;
        y >= top
            && y < bottom
            && self
                .layout
                .dividers(&self.frame)
                .iter()
                .any(|d| (x - d).abs() <= reach)
    }

    /// The divider is being dragged to `to` on the screen: away from the Dock's edge makes
    /// the icons bigger, towards it smaller. Returns the settings to take on, if the size
    /// changed.
    fn resize_to(&self, to: POINT) -> Option<settings::Settings> {
        let (from, start_size) = self.resizing?;
        let (low, high) = settings::SIZE_RANGE;
        let away = match self.layout.side {
            DockSide::Bottom => from.y - to.y,
            DockSide::Left => to.x - from.x,
            DockSide::Right => from.x - to.x,
        };
        let size = (start_size + away as f32 / self.scale)
            .round()
            .clamp(low, high);
        (size != self.settings.icon_size).then(|| settings::Settings {
            icon_size: size,
            ..self.settings
        })
    }

    /// Whether window point `(x, y)` is on an icon that does something when clicked: any but
    /// a spacer.
    fn clickable_at(&self, x: i32, y: i32) -> bool {
        self.shown()
            && self
                .layout
                .hit(&self.frame, x, y)
                .and_then(|i| self.apps.get(i))
                .is_some_and(|app| app.kind != apps::Kind::Spacer)
    }

    /// The left button went down at window point `(x, y)`. Returns whether it's on an icon,
    /// so the dock holds on to the pointer in case this becomes a drag.
    fn press_icon(&mut self, x: i32, y: i32) -> bool {
        let index = self
            .shown()
            .then(|| self.layout.hit(&self.frame, x, y))
            .flatten();
        self.press = index.map(|i| (i, x, y));
        index.is_some()
    }

    /// The pointer moved to window point `(x, y)` with the button down: once it's gone a few
    /// pixels from where it was pressed, the icon comes away with it.
    fn drag_to(&mut self, x: i32, y: i32) {
        if self.drag.is_none() {
            let Some((index, px, py)) = self.press else {
                return;
            };
            let moved = (((x - px).pow(2) + (y - py).pow(2)) as f32).sqrt();
            if moved < 6.0 * self.scale {
                return;
            }
            // The folders stay where they are.
            if self.apps.get(index).is_none_or(|app| {
                !matches!(
                    app.kind,
                    apps::Kind::App
                        | apps::Kind::Spacer
                        | apps::Kind::AllApps
                        | apps::Kind::Start
                        | apps::Kind::Group
                )
            }) {
                return;
            }
            self.start_drag(index, px, py);
        }
        self.move_drag(x, y);
    }

    fn start_drag(&mut self, index: usize, px: i32, py: i32) {
        let (Some(&left), Some(&size)) = (self.frame.lefts.get(index), self.frame.sizes.get(index))
        else {
            return;
        };
        let icon_bottom = (self.layout.thickness() - self.layout.pad) as f32;
        let (left, top, ..) =
            self.layout
                .to_window(left, icon_bottom - size, left + size, icon_bottom);
        let grab = (
            ((px as f32 - left) / size).clamp(0.0, 1.0),
            ((py as f32 - top) / size).clamp(0.0, 1.0),
        );
        self.press = None;
        self.hide_preview();
        self.hovered_icon = None;
        self.label.hide();
        self.drag = Some(Drag {
            index,
            from_docked: index < self.docked_end,
            grab,
            out: false,
            onto: None,
        });
        if let Some(picture) = self.icons.get(index).and_then(|icon| icon.small.clone()) {
            self.floating.show(picture, POINT::default());
        }
    }

    /// Where the floating icon goes for the pointer at window point `(x, y)`.
    fn floating_at(&self, drag: &Drag, x: i32, y: i32) -> POINT {
        let size = self.layout.icon as f32;
        POINT {
            x: self.position.x + x - (drag.grab.0 * size).round() as i32,
            y: self.position.y + y - (drag.grab.1 * size).round() as i32,
        }
    }

    /// Window x of the middle of each kept app, leaving out `skip`.
    fn docked_centres(&self, skip: Option<usize>) -> Vec<f32> {
        (0..self.docked_end.min(self.frame.lefts.len()))
            .filter(|&i| Some(i) != skip)
            .map(|i| self.frame.lefts[i] + self.frame.widths[i] / 2.0)
            .collect()
    }

    fn move_drag(&mut self, x: i32, y: i32) {
        let Some(drag) = self.drag.as_ref() else {
            return;
        };
        let at = self.floating_at(drag, x, y);
        self.floating.move_to(at);
        let (x, y) = self.layout.to_row(x, y);
        // Well clear of the bar, a kept app is taken out when dropped; a group never is.
        let bar_top = (self.layout.thickness() - self.layout.icon - 2 * self.layout.pad) as i32;
        let (index, from_docked) = (drag.index, drag.from_docked);
        let is_group = self
            .apps
            .get(index)
            .is_some_and(|app| app.kind == apps::Kind::Group);
        let out = y < bar_top - self.layout.icon as i32 && !is_group;
        // Held over the middle of another app, it doesn't move aside: dropped there, they
        // make a group.
        let onto = if from_docked && !out {
            self.group_target(index, x)
        } else {
            None
        };
        if from_docked && !out && onto.is_none() {
            let to = drag::insertion(&self.docked_centres(Some(index)), x as f32);
            if to != index && to < self.docked_end {
                drag::move_item(&mut self.apps, index, to);
                drag::move_item(&mut self.icons, index, to);
                drag::move_item(&mut self.running, index, to);
                drag::move_item(&mut self.active, index, to);
                // What is kept by place goes with the icons: which app is in front, and
                // which slots are narrow.
                self.front = self.front.map(|front| drag::after_move(front, index, to));
                self.layout.move_slot(index, to);
            }
            if let Some(drag) = self.drag.as_mut() {
                drag.index = to.min(self.docked_end.saturating_sub(1));
            }
        }
        if let Some(drag) = self.drag.as_mut() {
            drag.out = out;
            drag.onto = onto;
        }
        if let Some(target) = onto.and_then(|i| self.icon_rect(i).map(|r| (i, r))) {
            let (i, icon) = target;
            let words = if self.apps[i].kind == apps::Kind::Group {
                "Add to group"
            } else {
                "Make a group"
            };
            let gap = (8.0 * self.scale).round() as i32;
            let screen = self.screen().monitor;
            let side = self.layout.side;
            self.label
                .show_off(words, off_icon(side, icon, gap), side, &screen);
        } else if out && from_docked {
            let gap = (8.0 * self.scale).round() as i32;
            let size = self.layout.icon as i32;
            let floating = RECT {
                left: at.x,
                top: at.y,
                right: at.x + size,
                bottom: at.y + size,
            };
            let screen = self.screen().monitor;
            let side = self.layout.side;
            // Above the icon, or below it when there's no room left at the top.
            let room = (32.0 * self.scale).round() as i32;
            if !side.vertical() && at.y - gap - room < screen.top {
                let centre = at.x + size / 2;
                let below = at.y + size + gap;
                self.label.show_below("Remove", centre, below, &screen);
            } else {
                self.label
                    .show_off("Remove", off_icon(side, floating, gap), side, &screen);
            }
        } else {
            self.label.hide();
        }
        self.dirty = true;
        self.start_animating();
    }

    /// The kept app `dragged` is held over the middle of, at window point `x` across, if
    /// there's one that it can make a group with or join.
    fn group_target(&self, dragged: usize, x: i32) -> Option<usize> {
        if !self.settings.has(Feature::AppGroups) || self.apps.get(dragged)?.kind != apps::Kind::App
        {
            return None;
        }
        (0..self.docked_end.min(self.frame.lefts.len()))
            .filter(|&i| i != dragged)
            .find(|&i| {
                let joins = match self.apps.get(i).map(|app| (app.kind, app.members.len())) {
                    Some((apps::Kind::App, _)) => true,
                    Some((apps::Kind::Group, members)) => members < stack::View::Grid.most(),
                    _ => false,
                };
                let (left, width) = (self.frame.lefts[i], self.frame.widths[i]);
                joins && (x as f32 - (left + width / 2.0)).abs() <= width * 0.2
            })
    }

    /// The icon was let go at window point `x` across.
    fn drop_icon(&mut self, x: i32, y: i32) -> DropAction {
        // Along the Dock.
        let x = self.layout.to_row(x, y).0;
        let Some(drag) = self.drag.take() else {
            return DropAction::Cancel;
        };
        self.label.hide();
        let app = self.apps.get(drag.index).cloned();
        let onto = drag.onto.and_then(|i| self.apps.get(i)).cloned();
        let action = match app {
            Some(app) if drag.from_docked && !drag.out && onto.is_some() => match onto {
                Some(onto) => DropAction::Group(app, onto),
                None => DropAction::Reorder,
            },
            Some(app) if drag.from_docked && drag.out => DropAction::Remove(app),
            Some(_) if drag.from_docked => DropAction::Reorder,
            Some(app) => {
                // A running app let go over the kept ones joins them there.
                let kept_end = match self.docked_end {
                    0 => self.frame.lefts.first().copied().unwrap_or(0.0),
                    end => {
                        let last = end - 1;
                        let next = self.frame.lefts.get(end).copied().unwrap_or(f32::MAX);
                        (self.frame.lefts[last] + self.frame.widths[last] + next) / 2.0
                    }
                };
                if !drag.out && (x as f32) < kept_end {
                    let to = drag::insertion(&self.docked_centres(None), x as f32);
                    DropAction::Keep(app, to)
                } else {
                    DropAction::Cancel
                }
            }
            None => DropAction::Cancel,
        };
        if matches!(action, DropAction::Remove(_)) {
            self.floating.poof();
            self.start_animating();
        } else {
            self.floating.hide();
        }
        self.dirty = true;
        self.start_animating();
        action
    }

    /// The press or drag ended without a drop, such as when another window took the pointer.
    fn cancel_drag(&mut self) {
        self.press = None;
        if self.drag.take().is_some() {
            self.floating.hide();
            self.label.hide();
            self.refresh_waiting.get_or_insert(false);
        }
    }

    /// Runs the refresh that waited for a drag to end, if any. Returns whether the dock
    /// changed size.
    fn refresh_after_drag(&mut self) -> bool {
        match self.refresh_waiting.take() {
            Some(reload_pins) => self.refresh(reload_pins),
            None => false,
        }
    }

    /// Turns off `window`'s own minimize and restore animations for a moment: the dock's
    /// zoom already shows the change, and a second animation looks like it opening twice.
    fn quiet(&mut self, window: HWND) {
        running::set_animations(window, false);
        if self.quiet_windows.is_empty() {
            self.animation_was_on = running::set_minimize_animation(false);
        }
        if !self.quiet_windows.contains(&window) {
            self.quiet_windows.push(window);
        }
        self.start_timer(ANIMATIONS_TIMER, ANIMATIONS_OFF_MS);
    }

    /// Keeps the menu bar's timer going while it slides or the pointer is on it. A hidden
    /// bar at rest needs no timer: the strip along the top of its screen waits for the
    /// pointer instead.
    fn keep_bar_stepping(&mut self) {
        for (i, edge) in self.bar_edges.iter_mut().enumerate() {
            let strip = (self.menubar.all().nth(i))
                .filter(|bar| bar.waiting() && bar.can_show())
                .map(menubar::MenuBar::monitor);
            if strip != edge.1 {
                edge.1 = strip;
                let row = top_row(&strip.unwrap_or_default());
                place_strip(edge.0, &row, strip.is_some());
            }
        }
        let timer = self.menubar.main().hwnd;
        if self.menubar.all().any(menubar::MenuBar::sliding) {
            // Slides one step per screen refresh, in step with the dock's own animations.
            crate::win::stop_timer(timer, BAR_TIMER);
            self.start_animating();
        } else if (self.menubar.all()).any(|bar| bar.needs_steps() && !bar.waiting()) {
            // Shown for the pointer: watches for it leaving.
            crate::win::start_timer(timer, BAR_TIMER, 50);
        } else {
            crate::win::stop_timer(timer, BAR_TIMER);
        }
    }

    /// Slides every menu bar in or out after the pointer at `cursor`.
    fn step_bars(&mut self, cursor: POINT) {
        for bar in self.menubar.all_mut() {
            bar.step(cursor);
        }
    }

    /// Gives each menu bar what goes for its own screen: whether it shows its desktop, and
    /// whether an app is maximized or full screen there.
    fn sync_bar_screens(&mut self) {
        for bar in self.menubar.all_mut() {
            let monitor = bar.monitor();
            let window = running::front_app_window_on(monitor);
            bar.set_over_maximized(
                self.settings.bar_over_maximized && self.front_maximized.contains(&monitor),
            );
            bar.set_hidden(
                self.fullscreen == Some(monitor) || window.is_some_and(running::is_fullscreen),
            );
        }
    }

    /// Gives every quieted window its own animations back.
    fn restore_animations(&mut self) {
        if self.quiet_windows.is_empty() {
            return;
        }
        for window in self.quiet_windows.drain(..) {
            running::set_animations(window, true);
        }
        // Off for the genie from the title bar, it stays off.
        if self.animation_was_on && self.title_genie.is_none() {
            running::set_minimize_animation(true);
        }
    }

    /// Turns the genie from the title bar on or off as the settings say: while it's on,
    /// Windows' own minimize animation is off, so it doesn't play alongside.
    fn apply_title_genie(&mut self) {
        let s = &self.settings;
        if !s.has(Feature::MinimizeAnimation) || !s.has(Feature::Genie) {
            self.genie.put_away();
        }
        let want = s.has(Feature::MinimizeAnimation) && s.has(Feature::Genie);
        match (want, self.title_genie) {
            (true, None) => {
                // A Dock minimize under way already turned it off: what it saw counts.
                let was_on = running::set_minimize_animation(false)
                    || (!self.quiet_windows.is_empty() && self.animation_was_on);
                self.title_genie = Some(was_on);
            }
            (false, Some(was_on)) => {
                self.title_genie = None;
                if was_on && self.quiet_windows.is_empty() {
                    running::set_minimize_animation(true);
                } else if was_on {
                    self.animation_was_on = true;
                }
            }
            _ => {}
        }
    }

    /// `window` started to minimize outside the Dock (its title bar, Win+Down, Hide): pours
    /// it into its app's icon, as macOS does however a window is minimized.
    fn title_bar_genie(&mut self, window: HWND) {
        if self.title_genie.is_none()
            || self.genie.target() == Some(window)
            || running::on_other_desktop(window)
        {
            return;
        }
        let Some(seen) = self.windows.iter().find(|w| w.hwnd == window) else {
            return;
        };
        let Some(index) = self
            .apps
            .iter()
            .position(|app| app.kind == apps::Kind::App && app.owns(seen))
        else {
            return;
        };
        let Some(place) = running::last_place(window).or_else(|| running::restored_place(window))
        else {
            return;
        };
        let Some(icon) = self.icon_rect(index) else {
            return;
        };
        if self.genie.start(window, icon, place, self.hwnd, false) {
            self.start_animating();
            self.clear_for_effect();
        }
    }

    /// Puts the minimized windows' pictures over their tiles, where the Dock now draws them.
    fn sync_tiles(&mut self) {
        let tiles: Vec<(HWND, RECT)> = (0..self.apps.len())
            .filter_map(|i| Some((self.apps[i].tile_window()?, self.icon_rect(i)?)))
            .collect();
        let area = RECT {
            left: self.position.x,
            top: self.position.y,
            right: self.position.x + self.canvas.width() as i32,
            bottom: self.position.y + self.canvas.height() as i32,
        };
        let shown = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.hwnd) }
            .as_bool()
            && self.drag.is_none();
        self.tiles.sync(&tiles, area, shown);
    }

    fn shown(&self) -> bool {
        self.reveal.value == 1.0
    }

    /// Starts or stops the Buddy's timer as the setting says.
    fn buddy_sync(&mut self) {
        self.buddy_look_at_power();
        if self.settings.buddy > 0 {
            self.start_timer(BUDDY_TIMER, BUDDY_MS);
            self.buddy_tick();
        } else {
            self.stop_timer(BUDDY_TIMER);
            self.buddy.update(0, None, None, true, self.scale);
        }
    }

    /// Passes on something that has happened, for the Buddy to react to.
    fn buddy_react(&mut self, event: buddy::Event) {
        if self.settings.buddy > 0 {
            self.buddy.react(event);
        }
    }

    /// Looks at the power for the Buddy, which marks the adapter going in and a battery
    /// running low. Nothing is read while it's off.
    fn buddy_look_at_power(&mut self) {
        if self.settings.buddy == 0 {
            self.buddy_power = BuddyPower::default();
        } else if let Some(power) = status::power() {
            if self.buddy_power.read(power) {
                self.buddy_react(buddy::Event::Charger);
            }
        } else {
            // With no battery to read, the Buddy mustn't stay worn out by the last one.
            self.buddy_power.low = false;
        }
    }

    /// Starts or stops the timer that watches for the PC being left alone, as the setting says.
    fn seasons_sync(&mut self) {
        if self.settings.season > 0 {
            self.start_timer(SEASON_TIMER, seasons::WAITING_MS);
        } else {
            self.stop_timer(SEASON_TIMER);
        }
        self.seasons_tick();
    }

    /// Whether what's on the screens lets the season effect show. A screen that windows fill
    /// is known whatever the settings for hiding the Dock and menu bar there say.
    fn season_allowed(&self) -> bool {
        seasons::allowed(
            self.fullscreen.is_some(),
            self.front_maximized.contains(&self.screen().monitor),
            self.settings.has(Feature::SeasonDesktop),
            self.settings.has(Feature::SeasonIdle),
        )
    }

    /// Starts, moves on or ends the season effect.
    fn seasons_tick(&mut self) {
        let area = self.screen().monitor;
        // Snow settles on the Dock's bar when it is along the bottom of the screen.
        let dock = self
            .buddy_stand()
            .filter(|_| self.layout.side == DockSide::Bottom)
            .map(|stand| RECT {
                left: stand.left,
                top: stand.top,
                right: stand.right,
                bottom: area.bottom - 1,
            });
        let allowed = self.season_allowed();
        let pace = self.seasons.update(
            self.settings.season,
            self.settings.has(Feature::SeasonIdle),
            area,
            allowed,
            self.scale,
            dock,
        );
        if let (Some(ms), true) = (pace, self.settings.season > 0) {
            self.start_timer(SEASON_TIMER, ms);
        }
    }

    /// Listens to the music while the Now Playing item shows bars for it, and stops otherwise.
    fn equalizer_sync(&mut self) {
        let wanted = self.settings.has(Feature::MusicVisualizer)
            && self.settings.has(Feature::ShowMenuBar)
            && self.menubar.main().playing();
        if wanted && !self.equalizer_on {
            self.equalizer_on = true;
            self.start_timer(EQ_TIMER, EQ_MS);
        } else if !wanted && self.equalizer_on {
            self.equalizer_on = false;
            self.equalizer = None;
            self.stop_timer(EQ_TIMER);
            for bar in self.menubar.all_mut() {
                bar.set_bars([0; 4]);
            }
        }
    }

    /// Takes the music's latest bars to the menu bars that are showing.
    fn equalizer_tick(&mut self) {
        if !self.equalizer_on {
            return;
        }
        // With the bar hidden away or an app full screen, nothing is listened to. It waits a
        // moment first, so a bar that only slips away and back doesn't restart it.
        if self.fullscreen.is_some() || !self.menubar.all().any(|bar| bar.showing()) {
            let since = *self.equalizer_unseen.get_or_insert_with(Instant::now);
            if since.elapsed() >= EQ_LINGER {
                self.equalizer = None;
            }
            return;
        }
        self.equalizer_unseen = None;
        let tap = self.equalizer.get_or_insert_with(visualizer::Tap::start);
        let bars = visualizer::four(&tap.bars(), menubar::EQ_STEPS);
        for bar in self.menubar.all_mut() {
            if bar.showing() {
                bar.set_bars(bars);
            }
        }
    }

    /// Puts the Buddy where the Dock is now.
    fn buddy_tick(&mut self) {
        let stand = self.buddy_stand();
        // It keeps away while the pointer is in the Dock, where the icons grow, or the Dock
        // is being used in any way.
        let calm = !self.tracking
            && self.magnify.value == 0.0
            && self.magnify.target == 0.0
            && self.drag.is_none()
            && !self.preview.visible();
        let bar = if self.settings.has(Feature::ShowMenuBar) {
            self.menubar.main().walkway()
        } else {
            None
        };
        self.buddy.set_mood(buddy::Mood {
            low_battery: self.buddy_power.low,
            music: self.menubar.main().music_playing(),
        });
        self.buddy.set_look(self.settings.buddy_look());
        let pace = self.buddy.update(
            usize::from(self.settings.buddy),
            stand,
            bar,
            calm,
            self.scale,
        );
        if let Some(ms) = pace {
            self.start_timer(BUDDY_TIMER, ms);
        }
    }

    /// Where the Buddy stands: along the bar's top edge, following it as it slides away. On a
    /// Dock down a side of the screen it stands on the bar's top end. None when the Dock isn't
    /// showing, a full-screen app fills its screen, or there is no room above a side Dock's end.
    fn buddy_stand(&self) -> Option<buddy::Stand> {
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
        if !unsafe { IsWindowVisible(self.hwnd) }.as_bool() || self.fullscreen_here() {
            return None;
        }
        let (left, top, right, _) = self.layout.bar_window(&self.frame);
        let drop = ((1.0 - self.reveal.eased()) * self.layout.hidden_drop()).round() as i32;
        let monitor = self.screen().monitor;
        let (left, right, top) = match self.layout.side {
            DockSide::Bottom => {
                let y = self.position.y + top.round() as i32 + drop;
                if y >= monitor.bottom - 2 {
                    return None;
                }
                (left, right, y)
            }
            side => {
                // The bar slides sideways, out of sight at its edge of the screen.
                let slide = if side == DockSide::Left { -drop } else { drop };
                let (l, r) = (
                    self.position.x + left.round() as i32 + slide,
                    self.position.x + right.round() as i32 + slide,
                );
                if r <= monitor.left + 2 || l >= monitor.right - 2 {
                    return None;
                }
                // It needs room above the bar's end, under the menu bar if that shows.
                let y = self.position.y + top.round() as i32;
                let bar = if self.settings.has(Feature::ShowMenuBar) {
                    self.menubar.main().height()
                } else {
                    0
                };
                if y < monitor.top + bar + (56.0 * self.scale) as i32 {
                    return None;
                }
                (l as f32, r as f32, y)
            }
        };
        let x = match self.layout.side {
            DockSide::Bottom => self.position.x,
            _ => 0,
        };
        Some(buddy::Stand {
            left: x + left.round() as i32,
            right: x + right.round() as i32,
            top,
            room: i32::MAX,
        })
    }

    fn redraw(&mut self) {
        self.dirty = false;
        self.frame = self.layout.frame(self.cursor, self.magnify.eased());
        let drop = (1.0 - self.reveal.eased()) * self.layout.hidden_drop();
        let lifts = self.lifts();
        let indicators = self.settings.has(Feature::ShowIndicators);
        let active: Vec<f32> = self
            .active
            .iter()
            .map(|a| if indicators { a.eased() } else { 0.0 })
            .collect();
        let none_running = vec![false; self.running.len()];
        let badges = self.badges();
        let progress: Vec<_> = self
            .apps
            .iter()
            .map(|app| badges::progress(|w| app.kind == apps::Kind::App && app.owns(w)))
            .collect();
        // Coming into view, or leaving: what's under the bar is looked at right away.
        if self.glass.shows() && drop > 0.0 && lens::on() {
            self.look_under_bar();
        }
        let scene = render::Scene {
            icons: &self.icons,
            running: if indicators {
                &self.running
            } else {
                &none_running
            },
            active: &active,
            lifts: &lifts,
            badges: &badges,
            progress: &progress,
            sweep: (self.started.elapsed().as_millis() % SWEEP_MS) as f32 / SWEEP_MS as f32,
            drop,
            edge_strip: self.hiding,
            hidden: self.drag.as_ref().map(|drag| drag.index),
            glass: self.glass.shows() && !self.lens.solid(),
        };
        render::draw(&mut self.canvas, &self.layout, &self.frame, &scene);
        if scene.glass {
            let bar = self.bar(drop);
            let scale = bar.radius / 18.0;
            self.lens
                .paint(&mut self.canvas, self.position, &bar, scale);
        }
        // Coming back from solid: the glass is there before the bar turns see-through.
        if scene.glass && !self.glass.placed() {
            self.sync_glass(drop);
        }
        self.surface.present(self.hwnd, &self.canvas, self.position);
        self.lifts = lifts;
        self.sync_tiles();
        self.sync_glass(drop);
        self.update_label();
        // Magnified or sliding, nothing the pictures show is changing.
        if self.magnify.eased() == 0.0 && self.reveal.settled() {
            self.draw_mirrors();
        }
    }

    /// Puts the glass under the bar where it's drawn now, `drop` pixels down as it hides.
    fn sync_glass(&mut self, drop: f32) {
        let shown = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.hwnd) }
            .as_bool();
        let area = (shown && !self.lens.solid()).then(|| RECT {
            left: self.position.x,
            top: self.position.y,
            right: self.position.x + self.canvas.width() as i32,
            bottom: self.position.y + self.canvas.height() as i32,
        });
        let bar = self.bar(drop);
        self.glass.sync(self.hwnd, area, bar);
    }

    /// Where `render::draw` puts the bar's shape, `drop` pixels down as it hides.
    fn bar(&self, drop: f32) -> glass::Bar {
        bar_shape(&self.layout, &self.frame, drop)
    }

    /// Says which screens want a picture of the Dock: those without it, where it wouldn't be
    /// hiding. They're drawn with the Dock's next frame.
    fn sync_mirrors(&mut self) {
        let mut wanted = Vec::new();
        if self.settings.dock_on == DockOn::Every && !self.autohide {
            let here = self.screen().monitor;
            for screen in shell::screens() {
                let monitor = screen.monitor;
                let covered = (self.settings.hide_over_maximized
                    && self.front_maximized.contains(&monitor))
                    || self.fullscreen == Some(monitor)
                    || running::front_app_window_on(monitor).is_some_and(running::is_fullscreen);
                if monitor != here && !covered {
                    wanted.push(monitor);
                }
            }
        }
        let mut changed = false;
        for (i, mirror) in self.mirrors.iter_mut().enumerate() {
            let monitor = wanted.get(i).copied();
            changed |= mirror.monitor != monitor;
            mirror.monitor = monitor;
            if monitor.is_none() {
                mirror.hide();
            }
        }
        if changed {
            self.dirty = true;
            self.start_animating();
        }
    }

    /// Draws the Dock at rest on every screen that has a picture of it.
    fn draw_mirrors(&mut self) {
        if self.mirrors.iter().all(|mirror| mirror.monitor.is_none()) {
            return;
        }
        let frame = self.layout.frame(0.0, 0.0);
        let indicators = self.settings.has(Feature::ShowIndicators);
        let active: Vec<f32> = (self.active.iter())
            .map(|a| if indicators { a.eased() } else { 0.0 })
            .collect();
        let none_running = vec![false; self.running.len()];
        let lifts = vec![0.0; self.apps.len()];
        let badges = self.badges();
        let progress: Vec<_> = (self.apps.iter())
            .map(|app| badges::progress(|w| app.kind == apps::Kind::App && app.owns(w)))
            .collect();
        let sweep = (self.started.elapsed().as_millis() % SWEEP_MS) as f32 / SWEEP_MS as f32;
        let (width, height) = (self.canvas.width(), self.canvas.height());
        for mirror in &mut self.mirrors {
            let Some(monitor) = mirror.monitor else {
                continue;
            };
            let Some(mut canvas) = Pixmap::new(width, height) else {
                continue;
            };
            let work = shell::screen_at(shell::centre(&monitor)).work;
            let bar = if self.settings.has(Feature::ShowMenuBar) {
                self.menubar.main().height()
            } else {
                0
            };
            let position = dock_position(&self.layout, &monitor, &work, bar);
            let scene = render::Scene {
                icons: &self.icons,
                running: if indicators {
                    &self.running
                } else {
                    &none_running
                },
                active: &active,
                lifts: &lifts,
                badges: &badges,
                progress: &progress,
                sweep,
                drop: 0.0,
                edge_strip: false,
                hidden: None,
                glass: mirror.glass.shows() && !mirror.lens.solid(),
            };
            render::draw(&mut canvas, &self.layout, &frame, &scene);
            let slots: Vec<(HWND, RECT)> = (0..self.apps.len())
                .filter_map(|i| {
                    let window = self.apps[i].tile_window()?;
                    Some((window, icon_place(&self.layout, &frame, position, 0.0, i)?))
                })
                .collect();
            let bar = bar_shape(&self.layout, &frame, 0.0);
            mirror.present(position, canvas, bar, &slots);
        }
    }

    /// The bar's place on the screen while the Dock is fully shown.
    fn bar_on_screen(&self) -> RECT {
        let bar = self.bar(0.0);
        let at = |x: f32, y: f32| (self.position.x + x as i32, self.position.y + y as i32);
        let (left, top) = at(bar.left, bar.top);
        let (right, bottom) = at(bar.left + bar.width, bar.top + bar.height);
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    /// A minimizing window is drawn right under the Dock, where the bent glass would hide it.
    fn under_bar_busy(&self) -> bool {
        self.genie.active() || self.zoom.active()
    }

    /// Notices what's under the bar now. Returns whether that changed.
    fn look_under_bar(&mut self) -> bool {
        let (bar, busy) = (self.bar_on_screen(), self.under_bar_busy());
        self.lens.look(bar, busy)
    }

    /// A window started pouring into its icon, or out of it: the bar turns to plain glass
    /// at once.
    fn clear_for_effect(&mut self) {
        if lens::on() && self.look_under_bar() {
            self.redraw();
        }
    }

    /// Whether glass should bend what's behind it, and the timer that goes with the Dock's and
    /// the menu bar's.
    fn apply_lens(&mut self) {
        let s = &self.settings;
        if s.has(Feature::Glass) {
            crate::win::start_timer(self.hwnd, LENS_TIMER, LENS_MS);
        } else {
            crate::win::stop_timer(self.hwnd, LENS_TIMER);
            self.lens.stop();
            for bar in self.menubar.all_mut() {
                bar.lens.stop();
            }
            for mirror in &mut self.mirrors {
                mirror.lens.stop();
            }
        }
        for mirror in &mut self.mirrors {
            mirror.stale();
        }
        self.dirty = true;
    }

    fn watch_lens(&mut self) {
        let menus: Vec<_> = self.menubar.all_mut().map(|bar| bar.watch_lens()).collect();
        // Nothing to look at while the Dock is hidden, or behind a game's glass-less one.
        let dock = (self.shown() && self.glass.shows()).then(|| {
            let window = RECT {
                left: self.position.x,
                top: self.position.y,
                right: self.position.x + self.canvas.width() as i32,
                bottom: self.position.y + self.canvas.height() as i32,
            };
            let (bar, busy) = (self.bar_on_screen(), self.under_bar_busy());
            let (redraw, tick) = self.lens.watch(window, bar, busy);
            if redraw {
                self.redraw();
            }
            tick
        });
        let mut redraw_mirrors = false;
        let pictures: Vec<_> = (self.mirrors.iter_mut())
            .map(|mirror| {
                let (window, bar) = mirror.shown()?;
                let (redraw, tick) = mirror.lens.watch(window, bar, false);
                if redraw {
                    mirror.stale();
                    redraw_mirrors = true;
                }
                Some(tick)
            })
            .collect();
        if redraw_mirrors {
            self.draw_mirrors();
        }
        // All the bars' wallpaper comes from one read.
        let menus = (self.menubar.all_mut().zip(menus))
            .filter_map(|(bar, tick)| tick.map(|tick| (&mut bar.lens, tick)));
        let dock = dock.map(|tick| (&mut self.lens, tick));
        let pictures = (self.mirrors.iter_mut().zip(pictures))
            .filter_map(|(mirror, tick)| tick.map(|tick| (&mut mirror.lens, tick)));
        lens::ask(menus.chain(dock).chain(pictures), self.hwnd, WM_LENS);
    }

    /// Reads afresh what the extra items in the bar show, where one is asked for.
    fn read_extras(&mut self) {
        let wanted = |extra: Extra| self.settings.extras[extra as usize] != Shown::Never;
        let s = &self.settings;
        let wanted = devices::Wanted {
            charges: s.has(Feature::MenuBarDeviceBattery) && s.has(Feature::ShowMenuBar),
            bluetooth: wanted(Extra::Bluetooth),
            mirroring: wanted(Extra::Mirroring),
            focus: wanted(Extra::Focus),
        };
        devices::refresh(wanted, self.menubar.main().hwnd, WM_EXTRAS);
        self.show_extras();
    }

    /// Puts in the bar the extra items that show now.
    fn show_extras(&mut self) {
        let seen = devices::seen();
        let mut looks = Vec::new();
        // Right to left.
        for extra in [
            Extra::Bluetooth,
            Extra::Display,
            Extra::Mirroring,
            Extra::Focus,
            Extra::Timer,
        ] {
            let chosen = self.settings.extras[extra as usize];
            if chosen == Shown::Never && extra != Extra::Timer {
                continue;
            }
            let (active, on, text) = match extra {
                // Nothing to show without a radio, or before the first answer.
                Extra::Bluetooth => match seen.bluetooth.on {
                    Some(on) => (on, on, None),
                    None => continue,
                },
                Extra::Display => (devices::screens() > 1, true, None),
                Extra::Mirroring => (seen.duplicating, true, None),
                Extra::Focus => match seen.focus {
                    Some(state) => {
                        let on = state != focus::State::Off;
                        (on, on, None)
                    }
                    None => continue,
                },
                Extra::Timer => {
                    let left = TIMER.get().left(Instant::now());
                    (left.is_some(), true, left.map(timer::text))
                }
            };
            // A timer that's running keeps its item, or there'd be no way to stop it.
            if chosen.shows(active) || extra == Extra::Timer && active {
                looks.push(menubar::ExtraLook { extra, on, text });
            }
        }
        let charges = if self.settings.has(Feature::MenuBarDeviceBattery) {
            seen.bluetooth.charges()
        } else {
            Vec::new()
        };
        for bar in self.menubar.all_mut() {
            bar.set_extras(looks.clone());
            bar.set_charges(charges.clone());
        }
    }

    /// Shows the keyboard language of the app in front in the menu bar.
    fn update_language(&mut self) {
        if self.settings.has(Feature::MenuBarLanguage) {
            let code = language::code(language::current());
            for bar in self.menubar.all_mut() {
                bar.set_language(&code);
            }
        }
    }

    /// Marks the app whose window is in front. A newly built dock shows it straight away;
    /// otherwise the indicator moves smoothly from one app to the next.
    fn update_active(&mut self) {
        let window = running::foreground_window()
            .and_then(|hwnd| self.windows.iter().find(|window| window.hwnd == hwnd));
        let front = window.and_then(|window| self.apps.iter().position(|app| app.owns(window)));
        self.front_member = front.zip(window).and_then(|(i, window)| {
            let members = self.apps[i].members.iter();
            members.into_iter().find(|m| m.owns(window)).cloned()
        });
        self.front = front;
        if let Some(app) = front.and_then(|i| self.apps.get(i)) {
            self.attention.remove(&app.key());
        }
        let name = self
            .front_app()
            .map_or("Desktop", |app| app.name.as_str())
            .to_owned();
        for bar in self.menubar.all_mut() {
            bar.set_app_name(&name);
        }
        self.update_language();
        self.look_at_filled_screens();
        let rebuilt = self.active.len() != self.apps.len();
        if rebuilt {
            self.active = (0..self.apps.len())
                .map(|_| Animated::new(0.0, 0.15, 0.15))
                .collect();
        }
        for (i, active) in self.active.iter_mut().enumerate() {
            active.target = if Some(i) == front { 1.0 } else { 0.0 };
            if rebuilt {
                active.value = active.target;
            }
        }
        if rebuilt {
            self.redraw();
        } else {
            self.start_animating();
        }
    }

    /// Looks at which screens windows fill, for what hides there. The front app and its name
    /// stay as they are, so this can run while a menu of Limani's own is in front.
    fn look_at_filled_screens(&mut self) {
        // A maximized app hides the menu bar and Dock, none does on the desktop. The
        // foreground window alone can't tell:
        // after the last app is minimized Windows may leave that window, its hidden taskbar
        // or the dock in front, so then the window actually showing on top decides.
        let foreground = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        let front_window = if foreground.is_invalid() || running::is_desktop(foreground) {
            None
        } else if running::is_own(foreground)
            || unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(foreground).as_bool() }
            || running::is_shell(foreground)
        {
            running::front_app_window()
        } else {
            Some(foreground)
        };
        let season_allowed = self.season_allowed();
        self.front_maximized = maximized_screens(front_window);
        self.sync_hiding();
        // The season effect goes or comes back with a window at once, not at its timer's turn.
        if self.settings.season > 0 && self.season_allowed() != season_allowed {
            self.seasons_tick();
        }
    }

    /// The badge on each app's icon.
    fn badges(&self) -> Vec<Option<Rc<badges::Badge>>> {
        let badges = badges::all();
        if badges.is_empty() {
            return Vec::new();
        }
        self.apps
            .iter()
            .map(|app| {
                let mine =
                    |b: &&Rc<badges::Badge>| app.kind == apps::Kind::App && app.owns(&b.window);
                badges.iter().rev().find(mine).cloned()
            })
            .collect()
    }

    /// Shows the hovered app's name above its icon, following the icon as it grows and
    /// bounces. The previews show the names of the windows instead, so they replace it.
    fn update_label(&mut self) {
        let hovered = self
            .hovered_icon
            .filter(|_| self.shown() && !self.preview.visible());
        let placed = hovered.and_then(|i| {
            Some((
                self.apps.get(i)?,
                *self.frame.lefts.get(i)?,
                *self.frame.sizes.get(i)?,
                self.lifts.get(i).copied().unwrap_or(0.0),
            ))
        });
        let Some((app, left, size, lift)) =
            placed.filter(|(app, ..)| app.kind != apps::Kind::Spacer)
        else {
            self.label.hide();
            return;
        };
        let icon_bottom = (self.layout.thickness() - self.layout.pad) as f32;
        let icon_top = (icon_bottom - size - lift.min(icon_bottom - size).max(0.0)).round();
        let gap = (8.0 * self.scale).round() as i32;
        let (left, top, right, bottom) =
            self.layout
                .to_window(left, icon_top, left + size, icon_top + size);
        let icon = RECT {
            left: self.position.x + left.round() as i32,
            top: self.position.y + top.round() as i32,
            right: self.position.x + right.round() as i32,
            bottom: self.position.y + bottom.round() as i32,
        };
        let screen = self.screen().monitor;
        let name = app.name.clone();
        let side = self.layout.side;
        self.label
            .show_off(&name, off_icon(side, icon, gap), side, &screen);
    }

    fn start_animating(&mut self) {
        if !self.animating && !self.settled() {
            self.animating = true;
            self.last_tick = Instant::now();
        }
    }

    /// Draws the next frame.
    fn tick(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        // Only the menu bar may be moving: then the dock needs no new frame.
        let dock_moving = !self.dock_settled();
        if self.menubar.all().any(menubar::MenuBar::sliding) {
            self.step_bars(crate::win::cursor());
            self.keep_bar_stepping();
        }
        self.magnify.step(elapsed);
        self.reveal.step(elapsed);
        for active in &mut self.active {
            active.step(elapsed);
        }
        if dock_moving {
            self.redraw();
        }
        self.floating.step(now);
        self.zoom.step(now);
        self.genie.step(now);
        if self.settled() {
            self.animating = false;
        }
    }

    /// Looks at the taskbar's pins and the open windows again, rebuilding the dock if the set
    /// of apps changed. Returns true when the dock changed size and needs placing again.
    fn refresh(&mut self, reload_pins: bool) -> bool {
        // The dock is being rearranged by hand: look again once the icon is dropped.
        if self.drag.is_some() {
            self.refresh_waiting = Some(self.refresh_waiting.unwrap_or(false) || reload_pins);
            return false;
        }
        if reload_pins {
            self.pins = apps::pinned();
            // A pin taken out of the dock and then unpinned from the taskbar is forgotten, so
            // pinning it again brings it back. An empty list may be a failed read: keep all.
            if !self.pins.is_empty() {
                let pins = &self.pins;
                let before = self.list.removed.len();
                self.list
                    .removed
                    .retain(|key| pins.iter().any(|pin| pin.key() == *key));
                if self.list.removed.len() != before {
                    self.list.save();
                }
            }
        }
        let mut kept: Vec<apps::App> = self.list.kept.iter().map(apps::App::from_kept).collect();
        let mut pins = self.pins.clone();
        if self.settings.has(Feature::AllApps) {
            pins.insert(0, apps::all_apps());
        }
        if self.settings.has(Feature::StartButton) {
            pins.insert(0, apps::start_menu());
        }
        // The apps in groups leave the dock to the groups' icons.
        let without_grouped;
        let mut list = &self.list;
        if self.settings.has(Feature::AppGroups) && !self.list.groups.is_empty() {
            let pool: Vec<apps::App> = pins.iter().chain(&kept).cloned().collect();
            let (groups, inside) = apps::grouped(&self.list.groups, &pool);
            kept.extend(groups);
            let mut hidden = self.list.clone();
            hidden.removed.extend(inside);
            without_grouped = hidden;
            list = &without_grouped;
        }
        let mut docked = dock_list::docked(pins, kept, list, apps::App::key, apps::App::spacer);
        // Start, then Apps, begin at the front of the Dock, until dragged elsewhere.
        for key in [apps::ALL_APPS_KEY, apps::START_KEY] {
            if !self.list.order.iter().any(|k| k == key)
                && let Some(at) = docked.iter().position(|a| a.key() == key)
            {
                let icon = docked.remove(at);
                docked.insert(0, icon);
            }
        }
        self.windows = running::taskbar_windows(self.settings.has(Feature::OtherDesktops));
        self.genie.tidy();
        let mut apps = apps::arrange(&docked, &self.windows, &mut self.unpinned_order);
        let pinned = docked.len();
        self.note_recent(&apps[..pinned], &apps[pinned..]);
        self.note_opened(&apps);
        // Recent apps that aren't open again follow the running ones, newest first.
        if self.settings.has(Feature::RecentApps) {
            for kept in &self.list.recent {
                let app = apps::App::from_kept(kept);
                if !apps.iter().any(|a| a.key() == app.key()) {
                    apps.push(app);
                }
            }
        }
        let running_end = apps.len();
        // Minimized windows' tiles come first past the divider, oldest first.
        let minimized: Vec<HWND> = self
            .windows
            .iter()
            .map(|w| w.hwnd)
            .filter(|&w| running::is_minimized(w))
            .collect();
        self.minimized_order.retain(|w| minimized.contains(w));
        for &window in &minimized {
            if !self.minimized_order.contains(&window) {
                self.minimized_order.push(window);
            }
        }
        if self.settings.has(Feature::MinimizedTiles) {
            for &window in &self.minimized_order {
                apps.push(apps::App::window_tile(
                    window,
                    preview::window_title(window),
                ));
            }
        }
        let settings = &self.settings;
        apps.extend(self.stacks.iter().cloned());
        apps.extend(
            self.folders
                .iter()
                .filter(|folder| match folder.kind {
                    apps::Kind::Downloads => settings.has(Feature::ShowDownloads),
                    apps::Kind::RecycleBin => settings.has(Feature::ShowRecycleBin),
                    _ => true,
                })
                .cloned(),
        );
        let breaks = section_breaks(pinned, running_end);
        // A launched app whose new window has appeared stops bouncing.
        let now = Instant::now();
        for (key, launch) in &mut self.launches {
            let Some(app) = apps.iter().find(|app| app.key() == *key) else {
                continue;
            };
            let count = self.windows.iter().filter(|w| app.owns(w)).count();
            if count > launch.windows_before {
                launch.land(now);
            }
        }
        let running: Vec<bool> = apps
            .iter()
            .map(|app| self.windows.iter().any(|window| app.owns(window)))
            .collect();

        let keys: Vec<String> = apps.iter().map(apps::App::key).collect();
        let same_apps = keys == self.apps.iter().map(apps::App::key).collect::<Vec<_>>()
            && breaks == self.breaks;
        if let Some(index) = self.preview.app {
            if same_apps {
                // They stay open, however they were opened and however many windows are left.
                self.open_preview(index, true);
            } else {
                self.hide_preview();
                self.hide_unless_pointer_near();
            }
        }
        if same_apps && running == self.running {
            return false;
        }
        self.running = running;
        if same_apps {
            self.redraw();
            return false;
        }

        self.icon_cache.retain(|key, _| keys.contains(key));
        let custom = self.settings.has(Feature::CustomIcons);
        self.icons = apps
            .iter()
            .map(|app| {
                let (layout, cache) = (&self.layout, &mut self.icon_cache);
                cache
                    .entry(app.key())
                    .or_insert_with(|| Rc::new(load_icon(app, layout, custom)))
                    .clone()
            })
            .collect();
        let resized = apps.len() != self.apps.len()
            || breaks != self.breaks
            || slot_widths(&apps) != slot_widths(&self.apps);
        // The front app's icon may have moved: find it again, so nothing that acts on the
        // front app, Force Quit above all, gets its neighbour.
        self.front = self.front.and_then(|i| self.apps.get(i)).and_then(|front| {
            let key = front.key();
            apps.iter().position(|app| app.key() == key)
        });
        // What is kept by place goes with its app: the glow under the front one would
        // otherwise stay at the old place, under whichever app took it.
        let old_keys: Vec<String> = self.apps.iter().map(apps::App::key).collect();
        self.active = carry_by_key(&old_keys, &keys, std::mem::take(&mut self.active), || {
            Animated::new(0.0, 0.15, 0.15)
        });
        self.apps = apps;
        self.breaks = breaks;
        self.docked_end = pinned;
        if resized {
            let sizes = (self.layout.icon, self.layout.big);
            self.rebuild_layout();
            // The icons shrink when there are too many for the screen.
            if sizes != (self.layout.icon, self.layout.big) {
                self.reload_icons();
            }
        }
        self.redraw();
        resized
    }

    /// Apps that were running unkept at the last look and have closed since join the front
    /// of the recent apps; ones kept in the dock since leave them. Limani itself never joins.
    fn note_recent(&mut self, docked: &[apps::App], running: &[apps::App]) {
        let own = std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().to_lowercase());
        let gone: Vec<&apps::App> = self
            .running_unpinned
            .iter()
            .filter(|app| !running.iter().any(|r| r.key() == app.key()))
            .collect();
        // With other desktops' windows left out of the Dock, an app away on one of those is
        // gone from here without having closed.
        let elsewhere = if gone.is_empty() || self.settings.has(Feature::OtherDesktops) {
            Vec::new()
        } else {
            running::taskbar_windows(true)
        };
        let (away, gone): (Vec<&apps::App>, Vec<&apps::App>) = gone
            .into_iter()
            .partition(|app| elsewhere.iter().any(|w| app.owns(w)));
        let away: Vec<apps::App> = away.into_iter().cloned().collect();
        let closed: Vec<dock_list::Kept> = gone
            .into_iter()
            .filter(|app| app.exe.is_none() || app.exe != own)
            .filter_map(apps::App::to_kept)
            .collect();
        let before = self.list.recent.clone();
        let key = |kept: &dock_list::Kept| apps::App::from_kept(kept).key();
        dock_list::add_recent(&mut self.list.recent, closed, key);
        self.list
            .recent
            .retain(|kept| !docked.iter().any(|d| d.key() == key(kept)));
        if self.list.recent != before {
            self.list.save();
        }
        // Those away are watched still, to be noted when they do close.
        self.running_unpinned = running.iter().cloned().chain(away).collect();
    }

    /// Apps that have started since the last look go to the front of the recent items. The
    /// apps running when Limani starts are only noted, not counted as opened.
    fn note_opened(&mut self, apps: &[apps::App]) {
        let running: Vec<&apps::App> = apps
            .iter()
            .filter(|app| self.windows.iter().any(|w| app.owns(w)))
            .collect();
        let keys: Vec<String> = running.iter().map(|app| app.key()).collect();
        if let Some(before) = self.running_keys.replace(keys) {
            let opened = running
                .iter()
                .filter(|app| !before.contains(&app.key()))
                .filter_map(|app| recent_entry(app))
                .collect();
            self.recent_items.note_opened(opened);
        }
    }

    /// How long the Dock may be along its edge of its screen: past that its icons shrink.
    fn room(&self) -> Option<u32> {
        let screen = self.screen().monitor;
        let bar = if self.settings.has(Feature::ShowMenuBar) {
            self.menubar.main().height()
        } else {
            0
        };
        Some(dock_room(
            self.settings.dock_side.vertical(),
            &screen,
            bar,
            self.scale,
        ))
    }

    fn rebuild_layout(&mut self) {
        self.room = self.room();
        self.layout = new_layout(
            self.apps.len(),
            self.scale,
            &self.settings,
            &self.breaks,
            slot_widths(&self.apps),
            self.room,
        );
        let (width, height) = self.layout.size();
        self.canvas = Pixmap::new(width, height).expect("dock size is valid");
        if let Some(surface) = Surface::new(width, height) {
            self.surface = surface;
        }
        self.frame = self.layout.frame(self.cursor, self.magnify.eased());
    }

    /// Loads every icon again, for a new size or look.
    fn reload_icons(&mut self) {
        self.icon_cache.clear();
        let layout = &self.layout;
        let custom = self.settings.has(Feature::CustomIcons);
        self.icons = self
            .apps
            .iter()
            .map(|app| {
                let icon = Rc::new(load_icon(app, layout, custom));
                self.icon_cache.insert(app.key(), icon.clone());
                icon
            })
            .collect();
    }

    /// Looks whether the Recycle Bin filled up or emptied, and if so redraws its icon.
    fn check_recycle_bin(&mut self) {
        let full = apps::recycle_bin_full();
        if full == self.recycle_bin_full {
            return;
        }
        self.recycle_bin_full = full;
        let Some(index) = self
            .apps
            .iter()
            .position(|app| app.kind == apps::Kind::RecycleBin)
        else {
            return;
        };
        let custom = self.settings.has(Feature::CustomIcons);
        let icon = Rc::new(load_icon(&self.apps[index], &self.layout, custom));
        self.icon_cache.insert(self.apps[index].key(), icon.clone());
        self.icons[index] = icon;
        self.redraw();
    }

    /// Loads the icon of the app with `key` again, after it was given a picture or lost one.
    fn reload_icon(&mut self, key: &str) {
        self.icon_cache.remove(key);
        let custom = self.settings.has(Feature::CustomIcons);
        for i in 0..self.apps.len() {
            if self.apps[i].key() == key {
                let icon = Rc::new(load_icon(&self.apps[i], &self.layout, custom));
                self.icon_cache.insert(key.to_string(), icon.clone());
                self.icons[i] = icon;
            }
        }
        self.redraw();
    }

    /// Reads the folders added to the dock again, naming each as File Explorer does.
    fn load_stacks(&mut self) {
        self.stacks = self
            .list
            .stacks
            .iter()
            .map(|path| apps::stack(path))
            .collect();
    }

    /// Passes the on/off settings to the parts that keep their own copy.
    fn apply_features(&mut self) {
        let s = &self.settings;
        hotkeys::set_shortcuts(hotkeys::Shortcuts {
            numbers: s.has(Feature::NumberHotkeys),
            win_s: s.has(Feature::SpotlightWinS),
            app_switcher: s.has(Feature::AppSwitcher),
            win_tap: s.win_key,
            cycle_windows: s.has(Feature::CycleWindows),
            force_quit: s.has(Feature::ForceQuitWindow),
            hide: s.has(Feature::HideShortcuts),
            screenshots: s.has(Feature::Screenshots),
            quick_look: s.has(Feature::QuickLook),
            settings: s.has(Feature::SettingsShortcut),
            custom: s.spotlight_shortcut,
        });
        clipboard::set_on(self.menubar.main().hwnd, s.has(Feature::ClipboardHistory));
        shake::set_on(s.has(Feature::ShakePointer));
        desktop_click::set_on(s.has(Feature::ClickWallpaper), self.hwnd, WM_DESKTOP_CLICK);
        badges::set_on(s.has(Feature::Badges), self.hwnd, WM_BADGES);
        spotlight::set_run_as_admin(s.has(Feature::SpotlightRunAsAdmin));
        search::set_remembering(s.has(Feature::SpotlightHistory));
        spotlight::set_engine(s.search_engine);
        spotlight::set_sources(search::Sources {
            apps: s.has(Feature::SpotlightApps),
            settings: s.has(Feature::SpotlightSettings),
            folders: s.has(Feature::SpotlightFolders),
            documents: s.has(Feature::SpotlightDocuments),
            calculator: s.has(Feature::SpotlightCalculator),
            web: s.has(Feature::SpotlightWeb),
            only_files: false,
        });
        let parts = menubar::Parts {
            status: s.has(Feature::MenuBarStatus),
            volume: s.has(Feature::MenuBarVolume),
            network: s.has(Feature::MenuBarNetwork),
            battery: s.has(Feature::MenuBarBattery),
            battery_percent: s.has(Feature::MenuBarBatteryPercent),
            wifi: s.has(Feature::WifiMenu),
            tray: s.has(Feature::MenuBarTray),
            tray_arrow: s.has(Feature::MenuBarTrayArrow),
            date: s.has(Feature::MenuBarDate),
            clock: menubar::ClockFormat {
                weekday: s.has(Feature::ClockWeekday),
                seconds: s.has(Feature::ClockSeconds),
                hour24: s.has(Feature::Clock24Hour),
            },
            now_playing: s.has(Feature::NowPlaying),
            visualizer: s.has(Feature::MusicVisualizer),
            stats: s.has(Feature::MenuBarStats),
            control_center: s.has(Feature::ControlCenter),
            spotlight: s.has(Feature::MenuBarSpotlight),
            language: s.has(Feature::MenuBarLanguage),
            background: s.has(Feature::MenuBarBackground),
        };
        for bar in self.menubar.all_mut() {
            bar.set_parts(parts);
        }
        // The clock may now change every second, or every minute.
        let next_tick = self.menubar.main().ms_to_next_tick();
        crate::win::start_timer(self.menubar.main().hwnd, CLOCK_TIMER, next_tick);
        for bar in self.menubar.all_mut() {
            bar.set_off(!s.has(Feature::ShowMenuBar));
        }
        glass::set_on(s.has(Feature::Glass));
        glass::set_tinted(s.liquid_glass == settings::LiquidGlass::Tinted);
        self.apply_stats();
        self.read_extras();
        self.apply_lens();
        let s = &self.settings;
        for bar in self.menubar.all_mut() {
            bar.draw();
        }
        if !s.has(Feature::AttentionBounce) {
            self.attention.clear();
        }
        self.update_language();
        self.apply_title_genie();
    }

    /// Starts or stops looking at the computer for the menu bar's readout.
    fn apply_stats(&mut self) {
        let hwnd = self.menubar.main().hwnd;
        let on =
            self.settings.has(Feature::MenuBarStats) && self.settings.has(Feature::ShowMenuBar);
        if !on {
            crate::win::stop_timer(hwnd, STATS_TIMER);
            self.stats.reset();
            for bar in self.menubar.all_mut() {
                bar.set_usage(None);
            }
        } else if self.menubar.main().usage().is_none() {
            let usage = self.stats.read();
            for bar in self.menubar.all_mut() {
                bar.set_usage(Some(usage));
            }
            // The processor and network need a second look to say anything, so it's soon.
            crate::win::start_timer(hwnd, STATS_TIMER, STATS_MS / 2);
        }
    }

    /// Takes on new settings. Returns whether the dock changed size, so it needs placing again.
    /// `live` is a slider still being dragged: the icons are then resized from the ones
    /// already loaded, which is quick, and loaded again once it's let go.
    fn apply_settings(&mut self, settings: settings::Settings, live: bool) -> bool {
        // A slider let go where it last was still has the icons to load again.
        if settings == self.settings && (live || self.rough_from.is_none()) {
            return false;
        }
        if settings.start_at_login != self.settings.start_at_login {
            shell::set_start_at_login(settings.start_at_login);
        }
        let folders_changed = [
            Feature::ShowDownloads,
            Feature::ShowRecycleBin,
            Feature::RecentApps,
            Feature::AllApps,
            Feature::StartButton,
            Feature::AppGroups,
            Feature::OtherDesktops,
        ]
        .iter()
        .any(|&f| settings.has(f) != self.settings.has(f));
        // What the icons' pictures were loaded for: the sizes, and what changes how they look.
        let drawn_for = |d: &Dock| {
            (
                d.layout.icon,
                d.layout.big,
                d.settings.has(Feature::CustomIcons),
                d.settings.appearance,
                d.settings.accent,
            )
        };
        let icons_for = drawn_for(self);
        // A change of edge asked for isn't Explorer pushing back: it isn't counted as a retry.
        if settings.dock_side != self.settings.dock_side {
            self.work_area_retries = 0;
        }
        self.settings = settings;
        self.buddy_sync();
        self.seasons_sync();
        self.apply_reveal_speed();
        self.apply_features();
        self.equalizer_sync();
        if folders_changed {
            self.refresh(false);
        }
        self.hide_preview();
        self.rebuild_layout();
        // The pictures stay when none of that changed, as when only the space between icons
        // or the distance from the edge did: loading them all again takes about 60 ms.
        let drawn = drawn_for(self);
        let same = drawn == icons_for && self.icons.len() == self.apps.len();
        if same && (live || self.rough_from.is_none()) {
            self.redraw();
            return true;
        }
        // Only the sizes changed, and a slider is still moving.
        let resize = live && same_look(&drawn, &icons_for);
        if resize {
            let from = self
                .rough_from
                .get_or_insert_with(|| self.icon_cache.clone());
            let layout = &self.layout;
            let custom = self.settings.has(Feature::CustomIcons);
            let mut cache = HashMap::new();
            self.icons = self
                .apps
                .iter()
                .map(|app| {
                    let key = app.key();
                    let resized = from.get(&key).and_then(|icon| resized_icon(icon, layout));
                    let icon = Rc::new(resized.unwrap_or_else(|| load_icon(app, layout, custom)));
                    cache.insert(key, icon.clone());
                    icon
                })
                .collect();
            self.icon_cache = cache;
            self.redraw();
            return true;
        }
        self.rough_from = None;
        // Icons are drawn from pictures loaded at the old size.
        self.reload_icons();
        self.redraw();
        true
    }

    /// Clicking an icon works like the taskbar: start the app if it isn't running, bring its
    /// window to the front, minimize it if it's already in front, and with several windows
    /// step through them. `new_window` (shift- or middle-click) always starts another one.
    fn click(&self, index: usize, new_window: bool) -> Option<Click> {
        self.click_app(self.apps.get(index)?, new_window)
    }

    /// What a click on `app` does, whether it's an icon of the Dock's or in a group.
    fn click_app(&self, app: &apps::App, new_window: bool) -> Option<Click> {
        if app.kind == apps::Kind::Spacer {
            return None;
        }
        if app.kind == apps::Kind::Window {
            return app.tile_window().map(Click::Activate);
        }
        if app.kind != apps::Kind::App {
            return Some(Click::Open(app.clone()));
        }
        let mut windows: Vec<HWND> = self
            .windows
            .iter()
            .filter(|window| app.owns(window))
            .map(|window| window.hwnd)
            .collect();
        running::keep_here(&mut windows);
        // The second click of a double-click doesn't start a second copy.
        let double = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
        let double = std::time::Duration::from_millis(u64::from(double));
        let starting = self
            .last_launch
            .as_ref()
            .is_some_and(|(key, at)| *key == app.key() && at.elapsed() < double);
        if !new_window && windows.is_empty() && starting {
            return None;
        }
        if new_window || windows.is_empty() {
            return Some(Click::Launch(app.clone()));
        }
        if windows.len() == 1 {
            let only = windows[0];
            return Some(if running::is_in_front(only) {
                Click::Minimize(only)
            } else {
                Click::Activate(only)
            });
        }
        let most_recent = windows[0];
        if !windows.iter().any(|&hwnd| running::is_in_front(hwnd)) {
            // Another app is in front: all of this app's open windows come forward, as on
            // macOS. With every window minimized, the most recent one comes back.
            let all_minimized = windows.iter().all(|&hwnd| running::is_minimized(hwnd));
            return Some(if all_minimized {
                Click::Activate(most_recent)
            } else {
                Click::ActivateApp(windows)
            });
        }
        // Already in front: each click steps to the next window, in a fixed order, so repeated
        // clicks visit every window instead of bouncing between the two most recent.
        windows.sort_by_key(|hwnd| hwnd.0 as usize);
        let in_front = windows.iter().position(|&hwnd| running::is_in_front(hwnd));
        Some(Click::Activate(match in_front {
            Some(i) => windows[(i + 1) % windows.len()],
            None => most_recent,
        }))
    }

    /// Mice can report movement far more often than the screen refreshes, so a move only
    /// records where the pointer is; the next animation frame draws it.
    fn pointer_entered(&mut self, x: i32, y: i32) {
        self.cursor = self.layout.to_row(x, y).0 as f32;
        self.hover_icon(self.layout.hit(&self.frame, x, y));
        self.magnify.target = 1.0;
        // A hidden Dock's last row of pixels is at the edge too: it waits like the edge.
        if self.settings.reveal_delay > 0.0 && self.hides() && self.reveal.target == 0.0 {
            self.edge_reached();
        } else {
            self.reveal.target = 1.0;
        }
        self.dirty = true;
        self.start_animating();
    }

    /// The pointer reached the bottom edge of the screen away from the dock: show it without
    /// magnifying anything.
    fn edge_reached(&mut self) {
        if self.reveal.target == 1.0 {
            return;
        }
        // With a delay set, the pointer has to stay at the edge that long first.
        let delay = self.settings.reveal_delay;
        if delay > 0.0 && self.hides() {
            if !self.reveal_pending {
                self.reveal_pending = true;
                self.start_timer(REVEAL_TIMER, (delay * 1000.0) as u32);
            }
            return;
        }
        self.reveal.target = 1.0;
        self.start_animating();
    }

    /// The delay ran out: the Dock comes if the pointer is still at the bottom edge.
    fn reveal_due(&mut self) {
        self.stop_timer(REVEAL_TIMER);
        self.reveal_pending = false;
        let cursor = crate::win::cursor();
        let screen = self.screen().monitor;
        if at_edge(cursor, &screen, self.settings.dock_side) {
            self.reveal.target = 1.0;
            self.start_animating();
        }
    }

    /// Takes the lengths of the Dock's slide and of the genie effect from the settings.
    fn apply_reveal_speed(&mut self) {
        self.reveal.up_seconds = self.settings.reveal_seconds;
        self.reveal.down_seconds = self.settings.reveal_seconds * 1.25;
        self.genie.seconds = self.settings.genie_seconds;
        self.genie.side = self.settings.dock_side;
    }

    /// The pointer left the dock. Windows also says this while the pointer is still over it
    /// (when a menu opens, or the dock changes size), so the magnification always resets and
    /// tracking starts afresh with the next mouse move; if the pointer is still there, that
    /// move magnifies again straight away.
    fn pointer_left_dock(&mut self) {
        self.tracking = false;
        // While a button is down the dock holds the pointer; it looks again on release.
        if self.press.is_some() || self.drag.is_some() {
            return;
        }
        self.magnify.target = 0.0;
        self.hovered_icon = None;
        self.label.hide();
        self.stop_timer(PREVIEW_SHOW_TIMER);
        if self.preview.visible() {
            self.start_timer(PREVIEW_HIDE_TIMER, PREVIEW_HIDE_MS);
        }
        self.hide_unless_pointer_near();
    }

    /// The screen the dock is on.
    fn screen(&self) -> shell::Screen {
        shell::screen_at(self.home)
    }

    /// A full-screen app fills the Dock's screen.
    fn fullscreen_here(&self) -> bool {
        self.fullscreen == Some(self.screen().monitor)
    }

    /// The screen a full-screen app in front fills, if any; see `fullscreen`.
    fn front_fullscreen(&mut self) -> Option<RECT> {
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        let mut place = RECT::default();
        if front.is_invalid() || unsafe { GetWindowRect(front, &mut place) }.is_err() {
            self.told_fullscreen = None;
            return None;
        }
        if self.told_fullscreen != Some((front, place)) {
            self.told_fullscreen = None;
        }
        (self.told_fullscreen.is_some() || running::is_fullscreen(front))
            .then(|| shell::screen_at(shell::centre(&place)).monitor)
    }

    fn start_timer(&self, id: usize, ms: u32) {
        crate::win::start_timer(self.hwnd, id, ms);
    }

    fn stop_timer(&self, id: usize) {
        crate::win::stop_timer(self.hwnd, id);
    }

    /// The pointer moved onto icon `index` (or between icons). With previews already open
    /// they follow straight away; otherwise they appear once the pointer has rested a moment.
    fn hover_icon(&mut self, index: Option<usize>) {
        if self.drag.is_some() {
            return;
        }
        self.stop_timer(PREVIEW_HIDE_TIMER);
        let Some(index) = index else { return };
        if self.hovered_icon == Some(index) {
            return;
        }
        self.hovered_icon = Some(index);
        if self.preview.visible() {
            self.show_preview(index);
        } else {
            self.start_timer(PREVIEW_SHOW_TIMER, PREVIEW_SHOW_MS);
        }
        self.update_label();
    }

    /// Opens the previews for icon `index` above it, or closes them if it has no windows.
    fn show_preview(&mut self, index: usize) {
        self.open_preview(index, false);
    }

    /// Opens the previews for icon `index`; `asked` opens them even where hovering wouldn't,
    /// as when they're already open and a window of theirs has changed.
    fn open_preview(&mut self, index: usize, asked: bool) {
        let windows = self.app_windows(index);
        let hover = PreviewWhen::of(&self.settings.features);
        if windows.is_empty() || !self.shown() || !(asked || hover.opens(windows.len())) {
            let was_open = self.preview.visible();
            self.preview.hide();
            self.update_peek();
            // Its last window closed from the previews: the pointer may be far from the Dock.
            if was_open {
                self.hide_unless_pointer_near();
            }
            return;
        }
        let (Some(&left), Some(&size)) = (self.frame.lefts.get(index), self.frame.sizes.get(index))
        else {
            return;
        };
        // Just past where a fully magnified icon reaches, so the two never overlap.
        let icon_top = self.layout.thickness() - self.layout.pad - self.layout.big;
        let gap = (6.0 * self.scale).round() as i32;
        let middle = left + size / 2.0;
        let far = (icon_top as i32 - gap) as f32;
        let (x, y, ..) = self.layout.to_window(middle, far, middle, far);
        let anchor = POINT {
            x: self.position.x + x.round() as i32,
            y: self.position.y + y.round() as i32,
        };
        let side = self.layout.side;
        let screen = self.screen().monitor;
        let icon = self.icons.get(index).and_then(|icon| icon.large.clone());
        // The app's name goes before the panel takes its picture of what's behind.
        if !self.preview.visible() {
            self.label.hide();
        }
        self.preview
            .show(index, &windows, icon.as_ref(), anchor, side, &screen);
        // Redrawn under a resting pointer, as when a window's title changes.
        if self.tracking_preview {
            let (x, y) = win::cursor_in(self.preview.hwnd);
            self.preview.hover(x, y, icon.as_ref());
        }
        self.update_peek();
        self.update_label();
    }

    fn hide_preview(&mut self) {
        self.stop_timer(PREVIEW_SHOW_TIMER);
        self.stop_timer(PREVIEW_HIDE_TIMER);
        self.stop_timer(PEEK_TIMER);
        self.peek.hide();
        self.preview.hide();
        self.tracking_preview = false;
        self.update_label();
    }

    /// Follows the hovered preview: once peeking, switches to its window straight away,
    /// otherwise peeks after the pointer rests a moment. Stops with no preview under it.
    fn update_peek(&mut self) {
        match self.preview.hovered_window() {
            // Windows has nothing to show of a window on another desktop.
            Some(window)
                if self.settings.has(Feature::PeekPreviews)
                    && !running::on_other_desktop(window) =>
            {
                if self.peek.showing() {
                    self.peek.show(window, self.preview.hwnd);
                } else if self.peek.wait_for(window) {
                    self.start_timer(PEEK_TIMER, PEEK_MS);
                }
            }
            _ => {
                self.stop_timer(PEEK_TIMER);
                self.peek.hide();
            }
        }
    }

    /// The running apps for the app switcher, most recently used first, each with its
    /// windows front to back and its large Dock icon.
    fn switcher_entries(&self) -> Vec<switcher::Entry> {
        let mut keys: Vec<String> = Vec::new();
        let mut entries: Vec<switcher::Entry> = Vec::new();
        let all_desktops = self.settings.has(Feature::OtherDesktops);
        let mut windows = running::taskbar_windows(all_desktops);
        running::by_last_use(&mut windows);
        for window in windows {
            // Limani's own windows stay out, but for Settings, a window like any app's.
            if running::is_own(window.hwnd) && running::class_name(window.hwnd) != "LimaniSettings"
            {
                continue;
            }
            let index = self
                .apps
                .iter()
                .position(|app| app.kind == apps::Kind::App && app.owns(&window));
            let app = match index {
                Some(i) => self.apps[i].clone(),
                None => apps::App::unpinned(&window),
            };
            let key = app.key();
            if let Some(at) = keys.iter().position(|k| *k == key) {
                entries[at].windows.push(window.hwnd);
                continue;
            }
            let icon = match index.and_then(|i| self.icons.get(i)) {
                Some(icon) => icon.large.clone().or_else(|| icon.small.clone()),
                None => app
                    .shell_item()
                    .and_then(|item| icons::load(&item, self.layout.big)),
            };
            keys.push(key);
            entries.push(switcher::Entry {
                name: app.name.clone(),
                icon,
                windows: vec![window.hwnd],
            });
        }
        entries
    }

    /// The app in front. For a group it's the one of its apps in front, not the whole group:
    /// Quit, Force Quit and Hide would otherwise take the others with it.
    fn front_app(&self) -> Option<&apps::App> {
        let app = self.apps.get(self.front?)?;
        let member = self
            .front_member
            .as_ref()
            .filter(|m| app.members.iter().any(|a| a.key() == m.key()));
        Some(member.unwrap_or(app))
    }

    /// The windows of the app in front, front to back.
    fn front_windows(&self) -> Vec<HWND> {
        let Some(app) = self.front_app() else {
            return Vec::new();
        };
        let windows = self.windows.iter().filter(|window| app.owns(window));
        windows.map(|window| window.hwnd).collect()
    }

    /// The windows of icon `index`, front to back.
    fn app_windows(&self, index: usize) -> Vec<HWND> {
        let Some(app) = self.apps.get(index) else {
            return Vec::new();
        };
        self.windows
            .iter()
            .filter(|window| app.owns(window))
            .map(|window| window.hwnd)
            .collect()
    }

    fn preview_icon(&self) -> Option<Pixmap> {
        let index = self.preview.app?;
        self.icons.get(index).and_then(|icon| icon.large.clone())
    }

    /// The pointer left the bottom edge strip: stay up if it went onto the dock.
    fn pointer_left_edge(&mut self) {
        if self.reveal_pending {
            self.reveal_pending = false;
            self.stop_timer(REVEAL_TIMER);
        }
        if !self.tracking {
            self.hide_unless_pointer_near();
        }
    }

    /// Whether the dock keeps out of the way until the pointer reaches the bottom of the
    /// screen: the taskbar's auto-hide is on, or an app is maximized on the dock's screen
    /// and the setting gives it the room.
    fn hides(&self) -> bool {
        self.autohide
            || (self.settings.hide_over_maximized
                && self.front_maximized.contains(&self.screen().monitor))
    }

    /// Slides the dock and menu bar away or back after the front app was maximized or
    /// restored, or a setting changed.
    fn sync_hiding(&mut self) {
        self.sync_bar_screens();
        self.keep_bar_stepping();
        self.sync_mirrors();
        let hides = self.hides();
        if hides == self.hiding {
            return;
        }
        self.hiding = hides;
        place_edge(
            self.edge,
            &self.screen().monitor,
            hides && !self.fullscreen_here(),
            self.settings.dock_side,
        );
        if hides {
            if !self.tracking {
                self.hide_unless_pointer_near();
            }
        } else {
            self.reveal.target = 1.0;
            self.dirty = true;
            self.start_animating();
        }
    }

    /// With the dock hiding, slides it away unless the pointer is over the bar or on the
    /// bottom row of the screen. Decided by position, since asking Windows which window is
    /// under the pointer can name the dock for its transparent parts too.
    fn hide_unless_pointer_near(&mut self) {
        if self.hides() && !self.preview.visible() {
            let cursor = crate::win::cursor();
            let (x, y) = (
                (cursor.x - self.position.x) as f32,
                (cursor.y - self.position.y) as f32,
            );
            let (left, top, right, bottom) = self.layout.bar_window(&self.frame);
            let over_bar = x >= left && x < right && y >= top && y < bottom;
            let depth = self.layout.depth() as i32;
            let monitor = self.screen().monitor;
            let on_edge_row =
                on_dock_edge(self.layout.side, cursor, self.position, depth, &monitor);
            if !over_bar && !on_edge_row {
                self.reveal.target = 0.0;
                self.stop_timer(NEAR_TIMER);
            } else if !self.tracking {
                // Nothing may say when the pointer leaves, so keep looking until it does.
                self.start_timer(NEAR_TIMER, NEAR_MS);
            }
        }
        self.start_animating();
    }
}

/// Whether the pointer is on the row of pixels along the Dock's edge of its own screen, where
/// a hidden Dock comes up. A pointer on another screen is never there, however far down or
/// across it is.
fn on_dock_edge(
    side: DockSide,
    pointer: POINT,
    position: POINT,
    depth: i32,
    screen: &RECT,
) -> bool {
    let on_screen = pointer.x >= screen.left
        && pointer.x < screen.right
        && pointer.y >= screen.top
        && pointer.y < screen.bottom;
    on_screen
        && match side {
            DockSide::Bottom => pointer.y >= position.y + depth - 1,
            DockSide::Left => pointer.x <= position.x,
            DockSide::Right => pointer.x >= position.x + depth - 1,
        }
}

/// The screen place of icon `index` in `frame`, `drop` pixels down as the Dock hides.
fn icon_place(
    layout: &render::Layout,
    frame: &render::Frame,
    position: POINT,
    drop: f32,
    index: usize,
) -> Option<RECT> {
    let left = *frame.lefts.get(index)?;
    let size = *frame.sizes.get(index)?;
    let bottom = layout.thickness() as f32 + drop - layout.pad as f32;
    let (left, top, right, bottom) = layout.to_window(left, bottom - size, left + size, bottom);
    Some(RECT {
        left: position.x + left.round() as i32,
        top: position.y + top.round() as i32,
        right: position.x + right.round() as i32,
        bottom: position.y + bottom.round() as i32,
    })
}

/// The bar's shape inside the Dock's window.
fn bar_shape(layout: &render::Layout, frame: &render::Frame, drop: f32) -> glass::Bar {
    let (left, top, right, bottom) = layout.bar_bounds(frame);
    let inset = 0.5;
    let (left, top, right, bottom) = layout.to_window(
        left + inset,
        top + drop + inset,
        right - inset,
        bottom + drop - inset,
    );
    glass::Bar {
        left,
        top,
        width: right - left,
        height: bottom - top,
        radius: layout.radius(),
    }
}

/// The point just off `icon`, on the side away from the Dock's edge and `gap` clear of it,
/// level with its middle.
fn off_icon(side: DockSide, icon: RECT, gap: i32) -> POINT {
    let (x, y) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2);
    match side {
        DockSide::Bottom => POINT {
            x,
            y: icon.top - gap,
        },
        DockSide::Left => POINT {
            x: icon.right + gap,
            y,
        },
        DockSide::Right => POINT {
            x: icon.left - gap,
            y,
        },
    }
}

/// Where a menu of `icon`'s opens: above it, or beside it with their bottoms level.
fn menu_beside(side: DockSide, icon: RECT, gap: i32) -> menu::Anchor {
    let (point, align) = match side {
        DockSide::Bottom => (off_icon(side, icon, gap), menu::Align::Centre),
        DockSide::Left => (
            POINT {
                x: icon.right + gap,
                y: icon.bottom,
            },
            menu::Align::Left,
        ),
        DockSide::Right => (
            POINT {
                x: icon.left - gap,
                y: icon.bottom,
            },
            menu::Align::Right,
        ),
    };
    menu::Anchor {
        point,
        align,
        edge: menu::Edge::Bottom,
    }
}

/// Whether `point` is on the edge of the screen `monitor` that the Dock sits along.
fn at_edge(point: POINT, monitor: &RECT, side: DockSide) -> bool {
    let across = point.x >= monitor.left && point.x < monitor.right;
    let down = point.y >= monitor.top && point.y < monitor.bottom;
    match side {
        DockSide::Bottom => across && point.y >= monitor.bottom - 2,
        DockSide::Left => down && point.x >= monitor.left && point.x <= monitor.left + 1,
        DockSide::Right => down && point.x >= monitor.right - 2 && point.x < monitor.right,
    }
}

/// Where the Dock's window goes on the screen `monitor` with the work area `work`: against
/// its edge and in the middle of it. A Dock down a side stays below the menu bar, `bar`
/// pixels tall.
fn dock_position(layout: &render::Layout, monitor: &RECT, work: &RECT, bar: i32) -> POINT {
    let (width, height) = layout.size();
    let (width, height) = (width as i32, height as i32);
    let top = monitor.top + bar;
    let middle = top + (monitor.bottom - top - height) / 2;
    match layout.side {
        DockSide::Bottom => POINT {
            x: work.left + (work.right - work.left - width) / 2,
            y: monitor.bottom - height,
        },
        DockSide::Left => POINT {
            x: monitor.left,
            y: middle,
        },
        DockSide::Right => POINT {
            x: monitor.right - width,
            y: middle,
        },
    }
}

/// The Dock's layout for `count` icons. With `room` along the screen, as down a side, icons
/// that wouldn't fit it are made smaller until they do.
fn new_layout(
    count: usize,
    scale: f32,
    settings: &settings::Settings,
    breaks: &[usize],
    widths: Vec<f32>,
    room: Option<u32>,
) -> render::Layout {
    let mut size = settings.icon_size;
    loop {
        let layout = render::Layout::new(count, scale, size, settings.magnifying(), breaks)
            .with_widths(widths.clone())
            .on(settings.dock_side);
        let smallest = settings::SIZE_RANGE.0;
        let Some(room) = room.filter(|&room| layout.bar_length() > room && size > smallest) else {
            return layout;
        };
        let fitted = (size * room as f32 / layout.bar_length() as f32).floor();
        size = fitted.min(size - 1.0).max(smallest);
    }
}

/// `old`, one for each of `old_keys`, as one for each of `new_keys`: each key's own is carried
/// over, and a key not there before gets a `fresh` one.
fn carry_by_key<T>(
    old_keys: &[String],
    new_keys: &[String],
    old: Vec<T>,
    fresh: impl Fn() -> T,
) -> Vec<T> {
    let mut old: Vec<Option<T>> = old.into_iter().map(Some).collect();
    new_keys
        .iter()
        .map(|key| {
            old_keys
                .iter()
                .position(|k| k == key)
                .and_then(|at| old.get_mut(at)?.take())
                .unwrap_or_else(&fresh)
        })
        .collect()
}

/// How long a Dock may be on `screen`: nine tenths of the screen's width along the bottom, or
/// of its height less the menu bar down a side. Past that its icons shrink, so the Dock never
/// runs to the screen's corners.
fn dock_room(vertical: bool, screen: &RECT, bar: i32, _scale: f32) -> u32 {
    let length = if vertical {
        screen.bottom - screen.top - bar
    } else {
        screen.right - screen.left
    };
    (length.max(0) as f32 * 0.9) as u32
}

/// How wide each app's slot in the Dock is: a whole icon, or half for a small spacer.
fn slot_widths(apps: &[apps::App]) -> Vec<f32> {
    apps.iter()
        .map(|app| {
            if app.kind == apps::Kind::Spacer && dock_list::is_small_spacer(&app.key()) {
                render::SMALL_SPACER
            } else {
                1.0
            }
        })
        .collect()
}

/// Dividers between the sections: the pinned apps (the first `pinned`), the running apps that
/// aren't pinned (up to `running_end`), and the folders. An empty section gets no divider.
fn section_breaks(pinned: usize, running_end: usize) -> Vec<usize> {
    let mut breaks = Vec::new();
    if pinned > 0 && running_end > pinned {
        breaks.push(pinned);
    }
    if running_end > 0 {
        breaks.push(running_end);
    }
    breaks
}

/// Whether two sets of what icons are loaded for differ in their sizes only.
fn same_look(
    a: &(u32, u32, bool, settings::Appearance, settings::Accent),
    b: &(u32, u32, bool, settings::Appearance, settings::Accent),
) -> bool {
    a.2 == b.2 && a.3 == b.3 && a.4 == b.4
}

/// `icon` made for the sizes of `layout`, from the pictures it has: not as sharp as loading
/// it again. None if it has none to make it from.
fn resized_icon(icon: &render::Icon, layout: &render::Layout) -> Option<render::Icon> {
    let from = icon.large.as_ref().or(icon.small.as_ref())?;
    // A picture already the size wanted stays as it is.
    let make = |kept: &Option<Pixmap>, size: u32| match kept {
        Some(picture) if picture.width() == size => Some(picture.clone()),
        _ => icons::resized(from, size),
    };
    Some(render::Icon {
        small: Some(make(&icon.small, layout.icon)?),
        large: Some(make(&icon.large, layout.big)?),
    })
}

/// `custom`: an app the user gave its own icon shows that one.
fn load_icon(app: &apps::App, layout: &render::Layout, custom: bool) -> render::Icon {
    // A spacer is only room.
    if app.kind == apps::Kind::Spacer {
        return render::Icon {
            small: None,
            large: None,
        };
    }
    if app.kind == apps::Kind::Group {
        return render::Icon {
            small: group_tile(&app.members, layout.icon, custom),
            large: group_tile(&app.members, layout.big, custom),
        };
    }
    if app.kind == apps::Kind::AllApps {
        return render::Icon {
            small: apps_view::dock_icon(layout.icon),
            large: apps_view::dock_icon(layout.big),
        };
    }
    if app.kind == apps::Kind::Start {
        return render::Icon {
            small: apps_view::start_icon(layout.icon),
            large: apps_view::start_icon(layout.big),
        };
    }
    // A tile's window is drawn over it by the compositor; the slot is all but clear, just
    // enough for it to take clicks.
    if app.kind == apps::Kind::Window {
        let slot = |size: u32| {
            let mut pixmap = Pixmap::new(size.max(1), size.max(1))?;
            pixmap.fill(tiny_skia::Color::from_rgba8(0, 0, 0, 2));
            Some(pixmap)
        };
        return render::Icon {
            small: slot(layout.icon as u32),
            large: slot(layout.big as u32),
        };
    }
    if custom && app.kind == apps::Kind::App {
        let key = app.key();
        if let (Some(small), Some(large)) = (
            custom_icons::load(&key, layout.icon),
            custom_icons::load(&key, layout.big),
        ) {
            return render::Icon {
                small: Some(small),
                large: Some(large),
            };
        }
    }
    let item = app.shell_item();
    // Windows answers some sizes with a smaller icon in the middle of the square (32 pixels
    // for 40 at 100%), so both pictures are made from one asked for well above them.
    let source = layout.big.max(layout.icon * 2);
    let picture = item.as_ref().and_then(|item| icons::load(item, source));
    let at = |size| {
        picture
            .as_ref()
            .and_then(|picture| icons::resized(picture, size))
            .or_else(|| item.as_ref().and_then(|item| icons::load(item, size)))
    };
    render::Icon {
        small: at(layout.icon),
        large: at(layout.big),
    }
}

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    /// Whether `BUSY_TIMER` is running.
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static SHELL_HOOK: Cell<u32> = const { Cell::new(0) };
}

/// Runs `f` on the dock if it exists and isn't already in use further up the stack. Some
/// Win32 calls send messages straight back into the window procedure, so a nested message
/// is skipped rather than allowed to panic on a double borrow.
fn with_dock<R>(f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    DOCK.with(|cell| {
        let mut dock = cell.try_borrow_mut().ok()?;
        dock.as_mut().map(f)
    })
}

/// Whether the dock is in use further up the stack, so `with_dock` would skip what it is
/// asked. A timer that stops itself before its work would lose that work; it leaves itself
/// running instead, and the next tick tries again.
fn dock_busy() -> bool {
    DOCK.with(|cell| cell.try_borrow_mut().is_err())
}

fn main() -> windows::core::Result<()> {
    // A helper loading icons for Apps: it touches nothing else, so it comes first.
    if let Some(size) = icon_helper::requested() {
        icon_helper::run(size);
        return Ok(());
    }
    // One drawing a PDF's pages for Quick Look.
    if let Some((width, path)) = pdf_helper::requested() {
        pdf_helper::run(width, &path);
        return Ok(());
    }
    // One showing Windows' file picker, so that what the picker loads goes with it.
    if let Some((kind, owner)) = picker::requested() {
        picker::run(kind, owner);
        return Ok(());
    }
    // One reading the wallpaper for Settings' pictures, for the same reason.
    if let Some((width, height)) = sky_helper::requested() {
        sky_helper::run(width, height);
        return Ok(());
    }
    // A helper running one thing as administrator: it too touches nothing else.
    if let Some(target) = launch::admin_requested() {
        spotlight::elevate(&target);
        return Ok(());
    }
    // And one running a jump list's task.
    if launch::task_requested() {
        jumplist::run_task();
        return Ok(());
    }

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        shell::show_taskbar_now();
        shell::restore_other_taskbars();
        default_hook(info);
    }));

    if let Some(dock) = guard::guarding() {
        guard::run(dock);
        return Ok(());
    }

    if let Some((mode, quiet)) = setup::mode() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            OleInitialize(None)?;
        }
        let done = setup::run(mode, quiet);
        std::process::exit(i32::from(!done));
    }

    // Started by a restart: the copy that asked for it is still ending.
    if let Some(old) = instance::restarted_from() {
        instance::wait_for_end(old);
    }

    // Limani already runs: a second dock would fight it for the screen, so hand over.
    if let instance::Instance::Running(running) = instance::claim() {
        unsafe {
            let _ = PostMessageW(Some(running), WM_OPEN_SETTINGS, WPARAM(0), LPARAM(0));
        }
        return Ok(());
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // OLE rather than plain COM, so files can be dragged onto the dock.
        OleInitialize(None)?;

        use crate::win::{bare_class, class, popup, register};
        for (name, procedure) in [
            (w!("LimaniDock"), window_proc as WindowProc),
            (w!("LimaniEdge"), edge_proc as WindowProc),
            (w!("LimaniBarEdge"), bar_edge_proc as WindowProc),
            (w!("LimaniFollow"), follow_proc as WindowProc),
            (w!("LimaniMirror"), mirror_proc as WindowProc),
            (w!("LimaniPreview"), preview_proc as WindowProc),
        ] {
            register(class(name, procedure));
        }
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let create = |class: PCWSTR| popup(style, class, w!("Limani"));
        // An ordinary window, not a layered one: the window picture fills it completely.
        register(WNDCLASSEXW {
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..bare_class(w!("LimaniZoom"), plain_proc)
        });
        let zoom_window = popup(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniZoom"),
            w!("Limani"),
        )?;
        // The genie's strips are drawn by the compositor onto a window with no surface of its
        // own, so all around them stays see-through.
        let surfaceless =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        register(bare_class(w!("LimaniGenie"), plain_proc));
        let genie_window = popup(surfaceless, w!("LimaniGenie"), w!("Limani"))?;
        // The minimized windows' tiles are compositor thumbnails over the Dock, on a window
        // with no surface that lets the pointer through to the Dock below.
        register(bare_class(w!("LimaniTiles"), see_through_proc));
        let tiles_window = popup(surfaceless, w!("LimaniTiles"), w!("Limani"))?;
        // The pointer passes straight through the label to whatever is below.
        register(bare_class(w!("LimaniLabel"), plain_proc));
        let label_window = || popup(style | WS_EX_TRANSPARENT, w!("LimaniLabel"), w!("Limani"));
        let tooltip_window = label_window()?;
        // Unlike the labels it takes the pointer, where its picture isn't see-through.
        register(bare_class(w!("LimaniBuddy"), buddy::window_proc));
        let buddy_window = popup(style, w!("LimaniBuddy"), w!("Limani"))?;
        // The snow's window, which the snow makes when it falls, lets the pointer through too.
        register(bare_class(w!("LimaniSeason"), plain_proc));
        let floating_window = label_window()?;
        let label_window = label_window()?;
        register(WNDCLASSEXW {
            style: CS_DBLCLKS,
            ..class(w!("LimaniMenuBar"), menubar_proc)
        });
        let menubar_window = create(w!("LimaniMenuBar"))?;
        // Before the settings are read, which writes them on a new install.
        whats_new::note_install();
        // Before the Dock is made, which takes its hiding from the setting.
        shell::resume_autohide();
        let settings = settings::Settings::load();
        theme::apply(settings.appearance, settings.accent, settings.highlight);
        glass::set_on(settings.has(Feature::Glass));
        glass::set_tinted(settings.liquid_glass == settings::LiquidGlass::Tinted);
        glass::changed();
        // Ready before the window below, which apps ask where their badges go.
        badges::set_on(settings.has(Feature::Badges), HWND::default(), WM_BADGES);
        // Named like the taskbar, so apps hand the dock their tray icons. Never shown.
        register(bare_class(w!("Shell_TrayWnd"), tray::tray_proc));
        let tray_window = popup(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("Shell_TrayWnd"),
            w!(""),
        )?;
        tray::share_taskband_on(tray_window);
        // Explorer's taskbar holds its tray in a child window of this class; some apps look
        // for it.
        register(bare_class(w!("TrayNotifyWnd"), tray::tray_proc));
        let _ = CreateWindowExW(
            Default::default(),
            w!("TrayNotifyWnd"),
            None,
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(tray_window),
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        );
        let edge = create(w!("LimaniEdge"))?;
        let bar_edge = create(w!("LimaniBarEdge"))?;
        let preview_window = create(w!("LimaniPreview"))?;
        let hwnd = create(w!("LimaniDock"))?;

        let scale = shell::primary_scale();
        let preview = preview::Preview::new(preview_window, scale);
        // Kept pointing at this copy of Limani, in case it moved. A switch-off in Task
        // Manager's Startup apps counts as the user's choice, so the setting follows it.
        let settings = if settings.start_at_login && shell::start_at_login_switched_off() {
            let off = settings::Settings {
                start_at_login: false,
                ..settings
            };
            off.save();
            off
        } else {
            settings
        };
        shell::keep_start_at_login(settings.start_at_login);
        let layout = new_layout(0, scale, &settings, &[], Vec::new(), None);
        let (width, height) = layout.size();
        let canvas = Pixmap::new(width, height).expect("dock size is valid");
        let surface = Surface::new(canvas.width(), canvas.height()).expect("drawing surface");
        DOCK.with_borrow_mut(|dock| {
            *dock = Some(Dock {
                hwnd,
                edge,
                bar_edges: vec![(bar_edge, None)],
                preview,
                peek: peek::Peek::default(),
                hovered_icon: None,
                label: label::Label::new(label_window, scale),
                buddy: buddy::Buddy::new(buddy_window, hwnd),
                buddy_power: BuddyPower::default(),
                seasons: seasons::Seasons::new(hwnd),
                equalizer: None,
                equalizer_on: false,
                equalizer_unseen: None,
                lifts: Vec::new(),
                tracking_preview: false,
                scale,
                settings,
                pins: Vec::new(),
                apps: Vec::new(),
                folders: apps::folders(),
                stacks: Vec::new(),
                breaks: Vec::new(),
                list: dock_list::DockList::load(),
                docked_end: 0,
                recycle_bin_full: apps::recycle_bin_full(),
                unpinned_order: Vec::new(),
                running_unpinned: Vec::new(),
                recent_items: recent::Recent::load(),
                running_keys: None,
                hidden: Vec::new(),
                started: Instant::now(),
                windows: Vec::new(),
                icons: Vec::new(),
                icon_cache: HashMap::new(),
                rough_from: None,
                running: Vec::new(),
                active: Vec::new(),
                front: None,
                front_member: None,
                last_launch: None,
                popup_closed: None,
                menubar: menubar::MenuBars::new(menubar::MenuBar::new(menubar_window, scale)),
                tooltip: label::Label::new(tooltip_window, scale),
                status: status::Reader::new(),
                stats: stats::Sampler::default(),
                frame: layout.rest(),
                layout,
                canvas,
                surface,
                position: POINT::default(),
                cursor: 0.0,
                tracking: false,
                magnify: Animated::new(0.0, 0.15, 0.2),
                reveal: Animated::new(1.0, 0.2, 0.25),
                reveal_pending: false,
                animating: false,
                launches: HashMap::new(),
                attention: HashMap::new(),
                zoom: zoom::Zoom::new(zoom_window),
                genie: genie::Genie::new(genie_window),
                tiles: tiles::Tiles::new(tiles_window),
                glass: glass::Glass::new(glass::DOCK),
                lens: lens::Lens::new(lens::DOCK),
                minimized_order: Vec::new(),
                quiet_windows: Vec::new(),
                animation_was_on: false,
                title_genie: None,
                press: None,
                resizing: None,
                room: None,
                took_sides: false,
                drag: None,
                floating: drag::Floating::new(floating_window),
                refresh_waiting: None,
                dirty: false,
                last_tick: Instant::now(),
                autohide: shell::taskbar_autohides(),
                home: POINT::default(),
                follow: Vec::new(),
                mirrors: Vec::new(),
                fullscreen: None,
                told_fullscreen: None,
                front_maximized: Vec::new(),
                hiding: shell::taskbar_autohides(),
                reserving: false,
                work_area_retries: 0,
                last_work_area_set: Instant::now(),
                work_area_looked_again: false,
            })
        });

        with_dock(|d| {
            d.apply_features();
            d.apply_reveal_speed();
            d.load_stacks();
            d.refresh(true);
            d.update_active();
        });
        shell::register_appbar(hwnd, WM_APPBAR);
        running::watch(hwnd, WM_WINDOWS_CHANGED, WM_FOCUS_CHANGED);
        running::watch_minimizes(WM_WINDOW_MINIMIZED);
        corners::create(hwnd, WM_HOT_CORNER);
        // The shell tells hook windows when an app flashes its taskbar button.
        SHELL_HOOK.set(RegisterWindowMessageW(w!("SHELLHOOK")));
        let _ = RegisterShellHookWindow(hwnd);
        guard::start();
        shell::hide_taskbar();
        // The dock goes to whichever screen the user wants: Windows' taskbar leaves the others.
        shell::hide_other_taskbars();
        // A restart can come with a full-screen app already in front.
        with_dock(|d| d.fullscreen = d.front_fullscreen());
        fit_to_screen(hwnd);
        // The Dock shows, unless that app fills its screen.
        show_for_fullscreen(hwnd);
        with_dock(|d| {
            let status = d.status.read();
            for bar in d.menubar.all_mut() {
                bar.set_status(status);
                bar.appear();
            }
        });
        crate::win::start_timer(menubar_window, STATUS_TIMER, STATUS_MS);
        media::start(menubar_window, WM_NOW_PLAYING);
        load_menu_bar_mark();
        with_dock(|d| {
            let in_use = privacy::in_use();
            for bar in d.menubar.all_mut() {
                bar.set_privacy(in_use.clone());
            }
        });
        let icon_size = with_dock(|d| d.menubar.main().tray_icon_size()).unwrap_or(16);
        tray::start(tray_window, menubar_window, WM_TRAY_CHANGED, icon_size);
        crate::win::start_timer(hwnd, STARTUP_HIDE_TIMER, STARTUP_HIDE_MS);
        with_dock(|d| {
            d.buddy_sync();
            d.seasons_sync();
        });

        // Win+number opens the dock's apps, as it does the taskbar's.
        // Win+S opens Spotlight, and a tap of the Windows key Apps (or Spotlight).
        if let Some(bar) = with_dock(|d| d.menubar.main().hwnd) {
            hotkeys::install(hotkeys::Target {
                hwnd: bar,
                dock: WM_DOCK_SHORTCUT,
                spotlight: WM_SPOTLIGHT,
                apps: WM_APPS_VIEW,
                switcher: WM_SWITCHER,
                language: WM_LANGUAGE,
                shortcut: WM_SHORTCUT,
            });
            screenshot::set_clipboard_owner(bar);
        }
        let _ = RegisterDragDrop(
            hwnd,
            &drop::DockDrop::new(drop::Host {
                over: files_over,
                add_folder: folder_dropped,
                leave: files_left,
                open: files_open,
            }),
        );
        run_message_loop(hwnd);
        if RESTART_ASKED.load(std::sync::atomic::Ordering::Relaxed) {
            instance::start_again();
        }
        // `shut_down` has given everything back. Taking apart what the compositor holds as the
        // process ends can crash inside Windows' CoreMessaging, so it ends here instead, with
        // the exit code the guard reads as quitting.
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    Ok(())
}

use win::WindowProc;

/// The usual message loop, but also woken by the pin-list watcher so the dock follows pins
/// and unpins as they happen. Both wait without using any CPU.
fn run_message_loop(hwnd: HWND) {
    let pins = apps::PinWatch::new();
    let settings_watch = settings::SettingsWatch::new();
    // Says when an app starts or stops using the microphone or camera.
    let privacy_watch = privacy::Watch::new();
    let events: Vec<_> = pins
        .iter()
        .map(|watch| watch.event)
        .chain(settings_watch.iter().map(|watch| watch.event))
        .chain(privacy_watch.iter().map(|watch| watch.event))
        .collect();
    let mut msg = MSG::default();
    loop {
        // While something moves, draw one frame per screen refresh: wait for the compositor's
        // next frame, take in whatever input arrived meanwhile, then draw. At rest, sleep until
        // a message or a pin change arrives.
        let animating = with_dock(|d| d.animating).unwrap_or(false);
        if animating {
            unsafe {
                let _ = DwmFlush();
            }
        }
        let wait = if animating { 0 } else { INFINITE };
        let woke = unsafe { MsgWaitForMultipleObjects(Some(&events), false, wait, QS_ALLINPUT) };
        let signalled = (woke.0 - WAIT_OBJECT_0.0) as usize;
        if signalled < events.len() {
            let event = events[signalled];
            if let Some(watch) = pins.as_ref().filter(|watch| watch.event == event) {
                watch.arm();
                schedule_refresh(hwnd, true);
            } else if let Some(watch) = privacy_watch.as_ref().filter(|w| w.event == event) {
                watch.arm();
                with_dock(|d| {
                    let in_use = privacy::in_use();
                    for bar in d.menubar.all_mut() {
                        bar.set_privacy(in_use.clone());
                    }
                });
            } else if let Some(watch) = &settings_watch {
                watch.arm();
                crate::win::start_timer(hwnd, SETTINGS_TIMER, SETTINGS_MS);
            }
            continue;
        }
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        step_frame();
    }
}

/// Draws the Dock's next frame if something is moving, and restores a window the genie has
/// finished pouring out. A window that runs its own message loop, as an alert does, calls this
/// too, or the Dock would stand still until it's answered.
fn step_frame() {
    let restore = with_dock(|d| {
        if d.animating {
            d.tick();
        }
        d.genie.take_restore()
    })
    .flatten();
    if let Some(window) = restore {
        restore_from_genie(window);
    }
}

/// Restores `window` once the genie has poured its picture out of the Dock, with Windows' own
/// restore animation kept off so it doesn't play a second time.
fn restore_from_genie(window: HWND) {
    with_dock(|d| d.quiet(window));
    running::activate(window);
}

thread_local! {
    static PINS_DIRTY: Cell<bool> = const { Cell::new(false) };
}

/// Looks at apps and windows again once the current burst of changes has passed.
fn schedule_refresh(hwnd: HWND, pins_changed: bool) {
    if pins_changed {
        PINS_DIRTY.set(true);
    }
    crate::win::start_timer(hwnd, APPS_TIMER, APPS_MS);
}

fn refresh(hwnd: HWND) {
    let reload_pins = PINS_DIRTY.replace(false);
    let resized = with_dock(|d| {
        let resized = d.refresh(reload_pins);
        d.update_active();
        resized
    });
    if resized.unwrap_or(false) {
        fit_to_screen(hwnd);
    }
}

/// The screens with a maximized app window showing, or that windows fill between them,
/// snapped side by side or one above the other. `front` is the window in front
/// (None for the desktop) and decides for its own screen, since it may be a dialog of a
/// maximized app; every other screen goes by its app windows.
fn maximized_screens(front: Option<HWND>) -> Vec<RECT> {
    let front_screen = front.and_then(|hwnd| {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        Some(shell::screen_at(shell::centre(&rect)).monitor)
    });
    shell::screens()
        .into_iter()
        .filter(|screen| {
            let monitor = screen.monitor;
            let window = if front_screen == Some(monitor) {
                front
            } else {
                running::front_app_window_on(monitor)
            };
            window.and_then(running::maximized_on) == Some(monitor)
                || running::windows_fill(monitor, screen.work)
        })
        .map(|screen| screen.monitor)
        .collect()
}

/// Places the dock on the primary screen and follows the taskbar auto-hide setting. With
/// auto-hide off, the hidden taskbar still holds its strip of the work area, so the dock
/// claims the bottom of the screen for itself instead and maximized windows stop above it.
fn fit_to_screen(hwnd: HWND) {
    lay_menu_bars();
    make_mirrors();
    with_dock(|d| {
        if let Some(n) = d.settings.dock_on.fixed() {
            d.home = shell::centre(&nth_screen(n));
        }
    });
    let autohide = shell::taskbar_autohides();
    let primary = shell::primary_screen();
    let every = with_dock(|d| d.settings.dock_on == DockOn::Every).unwrap_or(false);
    // The icons' size goes by the room along the screen's edge.
    with_dock(|d| {
        if d.room != d.room() {
            let sizes = (d.layout.icon, d.layout.big);
            d.rebuild_layout();
            if sizes != (d.layout.icon, d.layout.big) {
                d.reload_icons();
            }
        }
    });
    let Some((home, reserved, top_reserved, side, took_sides, reserving, retries, give_room)) =
        with_dock(|d| {
            if d.last_work_area_set.elapsed().as_secs() >= 5 {
                d.work_area_retries = 0;
            }
            (
                d.home,
                d.layout.reserved() as i32,
                {
                    // A menu bar that hides takes no room from apps.
                    for bar in d.menubar.all_mut() {
                        bar.set_auto_hide(d.settings.hide_menu_bar);
                    }
                    let takes_room = !d.settings.hide_menu_bar
                        && !d.settings.bar_over_maximized
                        && d.settings.has(Feature::ShowMenuBar);
                    let bars = d.menubar.all().filter(|_| takes_room);
                    bars.map(|bar| (bar.monitor(), bar.height()))
                        .collect::<Vec<_>>()
                },
                d.settings.dock_side,
                d.took_sides,
                d.reserving,
                d.work_area_retries,
                // Nor does a dock that hides over maximized apps, so they fill the screen.
                d.settings.hide_over_maximized,
            )
        })
    else {
        return;
    };

    let screen = shell::screen_at(home);
    let screens = shell::screens();
    // A menu bar takes the top of its screen unless it hides; the dock its edge of its own
    // screen unless it hides. With auto-hide on, the shell manages the bottom of the primary
    // screen's work area: only undo what the dock took. Other screens are left whole.
    let mut set_any = false;
    let mut takes_sides = false;
    let mut skipped = false;
    let mut dock_work = screen.work;
    let bottom_reserved = if side.vertical() { 0 } else { reserved };
    for each in &screens {
        let is_primary = each.monitor == primary.monitor;
        let is_dock = each.monitor == screen.monitor;
        let taken = top_reserved.iter().find(|(m, _)| *m == each.monitor);
        let wanted_top = each.monitor.top + taken.map_or(0, |&(_, height)| height);
        let wanted_bottom = if is_dock || every {
            if autohide && !reserving {
                each.work.bottom
            } else if autohide || give_room {
                each.monitor.bottom
            } else {
                each.monitor.bottom - bottom_reserved
            }
        } else if is_primary && autohide {
            each.work.bottom
        } else {
            each.monitor.bottom
        };
        let beside = if side.vertical() && (is_dock || every) && !autohide && !give_room {
            reserved
        } else {
            0
        };
        takes_sides |= beside > 0;
        // Its sides are only touched for a Dock down one, or to give that room back.
        let (left, right) = if beside > 0 || took_sides {
            let left = if side == DockSide::Left { beside } else { 0 };
            let right = if side == DockSide::Right { beside } else { 0 };
            (each.monitor.left + left, each.monitor.right - right)
        } else {
            (each.work.left, each.work.right)
        };
        let wanted = RECT {
            left,
            top: wanted_top,
            right,
            bottom: wanted_bottom,
        };
        if is_dock {
            dock_work = wanted;
        }
        if each.work != wanted {
            if retries < MAX_WORK_AREA_RETRIES {
                set_any = true;
                shell::set_work_area(wanted);
            } else {
                skipped = true;
            }
        }
    }
    let look_again = with_dock(|d| {
        // Room not given back yet is still to give back.
        d.took_sides = takes_sides || (took_sides && skipped);
        if set_any {
            d.work_area_retries += 1;
            d.last_work_area_set = Instant::now();
        }
        let (again, looked) = work_area_followup(skipped, set_any, d.work_area_looked_again);
        d.work_area_looked_again = looked;
        again
    })
    .unwrap_or(false);
    if look_again {
        crate::win::start_timer(hwnd, WORK_AREA_TIMER, WORK_AREA_COOLDOWN_MS);
    }

    place_follow_strips(&screens, &screen.monitor);
    // Hot corners stay out of the way of full-screen apps, games most of all.
    if let Some((actions, active)) = with_dock(|d| (d.settings.corners, d.fullscreen.is_none())) {
        let monitors: Vec<RECT> = screens.iter().map(|s| s.monitor).collect();
        corners::place(actions, &primary.monitor, &monitors, active);
    }

    let Some((edge, edge_shown)) = with_dock(|d| {
        for edge in &mut d.bar_edges {
            edge.1 = None;
        }
        d.keep_bar_stepping();
        d.autohide = autohide;
        d.reserving = !autohide;
        let bar = if d.settings.has(Feature::ShowMenuBar) {
            d.menubar.main().height()
        } else {
            0
        };
        d.position = dock_position(&d.layout, &screen.monitor, &dock_work, bar);
        d.sync_hiding();
        d.redraw();
        (d.edge, d.hiding && !d.fullscreen_here())
    }) else {
        return;
    };
    place_edge(edge, &screen.monitor, edge_shown, side);
    // Keep the dock above the edge strip where they overlap.
    crate::win::raise(hwnd, SWP_NOACTIVATE);
    // The minimized windows' pictures stay above their tiles.
    with_dock(|d| d.tiles.raise());
}

/// Puts a menu bar on the primary screen, and on every other one if that's asked for, making
/// the windows for screens plugged in since last time.
fn lay_menu_bars() {
    let screens = shell::screens();
    let primary = shell::primary_screen().monitor;
    let Some((every, made, scale)) = with_dock(|d| {
        let every = d.settings.has(Feature::MenuBarAllScreens);
        (every, d.menubar.made(), d.scale)
    }) else {
        return;
    };
    let others = screens.iter().filter(|s| every && s.monitor != primary);
    let monitors: Vec<(RECT, f32)> = std::iter::once(primary)
        .chain(others.map(|s| s.monitor))
        .map(|m| (m, shell::scale_at(&m)))
        .collect();
    // Made with nothing borrowed: creating a window sends it messages.
    let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
    let window = |class| crate::win::popup(style, class, w!("Limani")).ok();
    for _ in made..monitors.len() {
        let (Some(bar), Some(edge)) = (window(w!("LimaniMenuBar")), window(w!("LimaniBarEdge")))
        else {
            break;
        };
        with_dock(|d| {
            d.menubar.add(menubar::MenuBar::extra(bar, scale));
            d.bar_edges.push((edge, None));
        });
    }
    with_dock(|d| {
        d.menubar.lay(&monitors);
        // A bar no longer on a screen leaves no strip behind.
        for edge in d.bar_edges.iter_mut().skip(monitors.len()) {
            edge.1 = None;
            place_strip(edge.0, &RECT::default(), false);
        }
        d.sync_bar_screens();
    });
}

/// The screen `n` places after the main one, counting the others from the left; the main one
/// if there aren't that many.
fn nth_screen(n: usize) -> RECT {
    let primary = shell::primary_screen().monitor;
    let mut others: Vec<RECT> = (shell::screens().into_iter())
        .map(|screen| screen.monitor)
        .filter(|&monitor| monitor != primary)
        .collect();
    others.sort_by_key(|monitor| (monitor.left, monitor.top));
    let chosen = n.checked_sub(1).and_then(|i| others.get(i).copied());
    chosen.unwrap_or(primary)
}

/// Makes the windows the Dock's pictures need: one for each screen but the Dock's own.
fn make_mirrors() {
    let Some((every, made)) = with_dock(|d| (d.settings.dock_on == DockOn::Every, d.mirrors.len()))
    else {
        return;
    };
    let wanted = if every {
        shell::screens().len().saturating_sub(1)
    } else {
        0
    };
    // Made with nothing borrowed: creating a window sends it messages.
    let topmost = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
    for _ in made..wanted {
        let picture = crate::win::popup(topmost | WS_EX_LAYERED, w!("LimaniMirror"), w!("Limani"));
        let tiles = crate::win::popup(
            topmost | WS_EX_NOREDIRECTIONBITMAP,
            w!("LimaniTiles"),
            w!("Limani"),
        );
        let (Ok(picture), Ok(tiles)) = (picture, tiles) else {
            break;
        };
        with_dock(|d| d.mirrors.push(mirrors::Mirror::new(picture, tiles)));
    }
}

/// The pointer reached a picture of the Dock: the Dock comes to that screen, already up.
fn bring_dock_here(point: POINT) {
    let free = with_dock(|d| {
        (d.drag.is_none() && d.press.is_none() && d.resizing.is_none()).then_some(d.hwnd)
    });
    let Some(hwnd) = free.flatten() else {
        return;
    };
    with_dock(|d| {
        d.hide_preview();
        d.home = point;
        d.tracking = false;
        d.magnify.value = 0.0;
        d.magnify.target = 0.0;
        d.reveal.value = 1.0;
        d.reveal.target = 1.0;
    });
    fit_to_screen(hwnd);
    show_for_fullscreen(hwnd);
}

unsafe extern "system" fn mirror_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_MOUSEMOVE {
        bring_dock_here(crate::win::cursor());
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Lines the Dock's edge of every screen but its own with a strip that moves the dock there.
fn place_follow_strips(screens: &[shell::Screen], dock: &RECT) {
    let (follow, fullscreen, side) = with_dock(|d| {
        let follow = d.settings.dock_on.fixed().is_none();
        (follow, d.fullscreen, d.settings.dock_side)
    })
    .unwrap_or((true, None, DockSide::Bottom));
    // Not over a full-screen game or video: the Dock would only be hidden there.
    let others: Vec<RECT> = screens
        .iter()
        .map(|s| s.monitor)
        .filter(|m| m != dock && follow && Some(*m) != fullscreen)
        .collect();
    let Some(mut strips) = with_dock(|d| std::mem::take(&mut d.follow)) else {
        return;
    };
    while strips.len() < others.len() {
        let strip = crate::win::popup(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("LimaniFollow"),
            w!("Limani"),
        );
        match strip {
            Ok(strip) => strips.push(strip),
            Err(_) => break,
        }
    }
    for (i, &strip) in strips.iter().enumerate() {
        match others.get(i) {
            Some(monitor) => place_edge(strip, monitor, true, side),
            None => place_edge(strip, &RECT::default(), false, side),
        }
    }
    with_dock(|d| d.follow = strips);
}

/// Looks again at whether a full-screen app is in front, and on which screen, after Windows
/// said one came or went or another window came to the front.
fn check_fullscreen(hwnd: HWND) {
    let changed = with_dock(|d| {
        let now = d.front_fullscreen();
        std::mem::replace(&mut d.fullscreen, now) != now
    });
    if changed == Some(true) {
        show_for_fullscreen(hwnd);
        fit_to_screen(hwnd);
    }
}

/// Hides the Dock and each menu bar while a full-screen app fills its screen; shows them again
/// otherwise.
fn show_for_fullscreen(hwnd: HWND) {
    let Some((hidden, any)) = with_dock(|d| {
        d.hide_preview();
        d.sync_bar_screens();
        d.keep_bar_stepping();
        d.sync_mirrors();
        (d.fullscreen_here(), d.fullscreen.is_some())
    }) else {
        return;
    };
    hotkeys::set_fullscreen_front(any);
    unsafe {
        let _ = ShowWindow(hwnd, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
    }
    with_dock(|d| d.sync_glass((1.0 - d.reveal.eased()) * d.layout.hidden_drop()));
}

/// Moves the dock to the screen holding `point`, rising into place there.
fn move_dock_to(hwnd: HWND, point: POINT) {
    with_dock(|d| {
        d.hide_preview();
        d.home = point;
        d.reveal.value = 0.0;
        d.reveal.target = 1.0;
        d.start_animating();
    });
    fit_to_screen(hwnd);
    // Leaving the screen of a full-screen app, it shows again.
    show_for_fullscreen(hwnd);
}

/// Lays the edge strip along the whole of the screen's row of pixels on the Dock's side. It's
/// drawn with the faintest possible alpha: invisible, but solid enough for the pointer to
/// land on.
fn place_edge(edge: HWND, monitor: &RECT, visible: bool, side: DockSide) {
    let row = match side {
        DockSide::Bottom => RECT {
            top: monitor.bottom - 1,
            ..*monitor
        },
        DockSide::Left => RECT {
            right: monitor.left + 1,
            ..*monitor
        },
        DockSide::Right => RECT {
            left: monitor.right - 1,
            ..*monitor
        },
    };
    place_strip(edge, &row, visible);
}

/// The top row of pixels of `monitor`, where a hidden menu bar waits for the pointer.
fn top_row(monitor: &RECT) -> RECT {
    RECT {
        bottom: monitor.top + 1,
        ..*monitor
    }
}

/// Lays an invisible strip over `row` of the screen.
fn place_strip(edge: HWND, row: &RECT, visible: bool) {
    unsafe {
        if !visible {
            let _ = ShowWindow(edge, SW_HIDE);
            return;
        }
        let width = (row.right - row.left) as u32;
        let height = (row.bottom - row.top) as u32;
        if let (Some(mut strip), Some(surface)) =
            (Pixmap::new(width, height), Surface::new(width, height))
        {
            strip.fill(Color::from_rgba8(0, 0, 0, 1));
            let position = POINT {
                x: row.left,
                y: row.top,
            };
            surface.present(edge, &strip, position);
        }
        let _ = ShowWindow(edge, SW_SHOWNOACTIVATE);
    }
}

/// Looks at the screen once the current burst of notifications has gone quiet. Setting the
/// timer again pushes the check back.
fn check_soon(hwnd: HWND) {
    crate::win::start_timer(hwnd, CHECK_TIMER, CHECK_MS);
}

/// Takes on the primary screen's scale if it was changed in Windows' settings. Whether it was.
fn rescale() -> bool {
    let scale = shell::primary_scale();
    with_dock(|d| {
        if d.scale == scale {
            return false;
        }
        d.scale = scale;
        d.hide_preview();
        d.preview.set_scale(scale);
        d.label.set_scale(scale);
        d.tooltip.set_scale(scale);
        d.rebuild_layout();
        d.reload_icons();
        d.dirty = true;
        d.start_animating();
        true
    })
    .unwrap_or(false)
}

fn check(hwnd: HWND) {
    let switched = with_dock(|d| d.autohide != shell::taskbar_autohides()).unwrap_or(false);
    // Auto-hide coming on needs no wait: the taskbar is hidden already and only slides
    // further away, so it stays hidden instead of showing behind the dock meanwhile.
    if switched && !shell::taskbar_autohides() {
        // Let Explorer finish moving its taskbar for the new setting before hiding it again.
        // The taskbar stays hidden meanwhile: showing it for the wait flashed it behind the dock.
        crate::win::start_timer(hwnd, SETTLE_TIMER, SETTLE_MS);
    } else {
        let rescaled = rescale();
        fit_to_screen(hwnd);
        if rescaled {
            // The bars have their new scale by now, and with it their pictures' size.
            if let Some(size) = with_dock(|d| d.menubar.main().tray_icon_size()) {
                tray::set_size(size);
            }
            load_menu_bar_mark();
        }
        // Which screens windows fill is kept by where the screens are, which may have changed.
        with_dock(|d| d.look_at_filled_screens());
    }
}

fn shut_down(hwnd: HWND) {
    // Quitting may come in the middle of a peek, which would stay on.
    with_dock(|d| d.peek.hide());
    shake::set_on(false);
    // A preview that's open ends here, so an app it started (Word) doesn't outlive Limani.
    quicklook::shut_down();
    // A window on its way out of the Dock still comes back.
    let restore = with_dock(|d| {
        d.genie.stop();
        d.genie.take_restore()
    })
    .flatten();
    if let Some(window) = restore {
        running::activate(window);
    }
    with_dock(|d| {
        d.restore_animations();
        if d.title_genie.take() == Some(true) {
            running::set_minimize_animation(true);
        }
        d.tiles.clear();
    });
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
    shell::unregister_appbar(hwnd);
    // First, so that what follows reaches Explorer's taskbar and not the dock's stand-in.
    tray::stop();
    shell::restore_taskbar();
    // A restart keeps the Dock's auto-hide: giving it back would only move the taskbar twice.
    if !RESTART_ASKED.load(std::sync::atomic::Ordering::Relaxed) {
        shell::give_back_autohide();
    }
    shell::give_screen_back(with_dock(|d| d.took_sides).unwrap_or(false));
}

/// Reads the settings file again and takes on whatever changed.
fn reload_settings(hwnd: HWND) {
    // A file held for a moment is read at the next change, not taken for an empty one.
    let Some(settings) = settings::Settings::reload() else {
        return;
    };
    apply_theme(&settings);
    if with_dock(|d| d.apply_settings(settings, false)).unwrap_or(false) {
        fit_to_screen(hwnd);
    }
    settings_ui::show_values(settings_values());
}

/// Looks light or dark as `appearance` says, in `accent`'s colour, and draws again what's
/// showing if that changed. Panels that aren't open are drawn the new way when they next open.
fn apply_theme(settings: &settings::Settings) {
    if !theme::apply(settings.appearance, settings.accent, settings.highlight) {
        return;
    }
    with_dock(|d| {
        for bar in d.menubar.all_mut() {
            bar.draw();
        }
        d.redraw();
    });
    settings_ui::redraw();
}

/// Saves the settings and applies them straight away, without waiting for the file watcher.
fn change_settings(hwnd: HWND, change: impl FnOnce(&mut settings::Settings)) {
    let Some(mut settings) = with_dock(|d| d.settings) else {
        return;
    };
    change(&mut settings);
    let saved = settings.save();
    apply_theme(&settings);
    if with_dock(|d| d.apply_settings(settings, false)).unwrap_or(false) {
        fit_to_screen(hwnd);
    }
    if !saved {
        say_unsaved();
    }
}

/// The dock's own menu, as macOS's: hiding and magnification, and the settings window.
fn show_menu(hwnd: HWND) {
    let current = with_dock(|d| d.settings).unwrap_or_default();
    let hides = shell::taskbar_autohides();
    let mut menu = menu::Menu::new();
    menu.add(
        MENU_AUTOHIDE,
        if hides {
            "Turn Hiding Off"
        } else {
            "Turn Hiding On"
        },
    );
    menu.add(
        MENU_MAGNIFY,
        if current.magnify {
            "Turn Magnification Off"
        } else {
            "Turn Magnification On"
        },
    );
    menu.separator();
    menu.add(MENU_DOCK_SETTINGS, "Dock Settings…");
    menu.separator();
    menu.add(MENU_QUIT, "Quit Limani");
    let cursor = crate::win::cursor();
    let choice = menu::show(
        hwnd,
        &menu,
        menu::Anchor {
            point: cursor,
            align: if with_dock(|d| d.layout.side) == Some(DockSide::Right) {
                menu::Align::Right
            } else {
                menu::Align::Left
            },
            edge: menu::Edge::Bottom,
        },
    );
    match choice {
        MENU_QUIT => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        MENU_AUTOHIDE => {
            shell::set_taskbar_autohide(!hides);
            // An open Settings window shows it, or its next change would undo this one.
            settings_ui::show_values(settings_values());
        }
        MENU_MAGNIFY => change_settings(hwnd, |s| s.magnify = !s.magnify),
        MENU_DOCK_SETTINGS => open_settings(),
        _ => {}
    }
}

/// Puts the user's picture, or Limani's mark again, at the left of every menu bar. Loading
/// can let messages through, so nothing is borrowed meanwhile.
fn load_menu_bar_mark() {
    let mark = menubar::Mark::load();
    with_dock(|d| d.menubar.set_mark(mark));
}

/// Opens Limani's settings window.
fn open_settings() {
    settings_ui::open(settings_ui::Host {
        read: settings_values,
        apply: apply_settings_values,
        mark: load_menu_bar_mark,
        update: || {
            if let Some(hwnd) = with_dock(|d| d.hwnd) {
                update::check(hwnd, WM_UPDATE);
            }
        },
        look: || {
            if let Some(hwnd) = with_dock(|d| d.hwnd) {
                update::look(hwnd, WM_UPDATE);
            }
        },
        restart,
    });
}

/// Set when the Dock is closing only so that it can start again.
static RESTART_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Closes the Dock the way Quit does; `main` then starts a new copy.
fn restart() {
    if let Some(hwnd) = with_dock(|d| d.hwnd) {
        RESTART_ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn settings_values() -> settings_ui::Values {
    settings_ui::Values {
        settings: with_dock(|d| d.settings).unwrap_or_default(),
        dock_hides: shell::taskbar_autohides(),
    }
}

/// Takes on what the settings window changed; saved once a slider is let go.
fn apply_settings_values(values: &settings_ui::Values, done: bool) {
    let Some(hwnd) = with_dock(|d| d.hwnd) else {
        return;
    };
    let settings = values.settings;
    apply_theme(&settings);
    settings_ui::retint(false);
    // Auto-hide turned off by this change: Explorer is still moving its taskbar back, and any
    // call to it meanwhile (the fit asks it for the setting) waits for that to finish.
    let mut settling = false;
    let mut saved = true;
    if done {
        saved = settings.save();
        if values.dock_hides != shell::taskbar_autohides() {
            shell::set_taskbar_autohide(values.dock_hides);
            settling = !values.dock_hides;
        }
    }
    let changed = with_dock(|d| d.apply_settings(settings, !done)).unwrap_or(false);
    if settling {
        crate::win::start_timer(hwnd, SETTLE_TIMER, OWN_SETTLE_MS);
    } else if changed {
        fit_to_screen(hwnd);
    }
    if !saved {
        say_unsaved();
    }
}

/// Says a change couldn't be written, so that it doesn't just go back without a word.
fn say_unsaved() {
    settings_ui::tell(
        "Settings couldn't be saved",
        "The change may be undone. Check that the disk isn't full and that Limani's settings file isn't read-only.",
    );
}

/// A leave that arrives while the dock is busy further up the stack (loading an icon can let
/// messages through) is queued again rather than lost, so the dock never stays magnified or
/// shown waiting for a leave that already happened.
fn retry_later(hwnd: HWND, message: u32) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
    }
}

use win::track_leave;

fn click_icon(lparam: LPARAM, new_window: bool) {
    let (x, y) = win::point(lparam);
    let index = with_dock(|d| d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()).flatten();
    match index {
        Some(index) => {
            open_icon(index, new_window);
        }
        None => {
            with_dock(|d| d.hide_preview());
        }
    }
}

/// Whether letting go over the icon `hit` clicks nothing: the press was on another icon, or
/// there was none and this release ends the click that shut the stack or menu of `closed`.
fn release_ignored(pressed: Option<usize>, closed: Option<usize>, hit: Option<usize>) -> bool {
    match pressed {
        Some(index) => hit != Some(index),
        None => closed.is_some() && hit == closed,
    }
}

/// A click on an app's icon with Ctrl or Alt held, as with Cmd and Option on macOS: Ctrl
/// shows the app in File Explorer; Alt switches to it and minimizes the app that was in
/// front (or the app itself, if it was), and Ctrl+Alt minimizes every other app. Returns
/// whether it was handled, so a plain click happens otherwise.
fn modifier_click(lparam: LPARAM, ctrl: bool, alt: bool) -> bool {
    /// What the click does, worked out while the dock is borrowed.
    enum Plan {
        ShowFile(apps::App),
        /// Bring the app forward (or start it), then minimize these.
        SwitchTo(apps::App, usize, Option<HWND>, Vec<HWND>),
        /// Alt+click on the app in front: it hides.
        Hide(Vec<HWND>),
    }
    let (x, y) = win::point(lparam);
    let plan = with_dock(|d| {
        let index = d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()?;
        let app = d.apps.get(index)?.clone();
        if app.kind != apps::Kind::App {
            return None;
        }
        d.hide_preview();
        if !alt {
            return Some(Plan::ShowFile(app));
        }
        let showing = |w: &&running::Window| {
            !running::is_minimized(w.hwnd) && !running::on_other_desktop(w.hwnd)
        };
        let windows_of = |owner: &apps::App| -> Vec<HWND> {
            d.windows
                .iter()
                .filter(|w| owner.owns(w))
                .filter(showing)
                .map(|w| w.hwnd)
                .collect()
        };
        if !ctrl && d.front == Some(index) {
            return Some(Plan::Hide(windows_of(&app)));
        }
        let hide: Vec<HWND> = if ctrl {
            d.windows
                .iter()
                .filter(|w| !app.owns(w))
                .filter(showing)
                .map(|w| w.hwnd)
                .collect()
        } else {
            d.front_app()
                .map(|front| windows_of(front))
                .unwrap_or_default()
        };
        // Windows are listed front to back, so the app's first is the one to bring forward.
        let mut mine = d.app_windows(index);
        running::keep_here(&mut mine);
        let bring = mine.first().copied();
        Some(Plan::SwitchTo(app, index, bring, hide))
    })
    .flatten();
    let Some(plan) = plan else {
        return false;
    };
    if alt {
        hotkeys::mask_alt();
    }
    match plan {
        Plan::ShowFile(app) => {
            if let Some(file) = app.file() {
                shell::show_in_explorer(&file);
            }
        }
        Plan::Hide(windows) => hide_windows(windows),
        Plan::SwitchTo(app, index, bring, hide) => {
            match bring {
                Some(window) => running::activate(window),
                None => {
                    with_dock(|d| d.bounce(index));
                    app.launch();
                }
            }
            hide.into_iter().for_each(running::minimize);
        }
    }
    true
}

/// The pointer rested in hot corner `corner`: does what it's set to, unless a full-screen
/// app came to the front meanwhile.
fn hot_corner(hwnd: HWND, corner: usize) {
    let Some((action, bar)) = with_dock(|d| {
        let on = d.fullscreen.is_none();
        on.then(|| {
            (
                d.settings.corners.get(corner).copied(),
                d.menubar.main().hwnd,
            )
        })
    })
    .flatten() else {
        return;
    };
    let system = |command: u32, value: isize| unsafe {
        let _ = PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM(command as usize),
            LPARAM(value),
        );
    };
    match action {
        None | Some(corners::Action::Nothing) => {}
        Some(corners::Action::Desktop) => shell::press_win_key(b'D'),
        Some(corners::Action::TaskView) => shell::press_win_key(0x09),
        Some(corners::Action::Notifications) => shell::press_win_key(b'N'),
        Some(corners::Action::QuickSettings) => shell::press_win_key(b'A'),
        Some(corners::Action::Spotlight) => unsafe {
            let _ = PostMessageW(Some(bar), WM_SPOTLIGHT, WPARAM(0), LPARAM(0));
        },
        Some(corners::Action::Start) => shell::open_start(),
        Some(corners::Action::Lock) => shell::lock(),
        Some(corners::Action::ScreenSaver) => system(SC_SCREENSAVE, 0),
        // 2 turns the display off; moving the mouse wakes it.
        Some(corners::Action::DisplayOff) => system(SC_MONITORPOWER, 2),
    }
}

/// Win+number: the app at `place` among the dock's apps (folders not counted) acts as if
/// its icon were clicked.
fn dock_shortcut(place: usize, new_window: bool) {
    let index = with_dock(|d| {
        d.apps
            .iter()
            .enumerate()
            .filter(|(_, app)| app.kind == apps::Kind::App)
            .nth(place)
            .map(|(i, _)| i)
    })
    .flatten();
    if let Some(index) = index {
        open_icon(index, new_window);
    }
}

/// What clicking icon `index` does: open or launch its app, bring its window forward or
/// minimize it, or open a folder's stack.
fn open_icon(index: usize, new_window: bool) {
    let mut stack = None;
    let action = with_dock(|d| {
        d.hide_preview();
        // A click on a Dock with nothing in it still lands on its one empty slot.
        let kind = d.apps.get(index)?.kind;
        // Downloads and added folders open as stacks of their newest files, as on macOS.
        if matches!(
            kind,
            apps::Kind::Downloads | apps::Kind::Stack | apps::Kind::Group
        ) {
            stack = Some((d.hwnd, index));
            return None;
        }
        let action = d.click(index, new_window);
        d.begin(index, action)
    })
    .flatten();
    if let Some((hwnd, index)) = stack {
        if with_dock(|d| d.apps.get(index).map(|app| app.kind)).flatten() == Some(apps::Kind::Group)
        {
            open_group(hwnd, index);
        } else {
            open_stack(hwnd, index);
        }
        with_dock(|d| d.popup_closed = Some(index));
        return;
    }
    carry_out(action);
}

impl Dock {
    /// Starts the effect that goes with `action` on icon `index`, such as a bounce while an
    /// app launches. Returns what's left to do once the dock is no longer borrowed.
    fn begin(&mut self, index: usize, action: Option<Click>) -> Option<Click> {
        match action {
            Some(Click::Launch(ref app)) => {
                self.last_launch = Some((app.key(), Instant::now()));
                self.bounce(index);
            }
            Some(Click::Minimize(window)) => self.zoom_minimize(index, window),
            Some(Click::Activate(window)) if self.genie_restore(index, window) => return None,
            _ => {}
        }
        action
    }
}

/// Does what a click came to, with the dock not borrowed.
fn carry_out(action: Option<Click>) {
    match action {
        Some(Click::Open(app)) if app.kind == apps::Kind::AllApps => apps_view::toggle(),
        Some(Click::Open(app)) if app.kind == apps::Kind::Start => shell::open_start(),
        Some(Click::Launch(app)) | Some(Click::Open(app)) => app.launch(),
        Some(Click::Activate(window)) => running::activate(window),
        Some(Click::ActivateApp(windows)) => running::activate_app(&windows),
        Some(Click::Minimize(window)) => running::minimize(window),
        None => {}
    }
}

const ICON_OPEN: usize = 1;
const ICON_KEEP: usize = 2;
const ICON_SHOW_FILE: usize = 3;
const ICON_HIDE: usize = 4;
const ICON_QUIT: usize = 5;
const ICON_OPEN_FOLDER: usize = 6;
const ICON_EMPTY_BIN: usize = 7;
const ICON_ADD_SPACER: usize = 8;
const ICON_REMOVE_SPACER: usize = 9;
const ICON_ADD_SMALL_SPACER: usize = 30;
const ICON_ADD_FOLDER: usize = 10;
const ICON_REMOVE_FOLDER: usize = 11;
const ICON_REMOVE_ALL_APPS: usize = 12;
const ICON_REMOVE_START: usize = 17;
const ICON_CHANGE_ICON: usize = 13;
const ICON_DEFAULT_ICON: usize = 14;
/// Menu ids of the app's windows, in the order listed.
const ICON_WINDOW: usize = 100;
/// Menu ids of the newest downloads, in the order listed.
const ICON_FILE: usize = 200;
/// Jump list entries: `ICON_JUMP + i` is the i-th entry, counted through the groups.
const ICON_JUMP: usize = 300;
/// How many windows or downloads a dock menu lists.
const MENU_ITEMS: usize = 12;

/// What a dock icon's menu needs, read while the dock is borrowed.
struct IconMenu {
    app: apps::App,
    windows: Vec<HWND>,
    /// Kept in the dock, rather than shown only while running.
    docked: bool,
    /// Where the menu opens: centred above the icon.
    at: menu::Anchor,
}

/// Menu text shortened to a sensible length.
fn menu_text(text: &str) -> String {
    const LONGEST: usize = 60;
    let mut short: String = text.chars().take(LONGEST).collect();
    if text.chars().count() > LONGEST {
        short.pop();
        short.push('…');
    }
    short
}

/// The newest files in a folder, newest first, leaving out hidden ones like desktop.ini.
fn newest_files(folder: &str, count: usize) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.')
                || name == "desktop.ini"
                || name.ends_with(".crdownload")
                || name.ends_with(".part")
                || name.ends_with(".tmp")
            {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
        .into_iter()
        .take(count)
        .map(|(_, path)| path)
        .collect()
}

/// Opens the stack of icon `index` (Downloads or an added folder) as a fan or grid, or as the icon's menu when
/// set to List.
fn open_stack(hwnd: HWND, index: usize) {
    let Some((view, folder, title, anchor)) = with_dock(|d| {
        let app = d.apps.get(index)?;
        let apps::Target::Parsing(folder) = &app.target else {
            return None;
        };
        let icon = d.icon_rect(index)?;
        Some((
            d.settings.downloads_view,
            folder.clone(),
            app.name.clone(),
            (off_icon(d.layout.side, icon, 0), d.layout.side),
        ))
    })
    .flatten() else {
        return;
    };
    // A fan only rises: down a side it's a grid, as on macOS.
    let view = if view == stack::View::Fan && anchor.1.vertical() {
        stack::View::Grid
    } else {
        view
    };
    if view == stack::View::List {
        icon_menu(hwnd, index);
        return;
    }
    let files = newest_files(&folder, view.most());
    match stack::show(&files, &title, view, anchor) {
        Some(stack::Choice::File(i)) => {
            if let Some(file) = files.get(i) {
                shell::open_path(&file);
            }
        }
        Some(stack::Choice::Folder) => {
            shell::open_path(&folder);
        }
        Some(stack::Choice::Context(_)) | None => {}
    }
}

/// The menu id of "Ungroup" in a group's menu, and of "Remove from Group" in an app's.
const ICON_UNGROUP: usize = 15;
const ICON_LEAVE_GROUP: usize = 16;

/// Opens the grid of the apps in the group at icon `index`, and does what's chosen in it.
fn open_group(hwnd: HWND, index: usize) {
    let Some((key, members, name, anchor, custom)) = with_dock(|d| {
        let app = d.apps.get(index)?;
        let icon = d.icon_rect(index)?;
        Some((
            app.key(),
            app.members.clone(),
            app.name.clone(),
            (off_icon(d.layout.side, icon, 0), d.layout.side),
            d.settings.has(Feature::CustomIcons),
        ))
    })
    .flatten() else {
        return;
    };
    let size = stack::grid_picture_size();
    let entries = members
        .iter()
        .map(|app| (app.name.clone(), member_icon(app, size, custom)))
        .collect();
    match stack::show_apps(entries, &name, anchor) {
        Some(stack::Choice::File(i)) => {
            if let Some(member) = members.get(i) {
                open_member(&key, member);
            }
        }
        Some(stack::Choice::Context(i)) => {
            if let Some(member) = members.get(i) {
                member_menu(hwnd, &key, member);
            }
        }
        _ => {}
    }
}

/// Opens an app in the group `group`, as clicking its icon in the Dock would, with the
/// group's icon bouncing and taking the windows' minimizing.
fn open_member(group: &str, member: &apps::App) {
    let action = with_dock(|d| {
        let index = d.apps.iter().position(|app| app.key() == group)?;
        d.hide_preview();
        let action = d.click_app(member, false);
        d.begin(index, action)
    })
    .flatten();
    carry_out(action);
}

/// The menu of an app in a group, where the pointer is.
fn member_menu(hwnd: HWND, group: &str, member: &apps::App) {
    let mut menu = menu::Menu::new();
    menu.add(ICON_OPEN, "Open");
    menu.separator();
    menu.add(ICON_LEAVE_GROUP, "Remove from Group");
    let choice = menu::show(
        hwnd,
        &menu,
        menu::Anchor {
            point: win::cursor(),
            align: menu::Align::Left,
            edge: menu::Edge::Top,
        },
    );
    match choice {
        ICON_OPEN => open_member(group, member),
        ICON_LEAVE_GROUP => leave_group(hwnd, group, &member.key()),
        _ => {}
    }
}

/// The icon of `app`, `size` pixels square, as its Dock icon looks.
fn member_icon(app: &apps::App, size: u32, custom: bool) -> Option<Pixmap> {
    if custom
        && app.kind == apps::Kind::App
        && let Some(picture) = custom_icons::load(&app.key(), size)
    {
        return Some(picture);
    }
    app.shell_item().and_then(|item| icons::load(&item, size))
}

/// A group's icon, `size` pixels square: a tile holding the first four of its apps.
fn group_tile(members: &[apps::App], size: u32, custom: bool) -> Option<Pixmap> {
    let mut canvas = Pixmap::new(size, size)?;
    let n = size as f32;
    let inset = n * 0.07;
    let side = n - 2.0 * inset;
    render::fill_rounded(
        &mut canvas,
        inset,
        inset,
        side,
        side,
        side * 0.225,
        theme::rgba([74, 76, 88, 235], [214, 216, 224, 235]),
    );
    let pad = side * 0.1;
    let gap = side * 0.06;
    let cell = (side - 2.0 * pad - gap) / 2.0;
    for (i, member) in members.iter().take(4).enumerate() {
        let Some(picture) = member_icon(member, cell.round() as u32, custom) else {
            continue;
        };
        let (column, row) = ((i % 2) as f32, (i / 2) as f32);
        let x = inset + pad + column * (cell + gap) + (cell - picture.width() as f32) / 2.0;
        let y = inset + pad + row * (cell + gap) + (cell - picture.height() as f32) / 2.0;
        render::blit(&mut canvas, &picture, x, y, 1.0);
    }
    Some(canvas)
}

/// Puts `app` in the group of `onto`, or in a new group with it.
fn group_apps(hwnd: HWND, app: &apps::App, onto: &apps::App) {
    let resized = with_dock(|d| {
        let key = app.key();
        let mut order: Vec<String> = d.apps[..d.docked_end].iter().map(apps::App::key).collect();
        let group = if onto.kind == apps::Kind::Group {
            let group = onto.key();
            let Some(found) = d.list.groups.iter_mut().find(|g| g.key() == group) else {
                return false;
            };
            found.members.push(key.clone());
            group
        } else {
            let (id, name) = dock_list::new_group(&d.list.groups);
            let made = dock_list::Group {
                id,
                name,
                members: vec![onto.key(), key.clone()],
            };
            let group = made.key();
            if let Some(at) = order.iter().position(|k| *k == onto.key()) {
                order[at] = group.clone();
            }
            d.list.groups.push(made);
            group
        };
        order.retain(|k| *k != key);
        d.list.order = order;
        d.icon_cache.remove(&group);
        d.list.save();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// Takes the app `member` out of the group `group`, which it leaves for the place beside it;
/// a group left with none is gone.
fn leave_group(hwnd: HWND, group: &str, member: &str) {
    let resized = with_dock(|d| {
        let Some(found) = d.list.groups.iter_mut().find(|g| g.key() == group) else {
            return false;
        };
        found.members.retain(|k| k != member);
        let empty = found.members.is_empty();
        if let Some(at) = d.list.order.iter().position(|k| k == group) {
            d.list.order.insert(at + 1, member.to_owned());
        }
        if empty {
            d.list.groups.retain(|g| g.key() != group);
            d.list.order.retain(|k| k != group);
        }
        d.icon_cache.remove(group);
        d.list.save();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// Breaks the group `group` up: its apps take its place in the Dock.
fn ungroup(hwnd: HWND, group: &str) {
    let resized = with_dock(|d| {
        let members = d
            .list
            .groups
            .iter()
            .find(|g| g.key() == group)
            .map(|g| g.members.clone())
            .unwrap_or_default();
        if let Some(at) = d.list.order.iter().position(|k| k == group) {
            d.list.order.splice(at..=at, members);
        }
        d.list.groups.retain(|g| g.key() != group);
        d.icon_cache.remove(group);
        d.list.save();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// The menu of dock icon `index`, as on macOS: an app's windows, opening it, keeping it in the
/// dock, showing it in File Explorer, hiding and quitting; a folder's contents.
fn icon_menu(hwnd: HWND, index: usize) {
    let Some(info) = with_dock(|d| {
        let app = d.apps.get(index)?.clone();
        let icon = d.icon_rect(index)?;
        let gap = (8.0 * d.scale).round() as i32;
        Some(IconMenu {
            windows: d.app_windows(index),
            docked: index < d.docked_end,
            at: menu_beside(d.layout.side, icon, gap),
            app,
        })
    })
    .flatten() else {
        return;
    };
    let IconMenu {
        app,
        windows,
        docked,
        at,
    } = info;
    // Alt held as the menu opens turns Quit into Force Quit, as Option does on macOS.
    let force_quit = hotkeys::alt_held();
    if force_quit {
        hotkeys::mask_alt();
    }
    let files = match &app.target {
        apps::Target::Parsing(folder)
            if matches!(app.kind, apps::Kind::Downloads | apps::Kind::Stack) =>
        {
            newest_files(folder, MENU_ITEMS)
        }
        _ => Vec::new(),
    };

    // The app's jump list, as the taskbar shows it, read with nothing borrowed.
    let jump = if app.kind == apps::Kind::App {
        jumplist::for_app(&app, &windows, menu::icon_size())
    } else {
        Vec::new()
    };
    let mut jump_opens = Vec::new();

    let mut menu = menu::Menu::new();
    match app.kind {
        apps::Kind::App => {
            for group in &jump {
                menu.heading(group.title.as_str());
                for entry in &group.entries {
                    match entry {
                        jumplist::Entry::Item { label, icon, opens } => {
                            let item = menu.add(ICON_JUMP + jump_opens.len(), label.as_str());
                            if let Some(icon) = icon {
                                item.picture(icon.clone());
                            }
                            jump_opens.push(opens);
                        }
                        jumplist::Entry::Separator => menu.separator(),
                    }
                }
            }
            if !jump.is_empty() {
                menu.separator();
            }
            let front = running::foreground_window();
            for (i, &window) in windows.iter().take(MENU_ITEMS).enumerate() {
                let title = preview::window_title(window);
                let title = if title.trim().is_empty() {
                    app.name.clone()
                } else {
                    title
                };
                menu.add(ICON_WINDOW + i, menu_text(&title))
                    .checked(Some(window) == front);
            }
            if !windows.is_empty() {
                menu.separator();
            }
            menu.add(
                ICON_OPEN,
                if windows.is_empty() {
                    "Open"
                } else {
                    "New Window"
                },
            );
            menu.separator();
            let mut options = menu::Menu::new();
            options.add(ICON_KEEP, "Keep in Dock").checked(docked);
            if docked {
                options.add(ICON_ADD_SPACER, "Add Spacer After");
                options.add(ICON_ADD_SMALL_SPACER, "Add Small Spacer After");
            }
            options
                .add(ICON_SHOW_FILE, "Show in File Explorer")
                .enabled(app.file().is_some());
            if with_dock(|d| d.settings.has(Feature::CustomIcons)).unwrap_or(false) {
                options.separator();
                options.add(ICON_CHANGE_ICON, "Change Icon…");
                options
                    .add(ICON_DEFAULT_ICON, "Use Default Icon")
                    .enabled(custom_icons::has(&app.key()));
            }
            menu.submenu("Options", options);
            if !windows.is_empty() {
                menu.separator();
                menu.add(ICON_HIDE, "Hide");
                menu.add(ICON_QUIT, if force_quit { "Force Quit" } else { "Quit" });
            }
        }
        apps::Kind::Downloads | apps::Kind::Stack => {
            for (i, file) in files.iter().enumerate() {
                let name = file
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                menu.add(ICON_FILE + i, menu_text(&name));
            }
            if files.is_empty() {
                let empty = if app.kind == apps::Kind::Downloads {
                    "No downloads"
                } else {
                    "Empty"
                };
                menu.add(0, empty).enabled(false);
            }
            menu.separator();
            menu.add(ICON_OPEN_FOLDER, "Open in File Explorer");
            menu.separator();
            menu.add(ICON_ADD_FOLDER, "Add Folder to Dock…");
            if app.kind == apps::Kind::Stack {
                menu.add(ICON_REMOVE_FOLDER, "Remove from Dock");
            }
        }
        apps::Kind::Group => {
            let front = running::foreground_window();
            for (i, &window) in windows.iter().take(MENU_ITEMS).enumerate() {
                let title = preview::window_title(window);
                let title = if title.trim().is_empty() {
                    app.name.clone()
                } else {
                    title
                };
                menu.add(ICON_WINDOW + i, menu_text(&title))
                    .checked(Some(window) == front);
            }
            if !windows.is_empty() {
                menu.separator();
            }
            menu.add(ICON_OPEN, "Show Apps");
            menu.separator();
            menu.add(ICON_UNGROUP, "Ungroup");
        }
        apps::Kind::Spacer => {
            menu.add(ICON_REMOVE_SPACER, "Remove Spacer");
        }
        apps::Kind::Window => {
            menu.add(ICON_OPEN, "Open");
            menu.separator();
            menu.add(ICON_QUIT, "Close Window");
        }
        apps::Kind::AllApps => {
            menu.add(ICON_OPEN, "Open");
            menu.separator();
            menu.add(ICON_REMOVE_ALL_APPS, "Remove from Dock");
        }
        apps::Kind::Start => {
            menu.add(ICON_OPEN, "Open");
            menu.separator();
            menu.add(ICON_REMOVE_START, "Remove from Dock");
        }
        apps::Kind::RecycleBin => {
            menu.add(ICON_OPEN, "Open");
            menu.separator();
            menu.add(ICON_EMPTY_BIN, "Empty Recycle Bin")
                .enabled(apps::recycle_bin_full());
        }
    }
    let choice = menu::show(hwnd, &menu, at);

    match choice {
        0 => {}
        ICON_OPEN if app.kind == apps::Kind::Window => {
            if let Some(window) = app.tile_window() {
                running::activate(window);
            }
        }
        ICON_QUIT if app.kind == apps::Kind::Window => {
            if let Some(window) = app.tile_window() {
                running::close(window);
            }
        }
        ICON_OPEN if app.kind == apps::Kind::AllApps => apps_view::toggle(),
        ICON_OPEN if app.kind == apps::Kind::Start => shell::open_start(),
        ICON_OPEN if app.kind == apps::Kind::Group => open_group(hwnd, index),
        ICON_UNGROUP => ungroup(hwnd, &app.key()),
        ICON_REMOVE_ALL_APPS => remove_all_apps(hwnd),
        ICON_REMOVE_START => remove_start(hwnd),
        ICON_OPEN => {
            if app.kind == apps::Kind::App && windows.is_empty() {
                with_dock(|d| d.bounce(index));
            }
            app.launch();
        }
        ICON_KEEP => keep_in_dock(hwnd, &app, !docked),
        ICON_ADD_SPACER => add_spacer(hwnd, &app, false),
        ICON_ADD_SMALL_SPACER => add_spacer(hwnd, &app, true),
        ICON_REMOVE_SPACER => keep_in_dock(hwnd, &app, false),
        ICON_ADD_FOLDER => {
            if let Some(folder) = shell::pick_folder(hwnd) {
                set_stack(hwnd, &folder, true);
            }
        }
        ICON_REMOVE_FOLDER => {
            if let apps::Target::Parsing(folder) = &app.target {
                set_stack(hwnd, folder, false);
            }
        }
        ICON_CHANGE_ICON => {
            if let Some(picture) = shell::pick_icon(hwnd)
                && custom_icons::set(&app.key(), std::path::Path::new(&picture))
            {
                with_dock(|d| d.reload_icon(&app.key()));
            }
        }
        ICON_DEFAULT_ICON => {
            custom_icons::clear(&app.key());
            with_dock(|d| d.reload_icon(&app.key()));
        }
        ICON_SHOW_FILE => {
            if let Some(file) = app.file() {
                shell::show_in_explorer(&file);
            }
        }
        ICON_HIDE => hide_windows(windows),
        ICON_QUIT if force_quit => {
            // Found by app, since the Dock may have changed while the menu was open.
            let icon = with_dock(|d| {
                let at = d.apps.iter().position(|a| a.key() == app.key())?;
                d.icons
                    .get(at)
                    .and_then(|icon| icon.large.clone().or_else(|| icon.small.clone()))
            })
            .flatten();
            forcequit::quit_now(&app.name, icon, &windows);
        }
        ICON_QUIT => windows.iter().for_each(|&window| running::close(window)),
        ICON_OPEN_FOLDER => app.launch(),
        ICON_EMPTY_BIN => shell::empty_recycle_bin(hwnd),
        id if (ICON_WINDOW..ICON_WINDOW + MENU_ITEMS).contains(&id) => {
            if let Some(&window) = windows.get(id - ICON_WINDOW) {
                running::activate(window);
            }
        }
        id if (ICON_FILE..ICON_FILE + MENU_ITEMS).contains(&id) => {
            if let Some(file) = files.get(id - ICON_FILE) {
                shell::open_path(&file);
            }
        }
        id if id >= ICON_JUMP => {
            if let Some(opens) = jump_opens.get(id - ICON_JUMP) {
                jumplist::open(opens, app.exe.as_deref());
            }
        }
        _ => {}
    }
}

/// Files being dragged are at screen point `at`: the dock magnifies under them as under the
/// pointer, and names the icon they'd be dropped on.
fn files_over(at: POINT) -> drop::Over {
    with_dock(|d| {
        let (x, y) = (at.x - d.position.x, at.y - d.position.y);
        if !d.tracking {
            d.reveal.target = 1.0;
        }
        d.cursor = d.layout.to_row(x, y).0 as f32;
        d.magnify.target = 1.0;
        d.dirty = true;
        d.start_animating();
        if !d.shown() {
            return drop::Over::Nothing;
        }
        // On the bar but not on an icon (a gap, a spacer, the ends): a folder can join the
        // Dock there.
        let (left, top, right, bottom) = d.layout.bar_window(&d.frame);
        let (fx, fy) = (x as f32, y as f32);
        let on_bar = fx >= left && fx < right && fy >= top && fy < bottom;
        let bar = if on_bar {
            drop::Over::Bar
        } else {
            drop::Over::Nothing
        };
        let Some(index) = d.layout.hit(&d.frame, x, y) else {
            return bar;
        };
        if d.hovered_icon != Some(index) {
            d.hovered_icon = Some(index);
            d.update_label();
        }
        let Some(app) = d.apps.get(index) else {
            return bar;
        };
        // Nothing can be dropped on a spacer, but a folder can join the Dock beside it.
        if app.kind == apps::Kind::Spacer {
            return bar;
        }
        // The folders hand the files to the shell; apps are given them by the dock.
        match app.kind {
            apps::Kind::App => drop::Over::Icon(index, None),
            _ => match app.shell_item() {
                Some(item) => drop::Over::Icon(index, Some(item)),
                None => drop::Over::Nothing,
            },
        }
    })
    .unwrap_or(drop::Over::Nothing)
}

/// A folder was let go on the Dock but not on an icon: it joins the Dock as a stack.
fn folder_dropped(folder: &str) -> bool {
    let Some(hwnd) = with_dock(|d| d.hwnd) else {
        return false;
    };
    set_stack(hwnd, folder, true);
    true
}

/// The dragged files left the dock, or were dropped.
fn files_left() {
    with_dock(|d| {
        d.hovered_icon = None;
        d.update_label();
        d.pointer_left_dock();
    });
}

/// Files were dropped on app icon `index`: it opens them, bouncing if it has to start up.
fn files_open(index: usize, data: &IDataObject) -> bool {
    let Some((app, running)) = with_dock(|d| {
        let app = d.apps.get(index)?.clone();
        Some((app, d.running.get(index).copied().unwrap_or(false)))
    })
    .flatten() else {
        return false;
    };
    let opened = app.open_files(data);
    if opened && !running {
        with_dock(|d| d.bounce(index));
    }
    opened
}

/// Carries out a drop, then lets the dock catch up with whatever changed while dragging.
fn finish_drop(hwnd: HWND, action: DropAction) {
    match action {
        DropAction::Remove(app) if app.kind == apps::Kind::AllApps => remove_all_apps(hwnd),
        DropAction::Remove(app) if app.kind == apps::Kind::Start => remove_start(hwnd),
        DropAction::Remove(app) => keep_in_dock(hwnd, &app, false),
        DropAction::Keep(app, to) => {
            keep_in_dock(hwnd, &app, true);
            // It joined at the end of the kept apps; move it to where it was dropped.
            let resized = with_dock(|d| {
                let key = app.key();
                let mut order: Vec<String> =
                    d.apps[..d.docked_end].iter().map(apps::App::key).collect();
                if let Some(from) = order.iter().position(|k| *k == key) {
                    let to = to.min(order.len() - 1);
                    drag::move_item(&mut order, from, to);
                }
                d.list.order = order;
                d.list.save();
                d.refresh(false)
            })
            .unwrap_or(false);
            if resized {
                fit_to_screen(hwnd);
            }
        }
        DropAction::Group(app, onto) => group_apps(hwnd, &app, &onto),
        DropAction::Reorder => {
            with_dock(|d| {
                d.list.order = d.apps[..d.docked_end].iter().map(apps::App::key).collect();
                d.list.save();
            });
        }
        DropAction::Cancel => {
            // Put back anything that moved aside while dragging.
            with_dock(|d| {
                d.refresh_waiting.get_or_insert(false);
            });
        }
    }
    let resized = with_dock(|d| {
        let resized = d.refresh_after_drag();
        // The pointer may have been let go anywhere: look where it is now.
        d.pointer_left_dock();
        resized
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// Adds `folder` to the dock as a stack, or takes it away.
fn set_stack(hwnd: HWND, folder: &str, add: bool) {
    let resized = with_dock(|d| {
        let same = |f: &String| f.eq_ignore_ascii_case(folder);
        d.list.stacks.retain(|f| !same(f));
        if add {
            d.list.stacks.push(folder.to_owned());
        }
        d.list.save();
        d.load_stacks();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// Puts a new spacer, `small` or not, in the dock right after `app`.
fn add_spacer(hwnd: HWND, app: &apps::App, small: bool) {
    let resized = with_dock(|d| {
        let mut order: Vec<String> = d.apps[..d.docked_end].iter().map(apps::App::key).collect();
        let spacer = dock_list::new_spacer(&d.list.order, small);
        let at = order
            .iter()
            .position(|k| *k == app.key())
            .map_or(order.len(), |i| i + 1);
        order.insert(at, spacer);
        d.list.order = order;
        d.list.save();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

/// Takes Apps out of the Dock by turning its switch off, which also brings it back.
fn remove_all_apps(hwnd: HWND) {
    change_settings(hwnd, |s| s.features.set(Feature::AllApps, false));
}

/// Takes Start out of the Dock, as [`remove_all_apps`] does Apps.
fn remove_start(hwnd: HWND) {
    change_settings(hwnd, |s| s.features.set(Feature::StartButton, false));
}

/// How the Dock knows `app`, one of Apps', and whether it's kept there.
fn app_in_dock(app: &apps::App) -> (apps::App, bool) {
    with_dock(|d| {
        let (docked, others) = d.apps.split_at(d.docked_end.min(d.apps.len()));
        let find = |apps: &[apps::App]| apps.iter().find(|a| app.is_same(a)).cloned();
        if let Some(found) = find(docked) {
            return Some((found, true));
        }
        // A pin taken out of the Dock, or else a running app.
        Some((find(&d.pins).or_else(|| find(others))?, false))
    })
    .flatten()
    .unwrap_or_else(|| (app.clone(), false))
}

/// Keeps `app` in the Dock, or takes it out, from Apps.
fn keep_from_apps(app: &apps::App, keep: bool) {
    if let Some(hwnd) = with_dock(|d| d.hwnd) {
        keep_in_dock(hwnd, app, keep);
    }
}

/// Keeps `app` in the dock, or takes it out: an app kept by the dock is forgotten, and a
/// taskbar pin is hidden from the dock. It stays pinned: unpinning an app makes Windows forget
/// its recent items, and File Explorer's pinned folders with them. A running app stays until it
/// closes, as on macOS.
fn keep_in_dock(hwnd: HWND, app: &apps::App, keep: bool) {
    let resized = with_dock(|d| {
        let key = app.key();
        // Kept, or taken out: either way it's no longer one of the recent apps.
        d.list
            .recent
            .retain(|k| apps::App::from_kept(k).key() != key);
        if keep {
            d.list.removed.retain(|k| *k != key);
            let pinned = d.pins.iter().any(|pin| pin.key() == key);
            if !pinned
                && !d
                    .list
                    .kept
                    .iter()
                    .any(|k| apps::App::from_kept(k).key() == key)
            {
                let Some(kept) = app.to_kept() else {
                    return false;
                };
                d.list.kept.push(kept);
            }
        } else {
            d.list.kept.retain(|k| apps::App::from_kept(k).key() != key);
            if d.pins.iter().any(|pin| pin.key() == key) && !d.list.removed.contains(&key) {
                d.list.removed.push(key.clone());
            }
            d.list.order.retain(|k| *k != key);
        }
        d.list.save();
        d.refresh(false)
    })
    .unwrap_or(false);
    if resized {
        fit_to_screen(hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // A click never takes the front from the app the user is in. WS_EX_NOACTIVATE alone
        // isn't enough while Limani's own Settings window is in front: being on the dock's
        // thread, it would hand the front to the dock, and a click on Limani's icon would
        // bring Settings back instead of minimizing it.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // An up-and-down arrow over a divider, which resizes the dock, and a hand over an
        // icon.
        WM_SETCURSOR if win::over_inside(lparam) => {
            let (x, y) = win::cursor_in(hwnd);
            let shape = with_dock(|d| {
                if d.resizing.is_some() || d.on_divider(x, y) {
                    if d.layout.side.vertical() {
                        IDC_SIZEWE
                    } else {
                        IDC_SIZENS
                    }
                } else if d.clickable_at(x, y) {
                    IDC_HAND
                } else {
                    IDC_ARROW
                }
            });
            win::show_pointer(shape.unwrap_or(IDC_ARROW))
        }
        WM_DESKTOP_CLICK => {
            let at = desktop_click::point(lparam);
            if wparam.0 == 1 {
                // Asked before anything is borrowed: it calls into Explorer.
                let counts = desktop_click::on_bare_desktop(at);
                DESKTOP_PRESS.with_borrow_mut(|press| press.down(at, counts));
            } else if DESKTOP_PRESS.with_borrow_mut(|press| {
                let double =
                    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
                let double = std::time::Duration::from_millis(u64::from(double));
                press.up(at, desktop_click::slack(), Instant::now(), double)
            }) {
                shell::press_win_key(b'D');
            }
            LRESULT(0)
        }
        WM_HOT_CORNER => {
            hot_corner(hwnd, wparam.0);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = win::point(lparam);
            let resizing = with_dock(|d| {
                if !d.on_divider(x, y) {
                    return false;
                }
                let screen = crate::win::cursor();
                d.resizing = Some((screen, d.settings.icon_size));
                d.magnify.target = 0.0;
                d.start_animating();
                true
            })
            .unwrap_or(false);
            if resizing {
                unsafe { SetCapture(hwnd) };
                return LRESULT(0);
            }
            let pressed = with_dock(|d| {
                d.popup_closed = None;
                d.press_icon(x, y)
            });
            if pressed.unwrap_or(false) {
                // Keep getting the pointer's moves even outside the dock, for dragging.
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            // The end of a resize: keep the new size.
            if let Some(settings) = with_dock(|d| d.resizing.take().map(|_| d.settings)).flatten() {
                unsafe {
                    let _ = ReleaseCapture();
                }
                settings.save();
                return LRESULT(0);
            }
            let (x, y) = win::point(lparam);
            // A release with no press of its own ends a click that shut a stack or a menu. On
            // the icon of the stack that shut it opens nothing; on another it opens that one.
            let (ignored, dropped) = with_dock(|d| {
                let pressed = d.press.take().map(|(index, ..)| index);
                let closed = d.popup_closed.take();
                let ignored = release_ignored(pressed, closed, d.layout.hit(&d.frame, x, y));
                (ignored, d.drag.is_some().then(|| d.drop_icon(x, y)))
            })
            .unwrap_or((false, None));
            unsafe {
                let _ = ReleaseCapture();
            }
            match dropped {
                Some(action) => finish_drop(hwnd, action),
                None if !ignored => {
                    let shift = wparam.0 & MK_SHIFT != 0;
                    let ctrl = wparam.0 & MK_CONTROL != 0;
                    let alt = hotkeys::alt_held();
                    if !((ctrl || alt) && modifier_click(lparam, ctrl, alt)) {
                        click_icon(lparam, shift);
                    }
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // A resize cut short keeps the size reached so far.
            if let Some(settings) = with_dock(|d| d.resizing.take().map(|_| d.settings)).flatten() {
                settings.save();
            }
            let cancelled = with_dock(|d| {
                let dragging = d.drag.is_some();
                d.cancel_drag();
                dragging
            })
            .unwrap_or(false);
            if cancelled {
                finish_drop(hwnd, DropAction::Cancel);
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            click_icon(lparam, true);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = win::point(lparam);
            let screen = crate::win::cursor();
            if let Some(resize) = with_dock(|d| d.resizing.map(|_| d.resize_to(screen))).flatten() {
                if let Some(settings) = resize
                    && with_dock(|d| d.apply_settings(settings, false)).unwrap_or(false)
                {
                    fit_to_screen(hwnd);
                }
                return LRESULT(0);
            }
            let start_tracking = with_dock(|d| {
                d.drag_to(x, y);
                d.pointer_entered(x, y);
                !std::mem::replace(&mut d.tracking, true)
            })
            .unwrap_or(false);
            if start_tracking {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if with_dock(|d| d.pointer_left_dock()).is_none() {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STARTUP_HIDE_TIMER => {
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, STARTUP_HIDE_TIMER);
            // Apps' icons load in the background now, not on its first opening.
            let apps_in_use = with_dock(|d| {
                d.settings.has(Feature::AllApps) || d.settings.win_key == settings::WinTap::Apps
            });
            if apps_in_use == Some(true) {
                apps_view::preload();
            }
            with_dock(|d| {
                if d.hides() && !d.tracking {
                    d.reveal.target = 0.0;
                    d.start_animating();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FOLLOW_TIMER => {
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, FOLLOW_TIMER);
            let pointer = crate::win::cursor();
            let there = shell::screen_at(pointer).monitor;
            let here = with_dock(|d| d.screen().monitor);
            // Still pressed against the Dock's edge of another screen.
            let side = with_dock(|d| d.settings.dock_side).unwrap_or_default();
            if here.is_some_and(|here| here != there) && at_edge(pointer, &there, side) {
                move_dock_to(hwnd, pointer);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SETTLE_TIMER => {
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, SETTLE_TIMER);
            shell::hide_taskbar();
            with_dock(|d| d.work_area_retries = 0);
            fit_to_screen(hwnd);
            with_dock(|d| d.look_at_filled_screens());
            LRESULT(0)
        }
        WM_WINDOW_MINIMIZED => {
            let window = HWND(wparam.0 as *mut _);
            with_dock(|d| d.title_bar_genie(window));
            LRESULT(0)
        }
        WM_WINDOWS_CHANGED => {
            seasons::windows_changed();
            schedule_refresh(hwnd, false);
            LRESULT(0)
        }
        WM_FOCUS_CHANGED => {
            seasons::windows_changed();
            crate::win::start_timer(hwnd, FOCUS_TIMER, FOCUS_MS);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ANIMATIONS_TIMER => {
            crate::win::stop_timer(hwnd, ANIMATIONS_TIMER);
            if with_dock(|d| d.restore_animations()).is_none() {
                // Busy further up the stack: try again shortly.
                crate::win::start_timer(hwnd, ANIMATIONS_TIMER, ANIMATIONS_OFF_MS);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FOCUS_TIMER => {
            // Which app is in front, and whether it fills the screen, mustn't go unlooked at.
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, FOCUS_TIMER);
            with_dock(|d| d.update_active());
            check_fullscreen(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == APPS_TIMER => {
            // Loading a new app's icon takes a few frames' time, so wait for the dock to stop
            // growing or sliding rather than stutter it; the timer keeps running until then.
            // A launch bounce doesn't wait, since this is what notices the app's window.
            if !with_dock(|d| d.moving()).unwrap_or(true) {
                crate::win::stop_timer(hwnd, APPS_TIMER);
                refresh(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PREVIEW_SHOW_TIMER => {
            with_dock(|d| {
                d.stop_timer(PREVIEW_SHOW_TIMER);
                if let (true, Some(index)) = (d.tracking, d.hovered_icon) {
                    d.show_preview(index);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PREVIEW_HIDE_TIMER => {
            with_dock(|d| {
                d.stop_timer(PREVIEW_HIDE_TIMER);
                if !d.tracking && !d.tracking_preview {
                    d.hide_preview();
                    d.hide_unless_pointer_near();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PEEK_TIMER => {
            with_dock(|d| {
                d.stop_timer(PEEK_TIMER);
                match (d.tracking_preview, d.preview.hovered_window()) {
                    (true, Some(window)) => d.peek.show(window, d.preview.hwnd),
                    _ => d.peek.hide(),
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SETTINGS_TIMER => {
            // A change made in the file is taken on once the dock is free to take it.
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, SETTINGS_TIMER);
            reload_settings(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == WORK_AREA_TIMER => {
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, WORK_AREA_TIMER);
            check(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CHECK_TIMER => {
            if dock_busy() {
                return LRESULT(0);
            }
            crate::win::stop_timer(hwnd, CHECK_TIMER);
            check(hwnd);
            // The taskbar's hiding may have been changed in Windows' own settings.
            settings_ui::show_values(settings_values());
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = win::point(lparam);
            let index = with_dock(|d| {
                d.hide_preview();
                d.shown().then(|| d.layout.hit(&d.frame, x, y)).flatten()
            })
            .flatten();
            match index {
                Some(index) => icon_menu(hwnd, index),
                None => show_menu(hwnd),
            }
            LRESULT(0)
        }
        WM_UPDATE => {
            settings_ui::update_checked();
            update::show_result(hwnd, WM_UPDATE);
            settings_ui::redraw();
            LRESULT(0)
        }
        WM_APPBAR => {
            match wparam.0 as u32 {
                ABN_STATECHANGE => check_soon(hwnd),
                ABN_FULLSCREENAPP => {
                    let front =
                        unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                    let mut place = RECT::default();
                    let told = (lparam.0 != 0
                        && unsafe { GetWindowRect(front, &mut place) }.is_ok())
                    .then_some((front, place));
                    with_dock(|d| d.told_fullscreen = told);
                    check_fullscreen(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        // Explorer doesn't always say what changed when it recalculates the work area, so
        // every settings change gets a look; when nothing differs this does nothing.
        WM_SETTINGCHANGE => {
            check_soon(hwnd);
            // Windows' light or dark mode may have changed, its accent colour or transparency.
            if let Some(settings) = with_dock(|d| d.settings) {
                apply_theme(&settings);
            }
            // Sent as "ImmersiveColorSet" when transparency or light and dark change.
            let colours = lparam.0 != 0
                && unsafe { PCWSTR(lparam.0 as *const u16).to_string() }
                    .is_ok_and(|area| area == "ImmersiveColorSet");
            if colours {
                glass::changed();
                with_dock(|d| {
                    d.look_under_bar();
                    for bar in d.menubar.all_mut() {
                        bar.look_under_bar();
                        bar.draw();
                    }
                    d.dirty = true;
                    d.start_animating();
                });
            }
            LRESULT(0)
        }
        // Shutting down or logging off ends Limani without `shut_down`: the taskbar setting it
        // changed is put back here.
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                shell::restore_other_taskbars();
                shell::give_back_autohide();
            }
            LRESULT(0)
        }
        // A change of scale alone comes as this; the Dock keeps to its own layout.
        WM_DISPLAYCHANGE | windows::Win32::UI::WindowsAndMessaging::WM_DPICHANGED => {
            check_soon(hwnd);
            LRESULT(0)
        }
        WM_BADGES => {
            with_dock(|d| {
                d.dirty = true;
                d.start_animating();
            });
            if badges::any_busy() {
                // Left alone if it's running: starting it again would put it off.
                if !BUSY.replace(true) {
                    crate::win::start_timer(hwnd, BUSY_TIMER, BUSY_MS);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == LENS_TIMER => {
            with_dock(|d| d.watch_lens());
            LRESULT(0)
        }
        WM_LENS => {
            with_dock(|d| {
                if d.lens.receive() {
                    d.redraw();
                }
                for bar in d.menubar.all_mut() {
                    bar.lens_received();
                }
                let mut received = false;
                for mirror in &mut d.mirrors {
                    if mirror.lens.receive() {
                        mirror.stale();
                        received = true;
                    }
                }
                if received {
                    d.draw_mirrors();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == BUSY_TIMER => {
            if !badges::any_busy() {
                BUSY.set(false);
                crate::win::stop_timer(hwnd, BUSY_TIMER);
            }
            // Not behind a game or a video: nobody would see it. Once more when the last one
            // is done, in case its window closed without taking it away.
            let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            if !running::is_fullscreen(front) {
                with_dock(|d| {
                    if d.shown() {
                        d.dirty = true;
                        d.start_animating();
                    }
                });
            }
            LRESULT(0)
        }
        message if message != 0 && message == SHELL_HOOK.get() => {
            if wparam.0 == HSHELL_FLASH {
                let window = HWND(lparam.0 as *mut _);
                with_dock(|d| d.want_attention(window));
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == REVEAL_TIMER => {
            with_dock(|d| d.reveal_due());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == NEAR_TIMER => {
            with_dock(|d| {
                d.stop_timer(NEAR_TIMER);
                if !d.tracking {
                    d.hide_unless_pointer_near();
                }
            });
            LRESULT(0)
        }
        buddy::WM_BUDDY => {
            match wparam.0 {
                buddy::FRAME => {
                    buddy::frame_taken();
                    with_dock(|d| d.buddy_tick());
                }
                kind => {
                    with_dock(|d| {
                        d.buddy.poke(if kind == buddy::CLICK {
                            buddy::Poke::Click
                        } else {
                            buddy::Poke::Hover
                        })
                    });
                }
            }
            LRESULT(0)
        }
        seasons::WM_SEASON => {
            seasons::frame_taken();
            with_dock(|d| d.seasons_tick());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SEASON_TIMER => {
            with_dock(|d| d.seasons_tick());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == EQ_TIMER => {
            with_dock(|d| d.equalizer_tick());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == BUDDY_TIMER => {
            with_dock(|d| d.buddy_tick());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == ATTENTION_TIMER => {
            with_dock(|d| d.next_attention_round());
            LRESULT(0)
        }
        // The dock's own announcement, asking apps for their tray icons: nothing to redo.
        message if message == TASKBAR_CREATED.get() && tray::announcing() => LRESULT(0),
        message if message == TASKBAR_CREATED.get() => {
            // Explorer restarted: it has a new taskbar to hide and has forgotten the app bar.
            tray::take_front();
            shell::register_appbar(hwnd, WM_APPBAR);
            shell::hide_taskbar();
            schedule_refresh(hwnd, true);
            fit_to_screen(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            shut_down(hwnd);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The strips along the other screens' bottoms: the pointer pushing against one moves the
/// dock to that screen once it's stayed a moment.
unsafe extern "system" fn follow_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_MOUSEMOVE {
        if let Some(dock) = with_dock(|d| d.hwnd) {
            crate::win::start_timer(dock, FOLLOW_TIMER, FOLLOW_MS);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The edge strip only reveals the dock; the dock itself handles everything else.
unsafe extern "system" fn edge_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            if with_dock(|d| d.edge_reached()).is_some() {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if with_dock(|d| d.pointer_left_edge()).is_none() {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The strip along the top of the screen while the menu bar hides: the pointer touching it
/// brings the bar down, and the bar's timer takes over until it has gone again.
unsafe extern "system" fn bar_edge_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            let cursor = crate::win::cursor();
            if with_dock(|d| {
                d.step_bars(cursor);
                d.keep_bar_stepping();
            })
            .is_none()
            {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The previews: highlight the window under the pointer, switch to it on click, or close it
/// with its close button.
unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            let (x, y) = win::point(lparam);
            let start_tracking = with_dock(|d| {
                d.stop_timer(PREVIEW_HIDE_TIMER);
                let icon = d.preview_icon();
                if d.preview.hover(x, y, icon.as_ref()) {
                    d.update_peek();
                }
                !std::mem::replace(&mut d.tracking_preview, true)
            })
            .unwrap_or(false);
            if start_tracking {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            // Windows also reports a leave when the windows around the pointer change; if the
            // pointer is in fact still on the previews, keep going as if nothing happened.
            let still_here = unsafe { WindowFromPoint(crate::win::cursor()) } == hwnd;
            if still_here {
                track_leave(hwnd);
                return LRESULT(0);
            }
            let handled = with_dock(|d| {
                d.tracking_preview = false;
                let icon = d.preview_icon();
                d.preview.unhover(icon.as_ref());
                d.update_peek();
                if d.preview.visible() {
                    d.start_timer(PREVIEW_HIDE_TIMER, PREVIEW_HIDE_MS);
                }
            });
            if handled.is_none() {
                retry_later(hwnd, message);
            }
            LRESULT(0)
        }
        // A hand over a window and its close button.
        WM_SETCURSOR if win::over_inside(lparam) => {
            let (x, y) = win::cursor_in(hwnd);
            let over = with_dock(|d| d.preview.hit(x, y).is_some()).unwrap_or(false);
            win::show_pointer(if over { IDC_HAND } else { IDC_ARROW })
        }
        WM_LBUTTONUP => {
            let (x, y) = win::point(lparam);
            let hit = with_dock(|d| d.preview.hit(x, y)).flatten();
            match hit {
                Some(preview::Hit::Window(window)) => {
                    // Nothing else says the pointer is done with a hiding Dock.
                    with_dock(|d| {
                        d.hide_preview();
                        d.hide_unless_pointer_near();
                    });
                    running::activate(window);
                }
                Some(preview::Hit::Close(window)) => running::close(window),
                None => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn menubar_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_RBUTTONDBLCLK => {
            let (x, _) = win::point(lparam);
            let hit = with_dock(|d| {
                d.tooltip.hide();
                d.menubar.point_at(hwnd);
                let item = d.menubar.current().hit(x)?;
                let anchor = match item {
                    menubar::Item::Tray(index) => Some(d.menubar.current().tray_anchor(index)),
                    _ => None,
                };
                Some((item, anchor))
            })
            .flatten();
            match hit {
                // Tray icons get every press, as the taskbar passes them on.
                Some((menubar::Item::Tray(index), Some(at))) => {
                    let (button, press) = match message {
                        WM_LBUTTONDOWN => (tray::Button::Left, tray::Press::Down),
                        WM_LBUTTONUP => (tray::Button::Left, tray::Press::Up),
                        WM_LBUTTONDBLCLK => (tray::Button::Left, tray::Press::Double),
                        WM_RBUTTONDOWN => (tray::Button::Right, tray::Press::Down),
                        WM_RBUTTONUP => (tray::Button::Right, tray::Press::Up),
                        _ => (tray::Button::Right, tray::Press::Double),
                    };
                    tray::press(index, button, press, at.x, at.y);
                }
                // The bar's own menus open on press.
                Some((item, _)) if message == WM_LBUTTONDOWN => menubar_click(hwnd, item),
                // These open and shut, so a quick second click counts too.
                Some((item @ (menubar::Item::TrayArrow | menubar::Item::Spotlight), _))
                    if message == WM_LBUTTONDBLCLK =>
                {
                    menubar_click(hwnd, item)
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, _) = win::point(lparam);
            let entered = with_dock(|d| {
                d.menubar.point_at(hwnd);
                let bar = d.menubar.current_mut();
                let entered = bar.hovered().is_none();
                let item = bar.hit(x);
                if bar.set_hovered(item) {
                    d.tooltip.hide();
                    if matches!(item, Some(menubar::Item::Tray(_))) {
                        crate::win::start_timer(hwnd, TOOLTIP_TIMER, TOOLTIP_MS);
                    }
                }
                entered
            })
            .unwrap_or(false);
            if entered {
                track_leave(hwnd);
            }
            LRESULT(0)
        }
        // Spotlight closes when it loses the front, so a click on its magnifying glass must
        // not take it, or the click would open it again.
        WM_MOUSEACTIVATE
            if with_dock(|d| d.menubar.at(hwnd)?.hit(win::cursor_in(hwnd).0))
                .flatten()
                .is_some_and(|item| item == menubar::Item::Spotlight) =>
        {
            LRESULT(MA_NOACTIVATE as isize)
        }
        // A hand over anything that can be clicked, the arrow elsewhere.
        WM_SETCURSOR => {
            let (x, _) = win::cursor_in(hwnd);
            let over_item = with_dock(|d| d.menubar.at(hwnd).is_some_and(|b| b.hit(x).is_some()))
                .unwrap_or(false);
            win::show_pointer(if over_item { IDC_HAND } else { IDC_ARROW })
        }
        WM_MOUSELEAVE => {
            let handled = with_dock(|d| {
                if let Some(bar) = d.menubar.at(hwnd) {
                    bar.set_hovered(None);
                }
                d.tooltip.hide();
            });
            if handled.is_none() {
                retry_later(hwnd, message);
            }
            crate::win::stop_timer(hwnd, TOOLTIP_TIMER);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == BAR_TIMER => {
            let cursor = crate::win::cursor();
            if with_dock(|d| {
                d.step_bars(cursor);
                d.keep_bar_stepping();
            })
            .is_none()
                // Busy isn't gone: the bars step again on the next tick.
                && !dock_busy()
            {
                crate::win::stop_timer(hwnd, BAR_TIMER);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TOOLTIP_TIMER => {
            crate::win::stop_timer(hwnd, TOOLTIP_TIMER);
            with_dock(|d| {
                let Some(bar) = d.menubar.at(hwnd) else {
                    return;
                };
                let Some(menubar::Item::Tray(index)) = bar.hovered() else {
                    return;
                };
                let Some(tip) = bar.tray_tip(index).map(str::to_owned) else {
                    return;
                };
                let at = bar.tray_anchor(index);
                let screen = bar.monitor();
                let gap = (6.0 * d.scale).round() as i32;
                d.tooltip.show_below(&tip, at.x, at.y + gap, &screen);
            });
            LRESULT(0)
        }
        WM_DOCK_SHORTCUT => {
            dock_shortcut(wparam.0, lparam.0 != 0);
            LRESULT(0)
        }
        WM_SHORTCUT => {
            if let Some(shortcut) = hotkeys::Shortcut::from_code(wparam.0) {
                run_shortcut(shortcut, lparam.0 != 0);
            }
            LRESULT(0)
        }
        WM_SWITCHER => {
            if wparam.0 == hotkeys::OPEN_SWITCHER {
                let entries = with_dock(|d| d.switcher_entries()).unwrap_or_default();
                // Shows its window, so nothing may be borrowed.
                switcher::start(entries, lparam.0 != 0);
            } else if let Some(command) = switcher::Command::from_code(wparam.0) {
                switcher::command(command);
            }
            LRESULT(0)
        }
        WM_APPS_VIEW if wparam.0 != 0 => {
            crate::win::start_timer(hwnd, APPS_VIEW_TIMER, SPOTLIGHT_MS);
            LRESULT(0)
        }
        WM_APPS_VIEW => {
            apps_view::toggle();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == APPS_VIEW_TIMER => {
            crate::win::stop_timer(hwnd, APPS_VIEW_TIMER);
            apps_view::toggle();
            LRESULT(0)
        }
        WM_SPOTLIGHT if wparam.0 != 0 => {
            crate::win::start_timer(hwnd, SPOTLIGHT_TIMER, SPOTLIGHT_MS);
            LRESULT(0)
        }
        WM_OPEN_SETTINGS => {
            open_settings();
            LRESULT(0)
        }
        WM_SPOTLIGHT => {
            spotlight::toggle(spotlight::Host {
                settings: open_settings,
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SPOTLIGHT_TIMER => {
            crate::win::stop_timer(hwnd, SPOTLIGHT_TIMER);
            spotlight::toggle(spotlight::Host {
                settings: open_settings,
            });
            LRESULT(0)
        }
        WM_TRAY_CHANGED => {
            refresh_tray();
            LRESULT(0)
        }
        // The time was changed, or the PC woke: the clock is read again now, not at the next
        // minute.
        WM_TIMECHANGE | WM_POWERBROADCAST => {
            crate::win::start_timer(hwnd, CLOCK_TIMER, 100);
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_TIMER if wparam.0 == CLOCK_TIMER => {
            let next = with_dock(|d| {
                for bar in d.menubar.all_mut() {
                    bar.tick_clock();
                }
                d.menubar.main().ms_to_next_tick()
            })
            .unwrap_or(60_000);
            crate::win::start_timer(hwnd, CLOCK_TIMER, next);
            LRESULT(0)
        }
        WM_NOW_PLAYING => {
            with_dock(|d| {
                let now = media::now_playing();
                for bar in d.menubar.all_mut() {
                    bar.set_now_playing(now.clone());
                }
                d.equalizer_sync();
            });
            LRESULT(0)
        }
        WM_LANGUAGE => {
            crate::win::start_timer(hwnd, LANGUAGE_TIMER, LANGUAGE_MS);
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            clipboard::changed(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == LANGUAGE_TIMER => {
            crate::win::stop_timer(hwnd, LANGUAGE_TIMER);
            with_dock(|d| d.update_language());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == HAND_BACK_TIMER => {
            crate::win::stop_timer(hwnd, HAND_BACK_TIMER);
            match HANDED_BACK.take() {
                Some(HandedBack::Emoji) => shell::press_win_key(VK_PERIOD),
                Some(HandedBack::Language(app, layout)) => {
                    language::switch(language::typing(app), layout);
                    crate::win::start_timer(hwnd, LANGUAGE_TIMER, LANGUAGE_MS);
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == COUNTDOWN_TIMER => {
            count_down(hwnd);
            LRESULT(0)
        }
        WM_EXTRAS => {
            with_dock(|d| d.show_extras());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STATS_TIMER => {
            crate::win::start_timer(hwnd, STATS_TIMER, STATS_MS);
            with_dock(|d| {
                // Nothing is read while every bar is put away for a full-screen app. The
                // first reading after it averages over that time.
                if !d.menubar.all().any(menubar::MenuBar::can_show) {
                    return;
                }
                let usage = d.stats.read();
                for bar in d.menubar.all_mut() {
                    bar.set_usage(Some(usage));
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STATUS_TIMER => {
            with_dock(|d| {
                d.read_extras();
                let status = d.status.read();
                for bar in d.menubar.all_mut() {
                    bar.set_status(status);
                    // In case Windows didn't say the PC woke.
                    bar.tick_clock();
                }
                d.check_recycle_bin();
                d.update_language();
                d.buddy_look_at_power();
            });
            tray::prune();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Shows the tray icons as they are now.
fn refresh_tray() {
    let pictures = tray::with_icons(|icons| {
        icons
            .iter()
            .filter(|icon| icon.visible())
            .filter_map(|icon| Some((icon.picture.clone()?, icon.tip.clone())))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    with_dock(|d| {
        for bar in d.menubar.all_mut() {
            bar.set_tray(pictures.clone());
        }
    });
}

fn menubar_click(hwnd: HWND, item: menubar::Item) {
    match item {
        menubar::Item::System => system_menu(hwnd),
        menubar::Item::App => app_menu(hwnd),
        // Windows' own panels, as the taskbar's clock and status icons open them, unless
        // Control Center is on.
        menubar::Item::Sound => sound_menu(hwnd),
        menubar::Item::Wifi => wifi_menu(hwnd),
        menubar::Item::Network
            if with_dock(|d| d.menubar.current().shows_cable()).unwrap_or(false) =>
        {
            ethernet_menu(hwnd);
        }
        menubar::Item::Battery => battery_menu(hwnd),
        menubar::Item::Network => {
            if with_dock(|d| d.menubar.current().control_center()).unwrap_or(false) {
                control_center(item);
            } else {
                shell::press_win_key(b'A');
            }
        }
        menubar::Item::ControlCenter => control_center(item),
        menubar::Item::Spotlight => unsafe {
            let _ = PostMessageW(Some(hwnd), WM_SPOTLIGHT, WPARAM(0), LPARAM(0));
        },
        menubar::Item::Clock => {
            if with_dock(|d| d.settings.has(Feature::NotificationCenter)).unwrap_or(false) {
                notification_center();
            } else {
                shell::press_win_key(b'N');
            }
        }
        menubar::Item::Tray(_) => {}
        menubar::Item::Extra(extra) => extra_menu(hwnd, extra),
        menubar::Item::TrayArrow => {
            with_dock(|d| {
                for bar in d.menubar.all_mut() {
                    bar.toggle_tray();
                }
            });
        }
        menubar::Item::NowPlaying => now_playing_panel(hwnd),
        menubar::Item::Privacy => privacy_menu(hwnd),
        menubar::Item::Language => language_menu(hwnd),
        menubar::Item::Stats => stats_menu(hwnd),
        menubar::Item::Charge(_) => bluetooth_menu(hwnd, item),
    }
}

/// The processor, memory and network in words, as they stood when it opened.
fn stats_menu(hwnd: HWND) {
    let Some(usage) = with_dock(|d| d.menubar.current().usage()).flatten() else {
        return;
    };
    let mut menu = menu::Menu::new();
    menu.title_with("CPU", Some(format!("{}%", usage.cpu)));
    menu.separator();
    menu.title_with("Memory", Some(format!("{}%", usage.memory())));
    let (used, total) = (stats::size_text(usage.used), stats::size_text(usage.total));
    menu.add(0, format!("{used} of {total} in use")).info();
    menu.separator();
    menu.title_with("Network", None);
    menu.add(0, format!("Download: {}", stats::speed_text(usage.down)))
        .info();
    menu.add(0, format!("Upload: {}", stats::speed_text(usage.up)))
        .info();
    menu.separator();
    menu.add(MENU_TASK_MANAGER, "Open Task Manager");
    let opens = |choice| choice == MENU_TASK_MANAGER;
    if menubar_menu(hwnd, menubar::Item::Stats, menu, opens) == MENU_TASK_MANAGER {
        shell::open(w!("taskmgr.exe"));
    }
}

thread_local! {
    static DESKTOP_PRESS: std::cell::RefCell<desktop_click::Press> = Default::default();
}

/// What the input menu still has to do once the app has the front again, a moment after the
/// menu gave it back.
#[derive(Clone, Copy)]
enum HandedBack {
    Emoji,
    Language(HWND, windows::Win32::UI::Input::KeyboardAndMouse::HKL),
}

thread_local! {
    static HANDED_BACK: std::cell::Cell<Option<HandedBack>> = const { std::cell::Cell::new(None) };
}

fn once_back(hwnd: HWND, what: HandedBack) {
    HANDED_BACK.set(Some(what));
    crate::win::start_timer(hwnd, HAND_BACK_TIMER, HAND_BACK_MS);
}

/// The app the user is in. A menu of the bar's takes the front, so where one of them or the
/// Dock still has it, it's the app that had it before.
fn app_in_front(bar: HWND) -> HWND {
    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if front.is_invalid() || front == bar || with_dock(|d| d.hwnd) == Some(front) {
        running::last_front()
    } else {
        front
    }
}

/// Gives `app` the front back once a menu or panel of the bar has closed, so typing carries on
/// there, unless another program has taken it since.
fn give_back(app: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, IsWindowVisible, SetForegroundWindow,
    };
    unsafe {
        let front = GetForegroundWindow();
        if (front.is_invalid() || running::is_own(front))
            && IsWindowVisible(app).as_bool()
            && !IsIconic(app).as_bool()
        {
            let _ = SetForegroundWindow(app);
        }
    }
}

/// The menu of one of the extra items in the bar.
fn extra_menu(hwnd: HWND, extra: Extra) {
    match extra {
        Extra::Focus => focus_menu(hwnd),
        Extra::Bluetooth => bluetooth_menu(hwnd, menubar::Item::Extra(extra)),
        Extra::Display => display_menu(hwnd),
        Extra::Mirroring => mirroring_menu(hwnd),
        Extra::Timer => timer_menu(hwnd),
    }
}

/// Do Not Disturb on or off, as macOS's Focus menu.
fn focus_menu(hwnd: HWND) {
    let mut menu = menu::Menu::new();
    match devices::seen().focus {
        // The switch can't lift what a rule of Windows' holds, so there's none then.
        Some(focus::State::Held) => {
            menu.title("Do Not Disturb");
            menu.add(0, "On, held by a Windows rule").info();
            menu.separator();
        }
        Some(state) => {
            menu.switch("Do Not Disturb", state == focus::State::On, |on| {
                devices::set_focus(on);
                with_dock(|d| d.show_extras());
            });
            menu.separator();
        }
        None => {}
    }
    menu.add(MENU_EXTRA_SETTINGS, "Notification Settings…");
    let item = menubar::Item::Extra(Extra::Focus);
    let opens = |choice| choice == MENU_EXTRA_SETTINGS;
    if menubar_menu(hwnd, item, menu, opens) == MENU_EXTRA_SETTINGS {
        shell::open(w!("ms-settings:notifications"));
    }
}

/// Bluetooth on or off and the paired devices, as macOS's Bluetooth menu. Windows lets no
/// other program connect one, so a device leads to its settings.
fn bluetooth_menu(hwnd: HWND, item: menubar::Item) {
    let bluetooth = devices::seen().bluetooth;
    let mut menu = menu::Menu::new();
    if let Some(on) = bluetooth.on {
        menu.switch("Bluetooth", on, control::set_bluetooth);
    }
    if !bluetooth.devices.is_empty() {
        menu.separator();
        menu.heading("Devices");
        for (i, device) in bluetooth.devices.iter().enumerate() {
            let on = bluetooth.on == Some(true);
            let item = menu.add(MENU_EXTRA_FIRST + i, menu_text(&device.name));
            item.badge(menu::Icon::Device(device.kind))
                .checked(device.connected && on);
            if let Some(percent) = device.battery.filter(|_| on) {
                item.detail(format!("{percent}%"));
            }
        }
    }
    menu.separator();
    menu.add(MENU_EXTRA_SETTINGS, "Bluetooth Settings…");
    if menubar_menu(hwnd, item, menu, |choice| choice != 0) != 0 {
        shell::open(w!("ms-settings:bluetooth"));
    }
    with_dock(|d| d.read_extras());
}

/// The charge, where the power comes from and what's left of it, and the charge of connected
/// Bluetooth devices, as macOS's Battery menu.
fn battery_menu(hwnd: HWND) {
    let Some(power) = status::power() else {
        return;
    };
    let mut menu = menu::Menu::new();
    menu.title_with("Battery", Some(format!("{}%", power.battery.percent)));
    for line in power.lines() {
        menu.add(0, line).info();
    }
    // As last read for the menu bar's own items, while that's asked for.
    let show = with_dock(|d| d.settings.has(Feature::MenuBarDeviceBattery)).unwrap_or(false);
    let bluetooth = devices::seen().bluetooth;
    let charged = bluetooth.charged();
    if show && !charged.is_empty() {
        menu.separator();
        menu.heading("Devices");
        for (device, percent) in charged {
            let item = menu.add(0, menu_text(&device.name));
            item.badge(menu::Icon::Device(device.kind))
                .checked(true)
                .info()
                .detail(format!("{percent}%"));
        }
    }
    menu.separator();
    menu.add(MENU_EXTRA_SETTINGS, "Battery Settings…");
    let opens = |choice| choice == MENU_EXTRA_SETTINGS;
    if menubar_menu(hwnd, menubar::Item::Battery, menu, opens) == MENU_EXTRA_SETTINGS {
        shell::open(w!("ms-settings:powersleep"));
    }
}

/// Each screen's brightness, as macOS's Display menu.
fn display_menu(hwnd: HWND) {
    let mut menu = menu::Menu::new();
    menu.title("Display");
    let screens = control::brightness();
    let several = screens.len() > 1;
    for (index, name, level) in screens {
        if several {
            menu.heading(name);
        }
        menu.brightness_slider(level, move |level| control::set_brightness(index, level));
    }
    menu.separator();
    menu.add(MENU_EXTRA_SETTINGS, "Display Settings…");
    let item = menubar::Item::Extra(Extra::Display);
    let opens = |choice| choice == MENU_EXTRA_SETTINGS;
    if menubar_menu(hwnd, item, menu, opens) == MENU_EXTRA_SETTINGS {
        shell::open(w!("ms-settings:display"));
    }
}

/// The same picture on the screens or one desktop across them, and a wireless display, as
/// macOS's Screen Mirroring menu.
fn mirroring_menu(hwnd: HWND) {
    const DUPLICATE: usize = MENU_EXTRA_FIRST;
    const EXTEND: usize = MENU_EXTRA_FIRST + 1;
    const WIRELESS: usize = MENU_EXTRA_FIRST + 2;
    let mut menu = menu::Menu::new();
    menu.title("Screen Mirroring");
    let duplicating = devices::duplicating();
    // Screens showing the same picture count as one, so duplicating says there are two.
    if duplicating || devices::screens() > 1 {
        menu.add(DUPLICATE, "Duplicate These Displays")
            .checked(duplicating);
        menu.add(EXTEND, "Extend These Displays")
            .checked(!duplicating);
        menu.separator();
    }
    menu.add(WIRELESS, "Connect to a Wireless Display…");
    menu.add(MENU_EXTRA_SETTINGS, "Projection Options…");
    let item = menubar::Item::Extra(Extra::Mirroring);
    let opens = |choice| matches!(choice, WIRELESS | MENU_EXTRA_SETTINGS);
    match menubar_menu(hwnd, item, menu, opens) {
        DUPLICATE if !duplicating => devices::set_duplicating(true),
        EXTEND if duplicating => devices::set_duplicating(false),
        // Windows' own panels.
        WIRELESS => shell::press_win_key(b'K'),
        MENU_EXTRA_SETTINGS => shell::press_win_key(b'P'),
        _ => {}
    }
}

/// Starts, pauses and cancels the timer.
fn timer_menu(hwnd: HWND) {
    const PAUSE: usize = MENU_EXTRA_FIRST;
    const CANCEL: usize = MENU_EXTRA_FIRST + 1;
    const START: usize = MENU_EXTRA_FIRST + 10;
    let now = Instant::now();
    let running = TIMER.get();
    let mut menu = menu::Menu::new();
    menu.title("Timer");
    if running.left(now).is_some() {
        menu.add(PAUSE, if running.paused() { "Resume" } else { "Pause" });
        menu.add(CANCEL, "Cancel Timer");
        menu.separator();
    }
    for (i, (_, name)) in timer::LENGTHS.iter().enumerate() {
        menu.add(START + i, *name);
    }
    let item = menubar::Item::Extra(Extra::Timer);
    let choice = menubar_menu(hwnd, item, menu, |_| false);
    let now = Instant::now();
    match choice {
        PAUSE => TIMER.set(TIMER.get().toggle(now)),
        CANCEL => TIMER.set(timer::Timer::Idle),
        choice => {
            let Some(&(minutes, _)) = choice
                .checked_sub(START)
                .and_then(|i| timer::LENGTHS.get(i))
            else {
                return;
            };
            let length = std::time::Duration::from_secs(60 * minutes);
            TIMER.set(timer::Timer::start(length, now));
        }
    }
    with_dock(|d| d.show_extras());
    crate::win::start_timer(hwnd, COUNTDOWN_TIMER, COUNTDOWN_MS);
}

/// Keeps the time left up to date, and says when it has run out.
fn count_down(hwnd: HWND) {
    let timer = TIMER.get();
    if timer.done(Instant::now()) {
        // The sound comes on time, once.
        if !TIMER_RUNG.replace(true) {
            ring();
            // Before the alert, which may have to wait for another to be answered.
            with_dock(|d| d.buddy_react(buddy::Event::TimerEnd));
        }
        // Only one alert shows at a time: with another waiting for an answer, this one stays
        // due and is tried again at the next tick.
        if alert::is_open() {
            return;
        }
        // A menu or Control Center would be left on screen behind the alert: it goes first,
        // and the alert comes at the next tick.
        if menu::put_away() || control::put_away() {
            return;
        }
        TIMER.set(timer::Timer::Idle);
        TIMER_RUNG.set(false);
        crate::win::stop_timer(hwnd, COUNTDOWN_TIMER);
        with_dock(|d| d.show_extras());
        time_is_up();
        return;
    }
    // A timer started or stopped meanwhile rings afresh.
    TIMER_RUNG.set(false);
    if !matches!(timer, timer::Timer::Running { .. }) {
        crate::win::stop_timer(hwnd, COUNTDOWN_TIMER);
    }
    with_dock(|d| d.show_extras());
}

fn ring() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
    unsafe {
        let _ = PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_ASYNC);
    }
}

thread_local! {
    /// The finished timer has made its sound and waits to show its alert.
    static TIMER_RUNG: Cell<bool> = const { Cell::new(false) };
}

/// Shows the timer's alert, unless a game or video fills the screen: the alert would take the
/// keyboard from it.
fn time_is_up() {
    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if running::is_fullscreen(front) {
        return;
    }
    let side = (64.0 * crate::shell::primary_scale()).round();
    let icon = tiny_skia::Pixmap::new(side as u32, side as u32).map(|mut picture| {
        let half = side / 2.0;
        glyphs::timer(&mut picture, half, half, side / 16.0, theme::ink(235));
        picture
    });
    alert::ask(alert::Alert {
        title: "Timer".to_owned(),
        message: Box::new(|_| "Time's up.".to_owned()),
        confirm: "OK",
        cancel: None,
        other: None,
        countdown: None,
        icon,
    });
}

thread_local! {
    static TIMER: std::cell::Cell<timer::Timer> = Default::default();
}

/// The keyboard languages the user has added, the one in use ticked; choosing one switches
/// the app in front to it, as macOS's input menu does. Under them, the emoji panel and the
/// on-screen keyboard, macOS's Emoji & Symbols and Keyboard Viewer.
fn language_menu(hwnd: HWND) {
    // The app that types.
    let front = app_in_front(hwnd);
    let current = language::of(front);
    let layouts = language::installed();
    let mut menu = menu::Menu::new();
    for (i, &layout) in layouts.iter().enumerate() {
        menu.add(MENU_LANGUAGE_FIRST + i, language::name(layout))
            .checked(layout == current);
    }
    menu.separator();
    menu.add(MENU_EMOJI, "Show Emoji & Symbols");
    menu.add(MENU_KEYBOARD_VIEWER, "Show Keyboard Viewer");
    menu.separator();
    menu.add(MENU_LANGUAGE_SETTINGS, "Language & Region Settings…");
    let opens = |choice| choice == MENU_LANGUAGE_SETTINGS;
    match menubar_menu(hwnd, menubar::Item::Language, menu, opens) {
        MENU_LANGUAGE_SETTINGS => shell::open(w!("ms-settings:regionlanguage")),
        MENU_KEYBOARD_VIEWER => shell::open(w!("osk.exe")),
        MENU_EMOJI => once_back(hwnd, HandedBack::Emoji),
        choice if choice >= MENU_LANGUAGE_FIRST => {
            if let Some(&layout) = layouts.get(choice - MENU_LANGUAGE_FIRST) {
                once_back(hwnd, HandedBack::Language(front, layout));
            }
        }
        _ => {}
    }
}

/// Opens Control Center, with the menu bar `item` that was clicked lit.
fn control_center(item: menubar::Item) {
    win::take_pressed_outside();
    let Some((anchor, info)) = with_dock(|d| {
        d.menubar.current_mut().set_open(Some(item));
        let info = control::Info {
            network: d.status.read().network,
            wifi_name: d.status.wifi_name(),
            controls: d.settings.controls,
        };
        (d.menubar.current().menu_point_right(item), info)
    }) else {
        return;
    };
    let app = with_dock(|d| d.menubar.current().hwnd).map(app_in_front);
    // Runs its own message loop, so nothing may be borrowed meanwhile.
    let (left, controls) = control::show(anchor, info);
    // Edit Controls may have changed what it shows.
    let changed = with_dock(|d| {
        (d.settings.controls != controls).then(|| {
            d.settings.controls = controls;
            d.settings
        })
    })
    .flatten();
    if let Some(settings) = changed {
        settings.save();
    }
    let screenshot = left == control::Left::Screenshot;
    with_dock(|d| {
        for bar in d.menubar.all_mut() {
            bar.set_open(None);
            // No leftover hover highlight in the screenshot.
            if screenshot {
                bar.set_hovered(None);
            }
        }
        let status = d.status.read();
        for bar in d.menubar.all_mut() {
            bar.set_status(status);
        }
        // Do Not Disturb may have been switched in the panel.
        d.show_extras();
        d.keep_bar_stepping();
    });
    if !pass_press_to_bar(item)
        && left == control::Left::Closed
        && let Some(app) = app
    {
        give_back(app);
    }
    if screenshot {
        // Waits until the closed panel and the unlit menu bar are what's on screen.
        unsafe {
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
        screenshot::take(screenshot::Kind::Toolbar, false);
    }
}

/// Notification Center, hanging below the clock at the right of the screen.
fn notification_center() {
    win::take_pressed_outside();
    let Some(anchor) = with_dock(|d| {
        d.menubar.current_mut().set_open(Some(menubar::Item::Clock));
        d.menubar.current().menu_point_right(menubar::Item::Clock)
    }) else {
        return;
    };
    // Runs its own message loop, so nothing may be borrowed meanwhile.
    let Some(options) = with_dock(|d| notifications::Options {
        hour24: d.settings.has(Feature::Clock24Hour),
        order: d.settings.widgets,
    }) else {
        return;
    };
    let app = with_dock(|d| d.menubar.current().hwnd).map(app_in_front);
    let (opened, widgets) = notifications::show(anchor, options);
    // Edit Widgets may have changed what it shows.
    let changed = with_dock(|d| {
        (d.settings.widgets != widgets).then(|| {
            d.settings.widgets = widgets;
            d.settings
        })
    })
    .flatten();
    if let Some(settings) = changed {
        settings.save();
    }
    with_dock(|d| {
        for bar in d.menubar.all_mut() {
            bar.set_open(None);
        }
        d.keep_bar_stepping();
    });
    if !pass_press_to_bar(menubar::Item::Clock)
        && !opened
        && let Some(app) = app
    {
        give_back(app);
    }
}

/// The panel with what's playing, hanging under its item in the menu bar.
fn now_playing_panel(hwnd: HWND) {
    let item = menubar::Item::NowPlaying;
    win::take_pressed_outside();
    let Some((left, right)) = with_dock(|d| {
        let bar = d.menubar.current_mut();
        bar.set_open(Some(item));
        (bar.menu_point(item), bar.menu_point_right(item))
    }) else {
        return;
    };
    let app = app_in_front(hwnd);
    // Runs its own message loop, so nothing may be borrowed meanwhile.
    player::show(POINT {
        x: (left.x + right.x) / 2,
        y: left.y,
    });
    with_dock(|d| {
        for bar in d.menubar.all_mut() {
            bar.set_open(None);
        }
        d.keep_bar_stepping();
    });
    if !pass_press_to_bar(item) {
        give_back(app);
    }
}

/// Which apps are using the microphone and camera, and their privacy settings.
fn privacy_menu(hwnd: HWND) {
    let Some(in_use) = with_dock(|d| d.menubar.main().privacy().clone()) else {
        return;
    };
    let mut menu = menu::Menu::new();
    for (device, apps) in [
        ("Microphone", &in_use.microphone),
        ("Camera", &in_use.camera),
    ] {
        if !apps.is_empty() {
            menu.add(0, menu_text(&format!("{device}: {}", apps.join(", "))))
                .enabled(false);
        }
    }
    menu.separator();
    menu.add(MENU_MIC_SETTINGS, "Microphone Privacy Settings");
    menu.add(MENU_CAMERA_SETTINGS, "Camera Privacy Settings");
    let opens = |choice| matches!(choice, MENU_MIC_SETTINGS | MENU_CAMERA_SETTINGS);
    match menubar_menu(hwnd, menubar::Item::Privacy, menu, opens) {
        MENU_MIC_SETTINGS => shell::open(w!("ms-settings:privacy-microphone")),
        MENU_CAMERA_SETTINGS => shell::open(w!("ms-settings:privacy-webcam")),
        _ => {}
    }
}

/// Opens a menu under menu bar item `item`, highlighting the item meanwhile, and returns the
/// chosen id. The dock isn't borrowed while the menu is open, so it keeps animating.
fn menubar_menu(
    hwnd: HWND,
    item: menubar::Item,
    menu: menu::Menu,
    opens: impl Fn(usize) -> bool,
) -> usize {
    win::take_pressed_outside();
    let Some(at) = with_dock(|d| {
        d.menubar.current_mut().set_open(Some(item));
        d.menubar.current().menu_point(item)
    }) else {
        return 0;
    };
    let app = app_in_front(hwnd);
    let choice = menu::show(
        hwnd,
        &menu,
        menu::Anchor {
            point: at,
            align: menu::Align::Left,
            edge: menu::Edge::Top,
        },
    );
    with_dock(|d| {
        for bar in d.menubar.all_mut() {
            bar.set_open(None);
        }
        // A bar shown only for its menu slides away again.
        d.keep_bar_stepping();
    });
    // Where the press that closed it opens the next menu, that one gives the front back.
    if !pass_press_to_bar(item) && !opens(choice) {
        give_back(app);
    }
    choice
}

/// Whether clicking `item` opens Control Center, while that's on.
fn opens_control_center(item: menubar::Item, cable: bool) -> bool {
    use menubar::Item::{ControlCenter, Network};
    match item {
        ControlCenter => true,
        Network => !cable,
        _ => false,
    }
}

/// Wi-Fi on or off and the networks to join, as macOS's Wi-Fi menu.
fn wifi_menu(hwnd: HWND) {
    let Some((wlan, adapter)) = with_dock(|d| d.status.wlan())
        .flatten()
        .and_then(|wlan| Some((wlan, network::adapter(wlan)?)))
    else {
        return;
    };
    // Connected means on, whatever the radio's own service says.
    let on = adapter.connected || control::wifi_on().unwrap_or(false);
    let mut menu = menu::Menu::new();
    menu.switch("Wi-Fi", on, control::set_wifi);
    // The networks clicking a row joins, by the row's id: a saved profile, or none.
    let mut joins: Vec<Option<String>> = Vec::new();
    let mut joined_already = None;
    let mut hidden = false;
    if on {
        let mut row = |menu: &mut menu::Menu, name: &str, bars, secured, connected, join| {
            let item = menu
                .add(MENU_NETWORK_FIRST + joins.len(), menu_text(name))
                .badge(menu::Icon::Wifi(bars))
                .checked(connected);
            if secured {
                item.lock();
            }
            if connected {
                joined_already = Some(MENU_NETWORK_FIRST + joins.len());
            }
            joins.push(join);
        };
        match network::nearby(wlan, adapter.id) {
            network::Nearby::Listed(list) => {
                let (known, others): (Vec<_>, Vec<_>) =
                    list.into_iter().partition(|s| s.profile.is_some());
                let mut list = |menu: &mut menu::Menu, stations: Vec<network::Station>| {
                    for s in stations {
                        let bars = menubar::wifi_bars(s.signal);
                        row(menu, &s.name, bars, s.secured, s.connected, s.profile);
                    }
                };
                if !known.is_empty() {
                    menu.separator();
                    menu.heading("Known Networks");
                    list(&mut menu, known);
                }
                menu.separator();
                // Folded away until asked for, and then left as it was while Limani runs.
                static OTHERS_SHOWN: std::sync::atomic::AtomicBool =
                    std::sync::atomic::AtomicBool::new(false);
                use std::sync::atomic::Ordering::Relaxed;
                let shown = OTHERS_SHOWN.load(Relaxed);
                menu.fold("Other Networks", shown, |shown| {
                    OTHERS_SHOWN.store(shown, Relaxed);
                });
                list(&mut menu, others);
                menu.add(MENU_NETWORK_OTHER, "Other…");
            }
            network::Nearby::Saved(saved, location_off) => {
                hidden = location_off;
                if !saved.is_empty() {
                    menu.separator();
                    menu.heading("Known Networks");
                    for s in saved {
                        // Only the one in use has a strength Windows tells: the rest show none.
                        let bars = if s.connected {
                            menubar::wifi_bars(s.signal)
                        } else {
                            0
                        };
                        row(&mut menu, &s.name, bars, s.secured, s.connected, s.profile);
                    }
                }
                menu.separator();
                // Only Windows' own list can name the networks around without Location.
                menu.add(MENU_NETWORK_OTHER, "Other Networks…");
                if location_off {
                    menu.heading("Turn on Location to list them here");
                    menu.add(MENU_LOCATION_SETTINGS, "Location Settings…");
                }
            }
        }
        network::scan(wlan, adapter.id);
    }
    menu.separator();
    menu.add(MENU_NETWORK_SETTINGS, "Wi-Fi Settings…");
    // Windows' own pages, and its asking for a new network's password, keep the keyboard.
    let opens = |choice: usize| match choice {
        MENU_NETWORK_SETTINGS | MENU_NETWORK_OTHER | MENU_LOCATION_SETTINGS => true,
        _ => choice
            .checked_sub(MENU_NETWORK_FIRST)
            .and_then(|i| joins.get(i))
            .is_some_and(Option::is_none),
    };
    match menubar_menu(hwnd, menubar::Item::Wifi, menu, opens) {
        MENU_NETWORK_SETTINGS => shell::open(w!("ms-settings:network-wifi")),
        MENU_NETWORK_OTHER => shell::open(w!("ms-availablenetworks:")),
        MENU_LOCATION_SETTINGS if hidden => shell::open(w!("ms-settings:privacy-location")),
        // Joining the network in use again would drop it first.
        choice if Some(choice) == joined_already => {}
        choice if choice >= MENU_NETWORK_FIRST => {
            // A new network may want a password, which is Windows' to ask for.
            let joined = joins
                .get(choice - MENU_NETWORK_FIRST)
                .and_then(Option::as_deref)
                .is_some_and(|profile| network::connect(wlan, adapter.id, profile));
            if !joined {
                shell::open(w!("ms-availablenetworks:"));
            }
        }
        _ => {}
    }
}

/// The wired connection and its address, as the Ethernet menu on macOS.
fn ethernet_menu(hwnd: HWND) {
    let wired = network::wired();
    let mut menu = menu::Menu::new();
    let speed = wired.as_ref().and_then(|w| w.speed);
    menu.title_with("Ethernet", speed.map(network::speed_text));
    let state = if wired.is_some() {
        "Connected"
    } else {
        "Not Connected"
    };
    menu.add(0, state)
        .badge(menu::Icon::Globe)
        .checked(wired.is_some())
        .info();
    if let Some(wired) = &wired {
        menu.separator();
        menu.heading("Information");
        if let Some(address) = wired.ipv4 {
            menu.add(0, format!("IPv4: {address}"))
                .badge(menu::Icon::Address)
                .checked(true)
                .info();
        }
        if wired.preferred {
            menu.add(0, "Preferred connection")
                .badge(menu::Icon::Trophy)
                .checked(true)
                .info();
        }
    }
    menu.separator();
    menu.add(MENU_NETWORK_SETTINGS, "Network Settings…");
    let opens = |choice| choice == MENU_NETWORK_SETTINGS;
    if menubar_menu(hwnd, menubar::Item::Network, menu, opens) == MENU_NETWORK_SETTINGS {
        shell::open(w!("ms-settings:network-ethernet"));
    }
}

/// The volume and which speakers sound plays on, as macOS's Sound menu.
fn sound_menu(hwnd: HWND) {
    let mut menu = menu::Menu::new();
    menu.title("Sound");
    if let Some(speaker) = status::speaker() {
        let level = status::volume_of(&speaker)
            .filter(|v| !v.muted)
            .map_or(0.0, |v| v.level);
        // The menu bar's speaker follows, as on macOS.
        menu.slider(level, move |level| {
            status::set_level(&speaker, level);
            let volume = status::volume_of(&speaker);
            with_dock(|d| {
                for bar in d.menubar.all_mut() {
                    bar.set_volume(volume);
                }
            });
        });
    }
    let outputs = sound::outputs();
    if !outputs.is_empty() {
        menu.separator();
        menu.heading("Output");
        for (i, output) in outputs.iter().enumerate() {
            let icon = match output.kind {
                sound::Kind::Speakers => menu::Icon::Speaker,
                sound::Kind::Headphones => menu::Icon::Headphones,
                sound::Kind::Display => menu::Icon::Computer,
            };
            menu.add(MENU_OUTPUT_FIRST + i, menu_text(&output.name))
                .badge(icon)
                .checked(output.current);
        }
    }
    menu.separator();
    // Windows can take headphones for speakers, and only the user knows better.
    let told = outputs
        .iter()
        .find(|output| output.current)
        .and_then(|output| Some((output, output.told?)));
    if let Some((_, marked)) = told {
        menu.add(MENU_HEADPHONES, "These Are Headphones")
            .checked(marked);
    }
    menu.add(MENU_SOUND_SETTINGS, "Sound Settings…");
    let opens = |choice| choice == MENU_SOUND_SETTINGS;
    match menubar_menu(hwnd, menubar::Item::Sound, menu, opens) {
        MENU_SOUND_SETTINGS => shell::open(w!("ms-settings:sound")),
        MENU_HEADPHONES => {
            if let Some((output, marked)) = told {
                sound::mark_headphones(output, !marked);
            }
        }
        choice if choice >= MENU_OUTPUT_FIRST => {
            if let Some(output) = outputs.get(choice - MENU_OUTPUT_FIRST) {
                // Where Windows won't have it, its own page can still do it.
                if !sound::set_default(output) {
                    shell::open(w!("ms-settings:sound"));
                }
            }
        }
        _ => {}
    }
    // The volume, and whether it's headphones now.
    with_dock(|d| {
        let status = d.status.read();
        for bar in d.menubar.all_mut() {
            bar.set_status(status);
        }
    });
}

/// A press that closed the menu or panel of menu bar `from` lands on the bar again, so
/// clicking another item opens it straight away, as on macOS, instead of only closing the
/// first. A press on `from` itself only closed it. Returns whether what it was passed on to
/// takes the keyboard from here.
fn pass_press_to_bar(from: menubar::Item) -> bool {
    use windows::Win32::System::SystemServices::MK_LBUTTON;
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    let Some(at) = win::take_pressed_outside() else {
        return false;
    };
    // The press may have landed on another screen's bar than the one that opened the panel.
    let under = with_dock(|d| {
        let bars = d.menubar.all().map(|bar| bar.hwnd).collect::<Vec<_>>();
        bars.into_iter().find(|&bar| {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(bar, &mut rect) }.is_ok()
                && at.x >= rect.left
                && at.x < rect.right
                && at.y >= rect.top
                && at.y < rect.bottom
        })
    });
    let Some(bar) = under.flatten() else {
        return false;
    };
    let mut rect = RECT::default();
    unsafe {
        if !IsWindowVisible(bar).as_bool() || GetWindowRect(bar, &mut rect).is_err() {
            return false;
        }
    }
    if at.x < rect.left || at.x >= rect.right || at.y < rect.top || at.y >= rect.bottom {
        return false;
    }
    let (x, y) = (at.x - rect.left, at.y - rect.top);
    let Some(item) = with_dock(|d| d.menubar.at(bar)?.hit(x)).flatten() else {
        return false;
    };
    // Some of the status icons and the Control Center item open the same panel.
    let same = item == from
        || with_dock(|d| {
            let cable = d.menubar.main().shows_cable();
            d.menubar.main().control_center()
                && opens_control_center(item, cable)
                && opens_control_center(from, cable)
        })
        .unwrap_or(false);
    if !same {
        let lparam = ((y & 0xFFFF) << 16 | (x & 0xFFFF)) as isize;
        unsafe {
            let _ = PostMessageW(
                Some(bar),
                WM_LBUTTONDOWN,
                WPARAM(MK_LBUTTON.0 as usize),
                LPARAM(lparam),
            );
        }
    }
    // The tray arrow opens no menu of the bar's to give the keyboard back.
    !same && item != menubar::Item::TrayArrow
}

fn system_menu(hwnd: HWND) {
    use menu::Icon;
    let mut menu = menu::Menu::new();
    // The app in front as the menu opens is the one Force Quit names.
    let front = with_dock(|d| {
        let index = d.front?;
        let app = d.front_app()?;
        // A group's picture isn't the picture of the one app in it, which gets its own.
        let icon = if d.apps[index].members.is_empty() {
            d.icons
                .get(index)
                .and_then(|icon| icon.large.clone().or_else(|| icon.small.clone()))
        } else {
            let size = (64.0 * d.scale) as u32;
            member_icon(app, size, d.settings.has(Feature::CustomIcons))
        };
        Some((app.name.clone(), icon, d.front_windows()))
    })
    .flatten();
    let items: [(usize, &str, Icon); 13] = [
        (MENU_ABOUT, "About This PC", Icon::Computer),
        (0, "", Icon::Computer),
        (MENU_SETTINGS, "System Settings…", Icon::Gear),
        (MENU_STORE, "Microsoft Store", Icon::Store),
        (MENU_LIMANI_SETTINGS, "Limani Settings…", Icon::Limani),
        (MENU_TASK_MANAGER, "Task Manager…", Icon::Activity),
        (0, "", Icon::Computer),
        (MENU_SLEEP, "Sleep", Icon::Moon),
        (MENU_RESTART, "Restart…", Icon::Restart),
        (MENU_SHUT_DOWN, "Shut Down…", Icon::Power),
        (0, "", Icon::Computer),
        (MENU_LOCK, "Lock Screen", Icon::Lock),
        (MENU_LOG_OUT, "Log Out…", Icon::Person),
    ];
    let recent = with_dock(|d| d.settings.recent_count > 0).unwrap_or(false);
    let force_quit = with_dock(|d| d.settings.has(Feature::ForceQuitWindow)).unwrap_or(false);
    let (mut recent_menu, recent_apps, recent_documents) = if recent {
        recent_items_menu()
    } else {
        (menu::Menu::new(), Vec::new(), Vec::new())
    };
    let user = user_name();
    for (id, name, icon) in items {
        if id == 0 {
            menu.separator();
        } else {
            // As macOS names whose session it would end.
            let name = match &user {
                Some(user) if id == MENU_LOG_OUT => format!("Log Out {}…", menu_text(user)),
                _ => name.to_owned(),
            };
            let item = menu.add(id, name);
            let keys = match id {
                MENU_SETTINGS => Some("Win+I"),
                MENU_TASK_MANAGER => Some("Ctrl+Shift+Esc"),
                MENU_LOCK => Some("Win+L"),
                _ => None,
            };
            if let Some(keys) = keys {
                item.shortcut(keys);
            }
            item.icon(icon);
        }
        // As on macOS, Recent Items and Force Quit have groups of their own after the
        // settings.
        if id == MENU_TASK_MANAGER && recent {
            menu.separator();
            let item = menu.submenu("Recent Items", std::mem::take(&mut recent_menu));
            item.icon(Icon::Clock);
        }
        if id == MENU_TASK_MANAGER && force_quit {
            menu.separator();
            let text = front.as_ref().map_or_else(
                || "Force Quit…".to_owned(),
                |(name, ..)| format!("Force Quit {}", menu_text(name)),
            );
            let item = menu.add(MENU_FORCE_QUIT, text);
            // The keys open the list, not the question about the app in front.
            if front.is_none() {
                item.shortcut("Ctrl+Alt+Esc");
            }
            item.icon(Icon::ForceQuit);
        }
    }
    // Clearing the list opens nothing; everything else here shows something of its own.
    let opens = |choice| !matches!(choice, 0 | MENU_RECENT_CLEAR);
    let choice = menubar_menu(hwnd, menubar::Item::System, menu, opens);
    if let Some(app) = choice
        .checked_sub(MENU_RECENT_APP)
        .and_then(|i| recent_apps.get(i).filter(|_| i < recent::MAX))
    {
        apps::App::from_kept(app).launch();
        return;
    }
    if let Some(file) = choice
        .checked_sub(MENU_RECENT_DOCUMENT)
        .and_then(|i| recent_documents.get(i).filter(|_| i < recent::MAX))
    {
        shell::open_path(&file);
        return;
    }
    match choice {
        MENU_RECENT_CLEAR => {
            with_dock(|d| d.recent_items.clear());
        }
        MENU_FORCE_QUIT => match front {
            Some((name, icon, windows)) => forcequit::ask_and_quit(&name, icon, &windows),
            None => open_force_quit(),
        },
        MENU_ABOUT => about::show(),
        MENU_SETTINGS => shell::open(w!("ms-settings:")),
        MENU_STORE => shell::open(w!("ms-windows-store://home")),
        MENU_LIMANI_SETTINGS => open_settings(),
        MENU_TASK_MANAGER => shell::open(w!("taskmgr.exe")),
        MENU_SLEEP => shell::sleep(),
        MENU_RESTART => {
            if power_alert(
                "Are you sure you want to restart your computer now?",
                "Restart",
                |left| match left {
                    Some(s) => format!(
                        "If you do nothing, the computer will restart automatically in {s} seconds."
                    ),
                    None => "Unsaved work in open apps may be lost.".to_owned(),
                },
            ) {
                shell::run_hidden(w!("shutdown.exe"), w!("/r /t 0"));
            }
        }
        MENU_SHUT_DOWN => {
            if power_alert(
                "Are you sure you want to shut down your computer now?",
                "Shut Down",
                |left| match left {
                    Some(s) => format!(
                        "If you do nothing, the computer will shut down automatically in {s} seconds."
                    ),
                    None => "Unsaved work in open apps may be lost.".to_owned(),
                },
            ) {
                shell::run_hidden(w!("shutdown.exe"), w!("/s /t 0"));
            }
        }
        MENU_LOCK => shell::lock(),
        MENU_LOG_OUT => {
            if power_alert(
                "Are you sure you want to quit all apps and log out now?",
                "Log Out",
                |left| match left {
                    Some(s) => {
                        format!(
                            "If you do nothing, you will be logged out automatically in {s} seconds."
                        )
                    }
                    None => "Unsaved work in open apps may be lost.".to_owned(),
                },
            ) {
                shell::log_out();
            }
        }
        _ => {}
    }
}

/// Asks before restarting, shutting down or logging out, the way macOS does;
/// left unanswered, it goes ahead by itself after a minute.
fn power_alert(title: &str, confirm: &'static str, message: fn(Option<u32>) -> String) -> bool {
    alert::ask(alert::Alert {
        title: title.to_owned(),
        message: Box::new(message),
        confirm,
        cancel: Some("Cancel"),
        other: None,
        countdown: Some(60),
        icon: None,
    })
}

/// The user's full name, or the account's where there's none.
fn user_name() -> Option<String> {
    use windows::Win32::NetworkManagement::NetManagement::{
        NetApiBufferFree, NetUserGetInfo, USER_INFO_10,
    };
    let account = std::env::var("USERNAME").ok().filter(|n| !n.is_empty())?;
    let wide = windows::core::HSTRING::from(account.as_str());
    let mut buffer = std::ptr::null_mut::<u8>();
    let full = unsafe {
        let found = NetUserGetInfo(None, &wide, 10, &mut buffer) == 0 && !buffer.is_null();
        let full = found
            .then(|| (*buffer.cast::<USER_INFO_10>()).usri10_full_name)
            .filter(|name| !name.is_null())
            .and_then(|name| name.to_string().ok());
        if !buffer.is_null() {
            NetApiBufferFree(Some(buffer.cast()));
        }
        full
    };
    full.map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .or(Some(account))
}

/// How to open `app` again from Recent Items: its kept target, or else its program or app ID.
/// Limani itself is left out.
fn recent_entry(app: &apps::App) -> Option<dock_list::Kept> {
    if app.kind != apps::Kind::App {
        return None;
    }
    let own = std::env::current_exe()
        .ok()
        .map(|path| path.to_string_lossy().to_lowercase());
    if app.exe.is_some() && app.exe == own {
        return None;
    }
    let target = match &app.target {
        apps::Target::Parsing(target) if !target.is_empty() => target.clone(),
        _ => match (&app.exe, &app.aumid) {
            (Some(exe), _) => exe.clone(),
            (None, Some(aumid)) => format!(r"shell:AppsFolder\{aumid}"),
            (None, None) => return None,
        },
    };
    Some(dock_list::Kept {
        name: app.name.clone(),
        target,
        aumid: app.aumid.clone(),
        exe: app.exe.clone(),
    })
}

/// The system menu's Recent Items: apps opened lately, then documents, then Clear Menu.
fn recent_items_menu() -> (menu::Menu, Vec<dock_list::Kept>, Vec<std::path::PathBuf>) {
    let (mut apps, mut documents) =
        with_dock(|d| (d.recent_items.apps.clone(), d.recent_items.documents()))
            .unwrap_or_default();
    // As many as asked for, but no more than the two lists have room for on the screen: the
    // menu doesn't scroll.
    let count = with_dock(|d| usize::from(d.settings.recent_count)).unwrap_or(10);
    let height = shell::primary_screen().work;
    let scale = crate::shell::primary_scale();
    let fits = (((height.bottom - height.top) as f32 / scale - 100.0) / 44.0) as usize;
    let count = count.min(fits.max(5));
    apps.truncate(count);
    documents.truncate(count);
    let mut menu = menu::Menu::new();
    menu.add(0, "Applications").enabled(false);
    for (i, app) in apps.iter().enumerate() {
        menu.add(MENU_RECENT_APP + i, menu_text(&app.name));
    }
    menu.separator();
    menu.add(0, "Documents").enabled(false);
    for (i, file) in documents.iter().enumerate() {
        menu.add(
            MENU_RECENT_DOCUMENT + i,
            menu_text(&recent::document_name(file)),
        );
    }
    menu.separator();
    menu.add(MENU_RECENT_CLEAR, "Clear Menu")
        .enabled(!apps.is_empty() || !documents.is_empty());
    (menu, apps, documents)
}

/// Does what a macOS shortcut from the keyboard hook asks.
fn run_shortcut(shortcut: hotkeys::Shortcut, ctrl: bool) {
    use hotkeys::Shortcut;
    match shortcut {
        Shortcut::NextWindow => cycle_windows(false),
        Shortcut::PreviousWindow => cycle_windows(true),
        Shortcut::ForceQuit => open_force_quit(),
        Shortcut::Hide => hide_front_app(),
        Shortcut::HideOthers => hide_others(),
        // Each shows its own windows and loop, so nothing is borrowed here.
        Shortcut::ScreenshotScreen => screenshot::take(screenshot::Kind::Screen, ctrl),
        Shortcut::ScreenshotArea => screenshot::take(screenshot::Kind::Area, ctrl),
        Shortcut::ScreenshotToolbar => screenshot::take(screenshot::Kind::Toolbar, ctrl),
        Shortcut::QuickLook => quicklook::toggle(),
        Shortcut::Settings => open_settings(),
    }
}

/// Hides `windows`, as Hide does on macOS: Windows has no hiding, so they're minimized, and
/// noted so Show All can bring them back.
fn hide_windows(windows: Vec<HWND>) {
    let windows: Vec<HWND> = windows
        .into_iter()
        .filter(|&w| !running::is_minimized(w))
        .collect();
    with_dock(|d| {
        d.hidden.retain(|w| !windows.contains(w));
        d.hidden.extend(&windows);
    });
    windows.into_iter().for_each(running::minimize);
}

/// Hides the app in front (Cmd+H).
fn hide_front_app() {
    let windows = with_dock(|d| d.front_windows()).unwrap_or_default();
    hide_windows(windows);
}

/// Hides every app but the one in front (Cmd+Option+H). With the desktop in front, every
/// app hides.
fn hide_others() {
    let windows = with_dock(|d| {
        let front = d.front_app().cloned();
        running::taskbar_windows(false)
            .into_iter()
            .filter(|w| !running::is_own(w.hwnd))
            .filter(|w| front.as_ref().is_none_or(|app| !app.owns(w)))
            .map(|w| w.hwnd)
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    hide_windows(windows);
}

/// Brings back every window Hide and Hide Others put away that's still minimized, behind
/// the app in front, as Show All does on macOS.
fn show_all() {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SW_SHOWNOACTIVATE, ShowWindowAsync};
    let hidden = with_dock(|d| std::mem::take(&mut d.hidden)).unwrap_or_default();
    for window in hidden {
        unsafe {
            if IsWindow(Some(window)).as_bool() && running::is_minimized(window) {
                let _ = ShowWindowAsync(window, SW_SHOWNOACTIVATE);
            }
        }
    }
}

/// Opens the Force Quit window, listing the running apps as the app switcher does.
fn open_force_quit() {
    // Shows its own window and loop, so nothing may be borrowed.
    forcequit::show(|| with_dock(|d| d.switcher_entries()).unwrap_or_default());
}

/// Brings the front app's next window forward, as Cmd+` does on macOS: the one furthest back
/// comes to the front, so pressing again goes through them all in turn. Backwards, the front
/// window goes to the back and the one behind it comes forward. Minimized windows stay put.
fn cycle_windows(backwards: bool) {
    let Some(windows) = with_dock(|d| {
        let app = d.front_app()?.clone();
        Some(
            running::taskbar_windows(false)
                .into_iter()
                .filter(|w| app.owns(w) && !running::is_minimized(w.hwnd))
                .map(|w| w.hwnd)
                .collect::<Vec<_>>(),
        )
    })
    .flatten() else {
        return;
    };
    let [front, behind, ..] = windows[..] else {
        return;
    };
    if backwards {
        running::activate(behind);
        unsafe {
            let _ = SetWindowPos(
                front,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    } else if let Some(&last) = windows.last() {
        running::activate(last);
    }
}

/// The front app's menu: hide or quit it.
fn app_menu(hwnd: HWND) {
    let Some((name, windows)) =
        with_dock(|d| Some((d.front_app()?.name.clone(), d.front_windows()))).flatten()
    else {
        return;
    };
    let can_show_all = with_dock(|d| {
        d.hidden.iter().any(|&w| {
            unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(w)) }.as_bool()
                && running::is_minimized(w)
        })
    })
    .unwrap_or(false);
    let mut menu = menu::Menu::new();
    menu.add(MENU_HIDE_APP, format!("Hide {name}"));
    menu.add(MENU_HIDE_OTHERS, "Hide Others");
    menu.add(MENU_SHOW_ALL, "Show All").enabled(can_show_all);
    menu.separator();
    menu.add(MENU_QUIT_APP, format!("Quit {name}"));
    match menubar_menu(hwnd, menubar::Item::App, menu, |_| false) {
        MENU_HIDE_APP => hide_windows(windows),
        MENU_HIDE_OTHERS => hide_others(),
        MENU_SHOW_ALL => show_all(),
        MENU_QUIT_APP => {
            for window in windows {
                running::close(window);
            }
        }
        _ => {}
    }
}

/// A window the pointer passes through to the Dock's windows below it.
unsafe extern "system" fn see_through_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{HTTRANSPARENT, WM_NCHITTEST};
    if message == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A window that only shows what's drawn onto it.
unsafe extern "system" fn plain_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letting_go_over_another_icon_clicks_nothing() {
        assert!(!release_ignored(Some(2), None, Some(2)));
        assert!(release_ignored(Some(2), None, Some(3)));
        assert!(release_ignored(Some(2), None, None));
        // No press: the click shut icon 1's stack.
        assert!(release_ignored(None, Some(1), Some(1)));
        assert!(!release_ignored(None, Some(1), Some(4)));
    }
    use std::time::Duration;

    #[test]
    fn what_is_kept_by_place_follows_its_app_when_the_dock_changes() {
        let keys =
            |names: &[&str]| -> Vec<String> { names.iter().map(|s| s.to_string()).collect() };
        let old = keys(&["a", "b", "c"]);
        // b is the front app (1). An app is added at the front, and c goes.
        let carried = carry_by_key(&old, &keys(&["x", "a", "b"]), vec![0, 1, 0], || 9);
        assert_eq!(carried, [9, 0, 1]);
        // Reordered: b moves to the end.
        let carried = carry_by_key(&old, &keys(&["a", "c", "b"]), vec![0, 1, 0], || 9);
        assert_eq!(carried, [0, 0, 1]);
        // Emptied, and from nothing.
        assert!(carry_by_key(&old, &[], vec![0, 1, 0], || 9).is_empty());
        assert_eq!(
            carry_by_key(&[], &keys(&["a"]), Vec::<i32>::new(), || 9),
            [9]
        );
        // A key twice takes the one it finds once.
        assert_eq!(
            carry_by_key(&keys(&["a"]), &keys(&["a", "a"]), vec![5], || 9),
            [5, 9]
        );
    }

    #[test]
    fn a_pointer_on_another_screen_is_not_on_the_docks_edge() {
        let first = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let below = |y| POINT { x: 960, y };
        // The Dock, 100 deep, sits at the bottom of the first screen.
        let position = POINT { x: 400, y: 980 };
        assert!(on_dock_edge(
            DockSide::Bottom,
            below(1079),
            position,
            100,
            &first
        ));
        assert!(!on_dock_edge(
            DockSide::Bottom,
            below(600),
            position,
            100,
            &first
        ));
        // The same row, on the screen to its right: not the Dock's.
        let beside = POINT { x: 2500, y: 1079 };
        assert!(!on_dock_edge(
            DockSide::Bottom,
            beside,
            position,
            100,
            &first
        ));
        // Down the left edge, the screen to its left is not it either.
        let left_edge = POINT { x: 0, y: 500 };
        let there = POINT { x: -500, y: 500 };
        assert!(on_dock_edge(
            DockSide::Left,
            left_edge,
            POINT { x: 0, y: 0 },
            100,
            &first
        ));
        assert!(!on_dock_edge(
            DockSide::Left,
            there,
            POINT { x: 0, y: 0 },
            100,
            &first
        ));
    }

    #[test]
    fn a_dock_may_be_as_long_as_its_screen_less_what_is_taken() {
        let screen = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(dock_room(false, &screen, 24, 1.0), 1728);
        assert_eq!(dock_room(false, &screen, 24, 1.5), 1728);
        assert_eq!(dock_room(true, &screen, 24, 1.0), 950);
    }

    #[test]
    fn a_long_dock_along_the_bottom_shrinks_to_fit_the_screen() {
        let settings = settings::Settings::default();
        let layout = |count: usize, room: Option<u32>| {
            new_layout(count, 1.0, &settings, &[], vec![1.0; count], room)
        };
        let room = Some(1728);
        // A few icons keep their size, and a crowd that wouldn't fit shrinks until it does.
        assert_eq!(layout(10, room).icon, layout(10, None).icon);
        let crowded = layout(40, room);
        assert!(crowded.icon < layout(40, None).icon);
        assert!(crowded.bar_length() <= 1728);
    }

    #[test]
    fn the_dock_in_use_is_busy_and_not_gone() {
        assert!(!dock_busy());
        DOCK.with(|cell| {
            let _in_use = cell.borrow_mut();
            assert!(dock_busy());
            assert!(with_dock(|_| ()).is_none());
        });
        assert!(!dock_busy());
    }

    #[test]
    fn a_dock_that_gave_up_on_the_work_area_looks_once_more() {
        // Gave up for the first time: look again after the cooldown.
        assert_eq!(work_area_followup(true, false, false), (true, true));
        // That look set the work area, and the next check gave up again: leave it.
        assert_eq!(work_area_followup(false, true, true), (false, true));
        assert_eq!(work_area_followup(true, false, true), (false, true));
        // Found right with nothing to set: the next give-up starts over.
        assert_eq!(work_area_followup(false, false, true), (false, false));
        assert_eq!(work_area_followup(false, false, false), (false, false));
    }

    fn launch(ends: Option<f32>) -> (Launch, Instant) {
        let started = Instant::now();
        let launch = Launch {
            started,
            windows_before: 0,
            ends,
        };
        (launch, started)
    }

    fn at(started: Instant, seconds: f32) -> Instant {
        started + Duration::from_secs_f32(seconds)
    }

    #[test]
    fn menu_text_shows_ampersands_and_stays_short() {
        assert_eq!(menu_text("Tom & Jerry"), "Tom & Jerry");
        let long = "x".repeat(80);
        let shown = menu_text(&long);
        assert_eq!(shown.chars().count(), 60);
        assert!(shown.ends_with('…'));
        assert_eq!(menu_text(&"y".repeat(60)), "y".repeat(60));
    }

    #[test]
    fn dividers_only_between_sections_that_have_apps() {
        // Pinned, running and folders all present.
        assert_eq!(section_breaks(3, 5), vec![3, 5]);
        // Nothing running that isn't pinned: one divider before the folders.
        assert_eq!(section_breaks(3, 3), vec![3]);
        // No pins: running apps, then the folders.
        assert_eq!(section_breaks(0, 2), vec![2]);
        // Only the folders.
        assert_eq!(section_breaks(0, 0), Vec::<usize>::new());
    }

    #[test]
    fn bounce_rises_and_falls_back() {
        let (launch, started) = launch(None);
        assert_eq!(launch.height(started), Some(0.0));
        let top = launch.height(at(started, BOUNCE_SECONDS / 2.0)).unwrap();
        assert!((top - 1.0).abs() < 1e-3);
        let late = launch.height(at(started, BOUNCE_SECONDS * 0.95)).unwrap();
        assert!(late < 0.25);
    }

    #[test]
    fn landing_finishes_the_bounce_in_progress() {
        let (mut launch, started) = launch(None);
        launch.land(at(started, BOUNCE_SECONDS * 1.3));
        assert!(launch.height(at(started, BOUNCE_SECONDS * 1.9)).is_some());
        assert!(launch.height(at(started, BOUNCE_SECONDS * 2.0)).is_none());
    }

    #[test]
    fn an_instant_window_still_gets_one_bounce() {
        let (mut launch, started) = launch(None);
        launch.land(started);
        assert!(launch.height(at(started, BOUNCE_SECONDS * 0.5)).is_some());
        assert!(launch.height(at(started, BOUNCE_SECONDS)).is_none());
    }

    fn power(plugged_in: Option<bool>, percent: u8, charging: bool) -> status::Power {
        status::Power {
            battery: status::Battery { percent, charging },
            plugged_in,
            seconds_left: None,
        }
    }

    #[test]
    fn the_buddy_hears_of_the_adapter_only_as_it_goes_in() {
        let (unplugged, plugged) = (power(Some(false), 50, false), power(Some(true), 50, true));
        let mut seen = BuddyPower::default();
        assert!(!seen.read(plugged), "already in at the start");
        assert!(!seen.read(plugged), "still in");
        assert!(!seen.read(unplugged));
        assert!(seen.read(plugged));
        assert!(!seen.read(plugged));
        // A reading Windows can't tell of is passed over.
        assert!(!seen.read(unplugged));
        assert!(!seen.read(power(None, 50, false)));
        assert!(seen.read(plugged));
    }

    #[test]
    fn the_buddy_finds_the_battery_low_at_a_fifth_with_nothing_filling_it() {
        let low = |power| {
            let mut seen = BuddyPower::default();
            seen.read(power);
            seen.low
        };
        assert!(low(power(Some(false), 20, false)));
        assert!(low(power(Some(false), 3, false)));
        assert!(!low(power(Some(false), 21, false)));
        assert!(!low(power(Some(true), 10, false)));
        assert!(!low(power(Some(false), 10, true)));
        assert!(low(power(None, 10, false)));
    }

    #[test]
    fn slow_apps_stop_bouncing_eventually() {
        let (launch, started) = launch(None);
        assert!(
            launch
                .height(at(started, BOUNCE_GIVE_UP_SECONDS + BOUNCE_SECONDS))
                .is_none()
        );
    }
}
