//! The user's dock settings, kept in `%APPDATA%\Limani\settings.ini` as `key = value` lines.
//! The file can be edited by hand; the dock watches it and applies changes as they're saved.

use crate::arrangement::Item;
use crate::control_layout::{Controls, Kind, default_controls};
use crate::widgets::{Widget, Widgets, default_widgets};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::core::HSTRING;

use crate::corners::{Action, NAMES};

const MIN_ICON: f32 = 16.0;
const MAX_ICON: f32 = 128.0;
const MIN_MAGNIFY: f32 = 1.0;
const MAX_MAGNIFY: f32 = 3.0;
/// The settings window's sliders: icon size, and magnification.
pub const SIZE_RANGE: (f32, f32) = (24.0, 96.0);
pub const MAGNIFY_RANGE: (f32, f32) = (1.15, 2.5);
/// How long the pointer waits at the screen's edge before a hidden Dock comes, in seconds.
pub const DELAY_RANGE: (f32, f32) = (0.0, 1.0);
/// How long the genie effect takes to pour a window into its icon, in seconds.
pub const GENIE_RANGE: (f32, f32) = (0.25, 2.0);
/// How long a hidden Dock takes to slide in, in seconds.
pub const SLIDE_RANGE: (f32, f32) = (0.1, 0.8);

/// A part of Limani that can be turned on and off. A feature gets one only where macOS has
/// such a switch or Windows users need it; adding one means adding it here and to `FEATURES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    ShowPreviews,
    Glass,
    ShowIndicators,
    LaunchBounce,
    AttentionBounce,
    MinimizeAnimation,
    Genie,
    ShowDownloads,
    ShowRecycleBin,
    AllApps,
    RecentApps,
    NumberHotkeys,
    ShowMenuBar,
    MenuBarAllScreens,
    MenuBarStatus,
    MenuBarVolume,
    MenuBarNetwork,
    MenuBarBattery,
    MenuBarBatteryPercent,
    MenuBarDeviceBattery,
    MenuBarTray,
    MenuBarTrayArrow,
    MenuBarDate,
    ClockWeekday,
    ClockSeconds,
    Clock24Hour,
    NowPlaying,
    MenuBarStats,
    MenuBarLanguage,
    ControlCenter,
    MenuBarSpotlight,
    WallpaperTint,
    ClickWallpaper,
    WifiMenu,
    MenuBarBackground,
    SpotlightWinS,
    SpotlightRunAsAdmin,
    SpotlightApps,
    SpotlightSettings,
    SpotlightFolders,
    SpotlightDocuments,
    SpotlightCalculator,
    SpotlightWeb,
    SpotlightHistory,
    AppSwitcher,
    CycleWindows,
    ForceQuitWindow,
    HideShortcuts,
    ClipboardHistory,
    Screenshots,
    MinimizedTiles,
    NotificationCenter,
    QuickLook,
    Badges,
    ShakePointer,
    CustomIcons,
    PeekPreviews,
    PreviewSingle,
    OtherDesktops,
    AppGroups,
    StartButton,
    MusicVisualizer,
    SeasonIdle,
    SeasonDesktop,
    UpdateCheck,
    SettingsShortcut,
}

/// Each feature's key in the settings file, whether it starts on, and the file's comment.
pub struct FeatureInfo {
    pub feature: Feature,
    pub key: &'static str,
    pub default: bool,
    pub comment: &'static str,
}

const fn on(feature: Feature, key: &'static str, comment: &'static str) -> FeatureInfo {
    FeatureInfo {
        feature,
        key,
        default: true,
        comment,
    }
}

/// A feature that starts off.
const fn off(feature: Feature, key: &'static str, comment: &'static str) -> FeatureInfo {
    FeatureInfo {
        default: false,
        ..on(feature, key, comment)
    }
}

/// Every feature, in the order the settings file lists them; `Feature as usize` indexes it.
pub const FEATURES: [FeatureInfo; 66] = [
    on(
        Feature::ShowPreviews,
        "show_previews",
        "resting on a running app shows previews of its windows",
    ),
    on(
        Feature::Glass,
        "glass",
        "what's behind the Dock, the menu bar and Limani's panels shows through, blurred and bent at the edges (the menu bar is clear unless menu_bar_background is on); needs Windows' Transparency effects",
    ),
    on(
        Feature::ShowIndicators,
        "show_indicators",
        "a dot marks each running app, a bar the app in front",
    ),
    on(
        Feature::LaunchBounce,
        "bounce_on_launch",
        "an app's icon bounces while it opens",
    ),
    on(
        Feature::AttentionBounce,
        "bounce_for_attention",
        "an app that needs you (its taskbar button would flash) bounces until you go to it",
    ),
    on(
        Feature::MinimizeAnimation,
        "minimize_animation",
        "windows shrink into their icon when minimized from the Dock",
    ),
    off(
        Feature::Genie,
        "minimize_genie",
        "minimizing pours the window into its icon like a genie, as on macOS; off shrinks it",
    ),
    on(
        Feature::ShowDownloads,
        "show_downloads",
        "the Downloads stack sits at the end of the Dock",
    ),
    on(
        Feature::ShowRecycleBin,
        "show_recycle_bin",
        "the Recycle Bin sits at the end of the Dock",
    ),
    on(
        Feature::AllApps,
        "show_apps",
        "an Apps icon in the Dock shows every installed app, as on macOS Tahoe",
    ),
    on(
        Feature::RecentApps,
        "show_recent_apps",
        "up to three apps you used recently and closed stay in the Dock, past the divider",
    ),
    on(
        Feature::NumberHotkeys,
        "number_hotkeys",
        "Win+1...9 and Win+0 open the Dock's apps",
    ),
    on(
        Feature::ShowMenuBar,
        "show_menu_bar",
        "the menu bar at the top of the screen",
    ),
    on(
        Feature::MenuBarAllScreens,
        "menu_bar_all_screens",
        "with more than one screen, a menu bar on each",
    ),
    on(
        Feature::MenuBarStatus,
        "menu_bar_status",
        "network, volume and battery in the menu bar",
    ),
    on(
        Feature::MenuBarVolume,
        "menu_bar_volume",
        "the speaker among them",
    ),
    on(
        Feature::MenuBarNetwork,
        "menu_bar_network",
        "the network and Wi-Fi icons among them",
    ),
    on(
        Feature::MenuBarBattery,
        "menu_bar_battery",
        "the battery among them, on a PC with one",
    ),
    on(
        Feature::MenuBarBatteryPercent,
        "menu_bar_battery_percent",
        "the battery's percentage inside its icon, as on macOS",
    ),
    on(
        Feature::MenuBarDeviceBattery,
        "menu_bar_device_battery",
        "the charge of Bluetooth devices in the menu bar, while ones that tell it are connected",
    ),
    on(
        Feature::MenuBarTray,
        "menu_bar_tray",
        "apps' tray icons in the menu bar",
    ),
    off(
        Feature::MenuBarTrayArrow,
        "menu_bar_tray_arrow",
        "the tray icons are tucked behind an arrow; click it to show or hide them",
    ),
    on(
        Feature::MenuBarDate,
        "menu_bar_date",
        "the date beside the clock",
    ),
    on(
        Feature::ClockWeekday,
        "clock_weekday",
        "the day of the week before the date",
    ),
    off(
        Feature::ClockSeconds,
        "clock_seconds",
        "the clock shows seconds",
    ),
    off(
        Feature::Clock24Hour,
        "clock_24_hour",
        "a 24-hour clock; off follows Windows' own time format",
    ),
    on(
        Feature::NowPlaying,
        "menu_bar_now_playing",
        "what's playing in the menu bar, with play, pause and skip",
    ),
    off(
        Feature::MenuBarStats,
        "menu_bar_stats",
        "how busy the processor is, memory in use and network speed in the menu bar; click for more",
    ),
    on(
        Feature::MenuBarLanguage,
        "menu_bar_language",
        "the keyboard language in the menu bar, as macOS's input menu; click it to switch",
    ),
    on(
        Feature::ControlCenter,
        "menu_bar_control_center",
        "Control Center in the menu bar: Wi-Fi, Bluetooth, brightness, sound and what's playing",
    ),
    on(
        Feature::MenuBarSpotlight,
        "menu_bar_spotlight",
        "a magnifying glass in the menu bar that opens Spotlight",
    ),
    on(
        Feature::WallpaperTint,
        "wallpaper_tint",
        "the settings window takes a little of the wallpaper's colour, as on macOS",
    ),
    off(
        Feature::ClickWallpaper,
        "click_wallpaper",
        "clicking the wallpaper shows the desktop, and clicking it again brings the windows back, as on macOS",
    ),
    on(
        Feature::WifiMenu,
        "menu_bar_wifi_menu",
        "a Wi-Fi icon in the menu bar, on a PC with Wi-Fi, opening the Wi-Fi menu: on or off, and networks to join",
    ),
    off(
        Feature::MenuBarBackground,
        "menu_bar_background",
        "the menu bar is blurred like the Dock; off, as on macOS, it's see-through and its text turns black or white to suit the wallpaper. Needs glass; without it the bar is solid",
    ),
    on(
        Feature::SpotlightWinS,
        "spotlight_win_s",
        "Win+S opens Spotlight",
    ),
    on(
        Feature::SpotlightRunAsAdmin,
        "spotlight_run_as_admin",
        "Ctrl+Shift+Enter, Ctrl+Shift+click or the right-click menu runs a Spotlight result as administrator",
    ),
    on(
        Feature::SpotlightApps,
        "spotlight_apps",
        "Spotlight lists applications",
    ),
    on(
        Feature::SpotlightSettings,
        "spotlight_settings",
        "Spotlight lists Windows' settings",
    ),
    on(
        Feature::SpotlightFolders,
        "spotlight_folders",
        "Spotlight lists folders",
    ),
    on(
        Feature::SpotlightDocuments,
        "spotlight_documents",
        "Spotlight lists files",
    ),
    on(
        Feature::SpotlightCalculator,
        "spotlight_calculator",
        "Spotlight works out sums",
    ),
    on(
        Feature::SpotlightWeb,
        "spotlight_web",
        "Spotlight offers to search the web",
    ),
    on(
        Feature::SpotlightHistory,
        "spotlight_history",
        "Spotlight and Apps remember what you open, so it ranks higher next time",
    ),
    off(
        Feature::AppSwitcher,
        "alt_tab_switcher",
        "Alt+Tab shows one icon per app, as Cmd-Tab on macOS; full-screen games keep Windows' own",
    ),
    on(
        Feature::CycleWindows,
        "cycle_windows",
        "Alt+` brings the next window of the app in front forward, as Cmd+` on macOS (Shift goes back)",
    ),
    on(
        Feature::ForceQuitWindow,
        "force_quit_window",
        "Ctrl+Alt+Esc and the system menu open a Force Quit window, as Cmd+Option+Esc on macOS",
    ),
    on(
        Feature::HideShortcuts,
        "hide_shortcuts",
        "Win+H hides the app in front and Win+Alt+H every other app, as Cmd+H and Cmd+Option+H on macOS (instead of Windows' voice typing)",
    ),
    on(
        Feature::ClipboardHistory,
        "clipboard_history",
        "Ctrl+4 in Spotlight lists the text copied lately, kept in memory only and never what apps mark as private",
    ),
    on(
        Feature::Screenshots,
        "screenshots",
        "Win+Shift+3 takes the screen, Win+Shift+4 a part or window and Win+Shift+5 shows the screenshot toolbar, as Cmd+Shift+3/4/5 on macOS (Ctrl too copies instead)",
    ),
    off(
        Feature::MinimizedTiles,
        "minimized_tiles",
        "minimized windows get tiles of their own past the divider, showing the window, as on macOS; off, they go into their app's icon",
    ),
    on(
        Feature::NotificationCenter,
        "notification_center",
        "clicking the clock opens Limani's Notification Center, with widgets and a calendar; off, it opens Windows' own",
    ),
    on(
        Feature::QuickLook,
        "quick_look",
        "Space in File Explorer's file list previews the selected file, as on macOS; Space or Esc closes it",
    ),
    on(
        Feature::Badges,
        "show_badges",
        "the badges apps put on their taskbar buttons, such as unread counts, show on their Dock icons",
    ),
    on(
        Feature::ShakePointer,
        "shake_to_find_pointer",
        "shaking the mouse makes the pointer big for a moment, as on macOS; never over full-screen games",
    ),
    on(
        Feature::CustomIcons,
        "custom_icons",
        "apps given their own icon with Options, Change Icon… in their Dock menu show it instead of the app's",
    ),
    on(
        Feature::PeekPreviews,
        "peek_previews",
        "resting on a window's preview shows that window where it stands, with the others turned to outlines",
    ),
    on(
        Feature::PreviewSingle,
        "preview_single_window",
        "with show_previews on, apps with one window show a preview too; off, only apps with several windows do",
    ),
    on(
        Feature::OtherDesktops,
        "other_desktops",
        "apps and windows on your other virtual desktops show in the Dock, its previews and the app switcher too, and choosing one goes there",
    ),
    on(
        Feature::AppGroups,
        "app_groups",
        "dropping an app in the Dock onto another makes a group: one icon that opens a grid of its apps; off, the apps in groups show on their own",
    ),
    off(
        Feature::StartButton,
        "start_button",
        "a Start icon in the Dock opens Windows' Start menu",
    ),
    off(
        Feature::MusicVisualizer,
        "music_visualizer",
        "four bars beside the title in the menu bar's Now Playing item that move to the music; Limani listens to what the PC plays only while something plays and the bar shows, in memory, and keeps none of it",
    ),
    on(
        Feature::SeasonIdle,
        "season_only_when_away",
        "the season effect only shows while the PC has been left alone for a little while, and goes at the first touch; off, it also shows while you work and the pointer can sweep snow off the windows",
    ),
    on(
        Feature::SeasonDesktop,
        "season_desktop_only",
        "with season_only_when_away off, the season effect goes while windows fill the Dock's screen, so it only shows over the desktop and smaller windows; off, it shows over everything but full-screen apps",
    ),
    off(
        Feature::UpdateCheck,
        "check_for_updates",
        "when Settings opens, at most once a day, Limani asks GitHub whether a newer version is out and says so above the sidebar's pages; it downloads and installs nothing by itself",
    ),
    on(
        Feature::SettingsShortcut,
        "settings_shortcut",
        "Win+Shift+D opens Limani Settings",
    ),
];

/// Which features are on, indexed by `Feature as usize`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Features([bool; FEATURES.len()]);

impl Default for Features {
    fn default() -> Self {
        let mut on = [true; FEATURES.len()];
        for (i, info) in FEATURES.iter().enumerate() {
            on[i] = info.default;
        }
        Self(on)
    }
}

impl Features {
    pub fn has(&self, feature: Feature) -> bool {
        self.0[feature as usize]
    }

    pub fn set(&mut self, feature: Feature, on: bool) {
        self.0[feature as usize] = on;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Resting icon size in pixels at 100% display scaling.
    pub icon_size: f32,
    /// Seconds the pointer waits at the edge before a hidden Dock comes.
    pub reveal_delay: f32,
    /// Seconds a hidden Dock takes to slide in.
    pub reveal_seconds: f32,
    /// Seconds the genie effect takes to pour a window into its icon, or out of it.
    pub genie_seconds: f32,
    /// Size of the icon under the pointer relative to its resting size; 1 turns it off.
    pub magnification: f32,
    /// Magnification is on; off keeps the size above for when it's turned back on.
    pub magnify: bool,
    /// The menu bar stays away until the pointer reaches the top of the screen, and takes no
    /// room from apps.
    pub hide_menu_bar: bool,
    /// The Dock slides away while a maximized app is on its screen, as it does for a full-screen
    /// app on macOS, and takes no room from apps so it fills the screen.
    pub hide_over_maximized: bool,
    /// The same for the menu bar.
    pub bar_over_maximized: bool,
    /// Limani starts when the user logs in.
    pub start_at_login: bool,
    /// What a tap of the Windows key alone opens.
    pub win_key: WinTap,
    /// What Spotlight's web search uses.
    pub search_engine: SearchEngine,
    /// An extra shortcut that opens Spotlight, recorded in the Settings window.
    pub spotlight_shortcut: Option<Chord>,
    pub dock_on: DockOn,
    /// The screen edge the Dock sits along.
    pub dock_side: DockSide,
    /// The features that can be turned on and off.
    pub features: Features,
    /// What each hot corner does, in the order of `corners::NAMES`.
    pub corners: [Action; 4],
    /// How the Downloads stack opens.
    pub downloads_view: crate::stack::View,
    /// Light or dark, for Limani's own Dock, menu bar and windows.
    pub appearance: Appearance,
    /// The colour of switches, highlighted rows, default buttons and selections.
    pub accent: Accent,
    /// How see-through the glass is.
    pub liquid_glass: LiquidGlass,
    /// The colour behind selected text; None follows the accent.
    pub highlight: Option<Accent>,
    /// The Buddy standing on the Dock: 0 is off, 1 and up a character from the sheet, in the order of
    /// `buddy::NAMES`.
    pub buddy: u8,
    /// The colour of the Buddy's outfit or fur; none is its own.
    pub buddy_colour: Option<Accent>,
    /// What the Buddy wears, if its own hat leaves room for it.
    pub buddy_wear: Option<crate::buddy::Wear>,
    /// The season effect over the screen: 0 is off, 1 and up a choice, in the
    /// order of `seasons::NAMES`.
    pub season: u8,
    /// How large the icons and names in the settings window's sidebar are.
    pub sidebar: SidebarSize,
    /// How many apps, and how many documents, Recent Items lists.
    pub recent_count: u8,
    /// When each of the menu bar's extra items shows, in the order of `Extra::ALL`.
    pub extras: [Shown; 5],
    /// The controls Control Center shows, in order.
    pub controls: Controls,
    /// The widgets Notification Center shows, in order.
    pub widgets: Widgets,
}

/// A menu bar item that's there always, while it has something to say, or not at all, as
/// macOS's are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Focus,
    Bluetooth,
    Display,
    Mirroring,
    Timer,
}

impl Extra {
    pub const ALL: [Extra; 5] = [
        Extra::Focus,
        Extra::Bluetooth,
        Extra::Display,
        Extra::Mirroring,
        Extra::Timer,
    ];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Extra::Focus => "menu_bar_focus",
            Extra::Bluetooth => "menu_bar_bluetooth",
            Extra::Display => "menu_bar_display",
            Extra::Mirroring => "menu_bar_mirroring",
            Extra::Timer => "menu_bar_timer",
        }
    }

    pub fn comment(self) -> &'static str {
        match self {
            Extra::Focus => "Do Not Disturb in the menu bar; active while it's on",
            Extra::Bluetooth => "Bluetooth in the menu bar; active while it's on",
            Extra::Display => {
                "Display in the menu bar: brightness; active with more than one screen"
            }
            Extra::Mirroring => {
                "Screen Mirroring in the menu bar; active while the screens show the same"
            }
            Extra::Timer => "a timer in the menu bar; active while one runs",
        }
    }

    /// The choices offered. A timer is started from its own item, so one shown only while it
    /// runs could never be started.
    pub fn choices(self) -> &'static [Shown] {
        match self {
            Extra::Timer => &[Shown::Never, Shown::Always],
            _ => &[Shown::Never, Shown::WhenActive, Shown::Always],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    Never,
    WhenActive,
    Always,
}

impl Shown {
    pub fn key(self) -> &'static str {
        match self {
            Shown::Never => "never",
            Shown::WhenActive => "active",
            Shown::Always => "always",
        }
    }

    /// Whether an item set so shows while it's `active` or not.
    pub fn shows(self, active: bool) -> bool {
        self == Shown::Always || self == Shown::WhenActive && active
    }
}

/// Focus and Screen Mirroring show while they're on, as on macOS; the rest are asked for.
const EXTRAS: [Shown; 5] = [
    Shown::WhenActive,
    Shown::Never,
    Shown::Never,
    Shown::WhenActive,
    Shown::Never,
];

/// The choices of `Settings::highlight`: the accent's own, or a colour.
pub const HIGHLIGHTS: [Option<Accent>; 10] = [
    None,
    Some(Accent::Blue),
    Some(Accent::Purple),
    Some(Accent::Pink),
    Some(Accent::Red),
    Some(Accent::Orange),
    Some(Accent::Yellow),
    Some(Accent::Green),
    Some(Accent::Graphite),
    Some(Accent::Windows),
];

pub fn highlight_label(highlight: Option<Accent>) -> &'static str {
    highlight.map_or("Automatic", Accent::label)
}

/// The choices of `Settings::recent_count`; none leaves Recent Items out. The menu doesn't
/// scroll, so no more than fit a screen.
pub const RECENT_COUNTS: [u8; 5] = [0, 5, 10, 15, 20];

pub fn recent_label(count: u8) -> &'static str {
    match count {
        0 => "None",
        5 => "5",
        15 => "15",
        20 => "20",
        _ => "10",
    }
}

/// macOS's "Sidebar icon size".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SidebarSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl SidebarSize {
    pub const ALL: [SidebarSize; 3] = [SidebarSize::Small, SidebarSize::Medium, SidebarSize::Large];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            SidebarSize::Small => "small",
            SidebarSize::Medium => "medium",
            SidebarSize::Large => "large",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SidebarSize::Small => "Small",
            SidebarSize::Medium => "Medium",
            SidebarSize::Large => "Large",
        }
    }

    pub fn from_key(key: &str) -> Option<SidebarSize> {
        SidebarSize::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// The accent colour, macOS's choices or Windows' own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Graphite,
    /// As Windows' own accent colour.
    Windows,
}

impl Accent {
    pub const ALL: [Accent; 9] = [
        Accent::Blue,
        Accent::Purple,
        Accent::Pink,
        Accent::Red,
        Accent::Orange,
        Accent::Yellow,
        Accent::Green,
        Accent::Graphite,
        Accent::Windows,
    ];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Purple => "purple",
            Accent::Pink => "pink",
            Accent::Red => "red",
            Accent::Orange => "orange",
            Accent::Yellow => "yellow",
            Accent::Green => "green",
            Accent::Graphite => "graphite",
            Accent::Windows => "windows",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Accent::Blue => "Blue",
            Accent::Purple => "Purple",
            Accent::Pink => "Pink",
            Accent::Red => "Red",
            Accent::Orange => "Orange",
            Accent::Yellow => "Yellow",
            Accent::Green => "Green",
            Accent::Graphite => "Graphite",
            Accent::Windows => "Follow Windows",
        }
    }

    /// Its red, green and blue, as macOS's; none for Windows', which is read when applied.
    pub fn colour(self) -> Option<(u8, u8, u8)> {
        match self {
            Accent::Blue => Some(crate::theme::BLUE),
            Accent::Purple => Some((149, 61, 150)),
            Accent::Pink => Some((247, 79, 158)),
            Accent::Red => Some((224, 56, 62)),
            Accent::Orange => Some((247, 130, 27)),
            Accent::Yellow => Some((255, 199, 38)),
            Accent::Green => Some((98, 186, 70)),
            Accent::Graphite => Some((140, 140, 140)),
            Accent::Windows => None,
        }
    }

    pub fn from_key(key: &str) -> Option<Accent> {
        Accent::ALL.into_iter().find(|a| a.key() == key)
    }
}

/// How see-through the glass is: macOS's two choices for Liquid Glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LiquidGlass {
    #[default]
    Clear,
    /// More solid, so words on it read more easily.
    Tinted,
}

impl LiquidGlass {
    pub const ALL: [LiquidGlass; 2] = [LiquidGlass::Clear, LiquidGlass::Tinted];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            LiquidGlass::Clear => "clear",
            LiquidGlass::Tinted => "tinted",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LiquidGlass::Clear => "Clear",
            LiquidGlass::Tinted => "Tinted",
        }
    }

    pub fn from_key(key: &str) -> Option<LiquidGlass> {
        LiquidGlass::ALL.into_iter().find(|g| g.key() == key)
    }
}

/// Whether Limani looks light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Appearance {
    /// As Windows' own mode for the taskbar and Start, which Limani stands in for.
    #[default]
    Auto,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Auto, Appearance::Light, Appearance::Dark];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Appearance::Auto => "auto",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::Auto => "Auto",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    pub fn from_key(key: &str) -> Option<Appearance> {
        Appearance::ALL.into_iter().find(|a| a.key() == key)
    }
}

/// A key with the modifiers held for it, such as Alt+Space: an extra shortcut for Spotlight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The key's virtual-key code: a letter, a digit, Space or F1 to F12.
    pub key: u16,
    /// Which of `Chord::CTRL`, `ALT` and `SHIFT` are held.
    pub mods: u8,
}

impl Chord {
    pub const CTRL: u8 = 1;
    pub const ALT: u8 = 2;
    pub const SHIFT: u8 = 4;
    const SPACE: u16 = 0x20;
    const F1: u16 = 0x70;
    const F12: u16 = 0x7B;
    const F4: u16 = 0x73;

    /// The chord for a key pressed with `mods` held, if it is one that can open Spotlight
    /// without taking a key typing needs: an F key, Space with a modifier, or a letter or
    /// digit with two modifiers. Ctrl together with Alt is AltGr on many layouts, which types
    /// characters, so only an F key may have both.
    pub fn new(key: u16, mods: u8) -> Option<Chord> {
        let fkey = (Self::F1..=Self::F12).contains(&key);
        let ok = if fkey {
            !(mods == Self::ALT && key == Self::F4)
        } else if mods & (Self::CTRL | Self::ALT) == Self::CTRL | Self::ALT {
            false
        } else if key == Self::SPACE {
            mods != 0 && mods != Self::SHIFT
        } else if matches!(key, 0x30..=0x39 | 0x41..=0x5A) {
            mods.count_ones() >= 2
        } else {
            false
        };
        ok.then_some(Chord { key, mods })
    }

    /// How it reads: "Ctrl+Shift+K".
    pub fn text(self) -> String {
        let mut text = String::new();
        for (bit, name) in [
            (Self::CTRL, "Ctrl"),
            (Self::ALT, "Alt"),
            (Self::SHIFT, "Shift"),
        ] {
            if self.mods & bit != 0 {
                text.push_str(name);
                text.push('+');
            }
        }
        match self.key {
            Self::SPACE => text.push_str("Space"),
            Self::F1..=Self::F12 => text.push_str(&format!("F{}", self.key - Self::F1 + 1)),
            key => text.push(key as u8 as char),
        }
        text
    }

    /// The chord a line of the settings file names; none for an empty or unusable one.
    pub fn from_text(text: &str) -> Option<Chord> {
        let mut mods = 0;
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            let bit = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Self::CTRL,
                "alt" => Self::ALT,
                "shift" => Self::SHIFT,
                _ => 0,
            };
            if bit != 0 {
                mods |= bit;
            } else if key.is_some() {
                return None;
            } else {
                key = Some(part.to_ascii_uppercase());
            }
        }
        let key = key?;
        let code = match key.as_str() {
            "SPACE" => Self::SPACE,
            f if f.len() > 1 && f.starts_with('F') => {
                let n: u16 = f[1..].parse().ok()?;
                if !(1..=12).contains(&n) {
                    return None;
                }
                Self::F1 + n - 1
            }
            k if k.len() == 1 => k.as_bytes()[0] as u16,
            _ => return None,
        };
        Chord::new(code, mods)
    }
}

/// What a tap of the Windows key alone opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WinTap {
    /// Every installed app, as the Start menu lists them.
    #[default]
    Apps,
    Spotlight,
    /// Windows' own Start menu, as without Limani.
    Start,
}

impl WinTap {
    pub const ALL: [WinTap; 3] = [WinTap::Apps, WinTap::Spotlight, WinTap::Start];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            WinTap::Apps => "apps",
            WinTap::Spotlight => "spotlight",
            WinTap::Start => "start",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WinTap::Apps => "Apps",
            WinTap::Spotlight => "Spotlight",
            WinTap::Start => "Start menu",
        }
    }

    pub fn from_key(key: &str) -> Option<WinTap> {
        WinTap::ALL.into_iter().find(|t| t.key() == key)
    }
}

/// The search engine Spotlight's web search uses. Windows has no such choice for the whole
/// system, as macOS has in Safari, so it's made here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SearchEngine {
    /// The one the default browser starts with: Brave Search for Brave, Bing for Edge,
    /// Google for the rest.
    #[default]
    Automatic,
    Google,
    DuckDuckGo,
    Bing,
    Brave,
    Ecosia,
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 6] = [
        SearchEngine::Automatic,
        SearchEngine::Google,
        SearchEngine::DuckDuckGo,
        SearchEngine::Bing,
        SearchEngine::Brave,
        SearchEngine::Ecosia,
    ];

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            SearchEngine::Automatic => "automatic",
            SearchEngine::Google => "google",
            SearchEngine::DuckDuckGo => "duckduckgo",
            SearchEngine::Bing => "bing",
            SearchEngine::Brave => "brave",
            SearchEngine::Ecosia => "ecosia",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SearchEngine::Automatic => "Same as my browser",
            SearchEngine::Google => "Google",
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Bing => "Bing",
            SearchEngine::Brave => "Brave Search",
            SearchEngine::Ecosia => "Ecosia",
        }
    }

    pub fn from_key(key: &str) -> Option<SearchEngine> {
        SearchEngine::ALL.into_iter().find(|e| e.key() == key)
    }

    /// The engine this one comes to, given the default browser's program: itself, or for
    /// Automatic the one that browser starts with.
    pub fn resolved(self, browser: Option<&str>) -> SearchEngine {
        if self != SearchEngine::Automatic {
            return self;
        }
        let program = browser
            .and_then(|path| path.rsplit(['\\', '/']).next())
            .unwrap_or("")
            .to_lowercase();
        match program.as_str() {
            "brave.exe" => SearchEngine::Brave,
            "msedge.exe" => SearchEngine::Bing,
            _ => SearchEngine::Google,
        }
    }

    /// The address of a search for `%s`.
    pub fn address(self) -> &'static str {
        match self {
            SearchEngine::Automatic | SearchEngine::Google => "https://www.google.com/search?q=%s",
            SearchEngine::DuckDuckGo => "https://duckduckgo.com/?q=%s",
            SearchEngine::Bing => "https://www.bing.com/search?q=%s",
            SearchEngine::Brave => "https://search.brave.com/search?q=%s",
            SearchEngine::Ecosia => "https://www.ecosia.org/search?q=%s",
        }
    }
}

/// How a window goes into the Dock when it's minimized. The settings window chooses it as
/// one thing; the file keeps it as two features.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MinimizeEffect {
    Genie,
    Scale,
    Off,
}

impl MinimizeEffect {
    pub const ALL: [MinimizeEffect; 3] = [
        MinimizeEffect::Genie,
        MinimizeEffect::Scale,
        MinimizeEffect::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MinimizeEffect::Genie => "Genie Effect",
            MinimizeEffect::Scale => "Scale Effect",
            MinimizeEffect::Off => "Off",
        }
    }

    pub fn of(features: &Features) -> MinimizeEffect {
        if !features.has(Feature::MinimizeAnimation) {
            MinimizeEffect::Off
        } else if features.has(Feature::Genie) {
            MinimizeEffect::Genie
        } else {
            MinimizeEffect::Scale
        }
    }

    /// Off leaves the choice between the other two as it was in the file.
    pub fn set(self, features: &mut Features) {
        features.set(Feature::MinimizeAnimation, self != MinimizeEffect::Off);
        if self != MinimizeEffect::Off {
            features.set(Feature::Genie, self == MinimizeEffect::Genie);
        }
    }
}

/// Which screen the Dock is on, when there's more than one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum DockOn {
    /// It moves to the screen whose bottom edge the pointer goes to.
    #[default]
    Pointer,
    Every,
    Main,
    Second,
    Third,
}

impl DockOn {
    pub const ALL: [DockOn; 5] = [
        DockOn::Pointer,
        DockOn::Every,
        DockOn::Main,
        DockOn::Second,
        DockOn::Third,
    ];

    /// The screens it can stay on with `screens` screens connected.
    pub fn fixed_choices(screens: usize) -> &'static [DockOn] {
        &Self::ALL[2..2 + screens.clamp(1, 3)]
    }

    pub fn label(self) -> &'static str {
        match self {
            DockOn::Pointer => "Screen With the Pointer",
            DockOn::Every => "Every Screen",
            DockOn::Main => "Main Screen",
            DockOn::Second => "Second Screen",
            DockOn::Third => "Third Screen",
        }
    }

    fn key(self) -> &'static str {
        match self {
            DockOn::Pointer => "pointer",
            DockOn::Every => "every",
            DockOn::Main => "main",
            DockOn::Second => "second",
            DockOn::Third => "third",
        }
    }

    fn from_key(key: &str) -> Option<DockOn> {
        Self::ALL.into_iter().find(|on| on.key() == key)
    }

    /// The one screen it stays on, if it does: how many screens after the main one.
    pub fn fixed(self) -> Option<usize> {
        match self {
            DockOn::Pointer | DockOn::Every => None,
            DockOn::Main => Some(0),
            DockOn::Second => Some(1),
            DockOn::Third => Some(2),
        }
    }
}

/// The screen edge the Dock sits along, as macOS's "Position on screen".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockSide {
    Left,
    #[default]
    Bottom,
    Right,
}

impl DockSide {
    pub const ALL: [DockSide; 3] = [DockSide::Left, DockSide::Bottom, DockSide::Right];

    pub fn label(self) -> &'static str {
        match self {
            DockSide::Left => "Left",
            DockSide::Bottom => "Bottom",
            DockSide::Right => "Right",
        }
    }

    fn key(self) -> &'static str {
        match self {
            DockSide::Left => "left",
            DockSide::Bottom => "bottom",
            DockSide::Right => "right",
        }
    }

    fn from_key(key: &str) -> Option<DockSide> {
        Self::ALL.into_iter().find(|side| side.key() == key)
    }

    /// Whether the icons run down the screen rather than across it.
    pub fn vertical(self) -> bool {
        self != DockSide::Bottom
    }
}

/// Which apps show previews of their windows when the pointer rests on their icon. The
/// settings window chooses it as one thing; the file keeps it as two features.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewWhen {
    Every,
    Several,
    Never,
}

impl PreviewWhen {
    pub const ALL: [PreviewWhen; 3] =
        [PreviewWhen::Every, PreviewWhen::Several, PreviewWhen::Never];

    pub fn label(self) -> &'static str {
        match self {
            PreviewWhen::Every => "Every App",
            PreviewWhen::Several => "Several Windows Only",
            PreviewWhen::Never => "Never",
        }
    }

    pub fn of(features: &Features) -> PreviewWhen {
        if !features.has(Feature::ShowPreviews) {
            PreviewWhen::Never
        } else if features.has(Feature::PreviewSingle) {
            PreviewWhen::Every
        } else {
            PreviewWhen::Several
        }
    }

    /// Never leaves the choice between the other two as it was in the file.
    pub fn set(self, features: &mut Features) {
        features.set(Feature::ShowPreviews, self != PreviewWhen::Never);
        if self != PreviewWhen::Never {
            features.set(Feature::PreviewSingle, self == PreviewWhen::Every);
        }
    }

    /// Whether resting on an app with `windows` windows shows them.
    pub fn opens(self, windows: usize) -> bool {
        match self {
            PreviewWhen::Every => windows > 0,
            PreviewWhen::Several => windows > 1,
            PreviewWhen::Never => false,
        }
    }
}

/// When the Dock or the menu bar keeps out of the way. Each is made of two switches, one that
/// hides it always and one that hides it over a maximized app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hiding {
    Never,
    Automatic,
    OverMaximized,
}

impl Hiding {
    pub const ALL: [Hiding; 3] = [Hiding::Never, Hiding::Automatic, Hiding::OverMaximized];

    pub fn label(self) -> &'static str {
        match self {
            Hiding::Never => "Always Visible",
            Hiding::Automatic => "Automatic",
            Hiding::OverMaximized => "Over Maximized Apps",
        }
    }

    /// What the two switches add up to; hiding always wins over hiding only sometimes.
    pub fn of(always: bool, over_maximized: bool) -> Hiding {
        if always {
            Hiding::Automatic
        } else if over_maximized {
            Hiding::OverMaximized
        } else {
            Hiding::Never
        }
    }

    /// The two switches that make it: hides always, hides over a maximized app.
    pub fn switches(self) -> (bool, bool) {
        (self == Hiding::Automatic, self == Hiding::OverMaximized)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            icon_size: 40.0,
            reveal_delay: 0.0,
            reveal_seconds: 0.2,
            genie_seconds: 0.5,
            magnification: 1.75,
            magnify: true,
            hide_menu_bar: true,
            hide_over_maximized: true,
            bar_over_maximized: true,
            start_at_login: true,
            win_key: WinTap::Apps,
            search_engine: SearchEngine::Automatic,
            spotlight_shortcut: None,
            dock_on: DockOn::Pointer,
            dock_side: DockSide::Bottom,
            features: Features::default(),
            corners: crate::corners::DEFAULT,
            downloads_view: crate::stack::View::Fan,
            appearance: Appearance::Auto,
            accent: Accent::Blue,
            liquid_glass: LiquidGlass::Clear,
            highlight: None,
            buddy: 0,
            buddy_colour: None,
            buddy_wear: None,
            season: 0,
            sidebar: SidebarSize::Medium,
            recent_count: 10,
            extras: EXTRAS,
            controls: default_controls(),
            widgets: default_widgets(),
        }
    }
}

impl Settings {
    pub fn has(&self, feature: Feature) -> bool {
        self.features.has(feature)
    }

    /// How much the icon under the pointer grows, taking the on/off switch into account.
    pub fn magnifying(&self) -> f32 {
        if self.magnify {
            self.magnification
        } else {
            1.0
        }
    }
}

impl Settings {
    /// Reads the settings file. Missing values keep their defaults, and a missing file is
    /// created so there's something to open and edit. A file that is there but can't be read
    /// is left alone, and so is every save until it can be.
    pub fn load() -> Self {
        Self::reload().unwrap_or_default()
    }

    /// The settings as the file holds them now; None while the file can't be read.
    pub fn reload() -> Option<Self> {
        let Some(path) = path() else {
            return Some(Self::default());
        };
        let read = Self::read_from(&path);
        UNREADABLE.store(read.is_none(), Ordering::Relaxed);
        read
    }

    fn read_from(path: &Path) -> Option<Self> {
        match crate::files::read(path) {
            crate::files::Read::Text(text) => Some(Self::parse(&text)),
            crate::files::Read::Missing => {
                let settings = Self::default();
                let _ = settings.save_to(path);
                Some(settings)
            }
            crate::files::Read::Unreadable => None,
        }
    }

    /// The Buddy's colour and accessory.
    pub fn buddy_look(&self) -> crate::buddy::Look {
        crate::buddy::Look {
            colour: self.buddy_colour,
            wear: self.buddy_wear,
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        // Before there was a choice, a switch: off meant Start.
        let mut old_win_key: Option<bool> = None;
        let mut win_key_given = false;
        let mut old_follow: Option<bool> = None;
        let mut dock_on_given = false;
        // Before the controls could be chosen, a switch: off meant Quick Settings.
        let mut old_screenshot: Option<bool> = None;
        let mut controls_given = false;
        let mut bar_max_given = false;
        // Switches since dropped: off now goes by the choice that stayed.
        let (mut corners_off, mut recent_off) = (false, false);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with(['#', ';', '[']) {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if let Some(corner) = NAMES.iter().position(|(name, _)| *name == key.trim()) {
                if let Some(action) = Action::from_key(value.trim()) {
                    settings.corners[corner] = action;
                }
                continue;
            }
            if key.trim() == "dock_screen" {
                if let Some(on) = DockOn::from_key(value.trim()) {
                    settings.dock_on = on;
                    dock_on_given = true;
                }
                continue;
            }
            if key.trim() == "dock_position" {
                if let Some(side) = DockSide::from_key(value.trim()) {
                    settings.dock_side = side;
                }
                continue;
            }
            if key.trim() == "spotlight_shortcut" {
                settings.spotlight_shortcut = Chord::from_text(value.trim());
                continue;
            }
            if key.trim() == "search_engine" {
                if let Some(engine) = SearchEngine::from_key(value.trim()) {
                    settings.search_engine = engine;
                }
                continue;
            }
            if key.trim() == "win_key" {
                if let Some(tap) = WinTap::from_key(value.trim()) {
                    settings.win_key = tap;
                    win_key_given = true;
                }
                continue;
            }
            if key.trim() == "appearance" {
                if let Some(appearance) = Appearance::from_key(value.trim()) {
                    settings.appearance = appearance;
                }
                continue;
            }
            if key.trim() == "accent" {
                if let Some(accent) = Accent::from_key(value.trim()) {
                    settings.accent = accent;
                }
                continue;
            }
            if key.trim() == "liquid_glass" {
                if let Some(glass) = LiquidGlass::from_key(value.trim()) {
                    settings.liquid_glass = glass;
                }
                continue;
            }
            if key.trim() == "buddy" {
                // The shiba of earlier versions is the capybara now.
                let name = match value.trim() {
                    "shiba" => "capybara",
                    name => name,
                };
                settings.buddy = crate::buddy::NAMES
                    .iter()
                    .position(|n| *n == name)
                    .map_or(0, |i| i as u8 + 1);
                continue;
            }
            if key.trim() == "buddy_color" {
                // "original" and anything it can't be given leave it its own.
                settings.buddy_colour = Accent::from_key(value.trim())
                    .filter(|accent| crate::buddy::COLOURS.contains(&Some(*accent)));
                continue;
            }
            if key.trim() == "buddy_wear" {
                settings.buddy_wear = crate::buddy::Wear::from_key(value.trim());
                continue;
            }
            if key.trim() == "season" {
                let name = value.trim();
                settings.season = crate::seasons::NAMES
                    .iter()
                    .position(|n| *n == name)
                    .map_or(0, |i| i as u8 + 1);
                continue;
            }
            if key.trim() == "highlight" {
                // "auto" and anything unknown follow the accent.
                settings.highlight = Accent::from_key(value.trim());
                continue;
            }
            if key.trim() == "sidebar_icons" {
                if let Some(size) = SidebarSize::from_key(value.trim()) {
                    settings.sidebar = size;
                }
                continue;
            }
            if let Some(extra) = Extra::ALL.into_iter().find(|e| e.key() == key.trim()) {
                let choice = extra.choices().iter().find(|c| c.key() == value.trim());
                if let Some(&choice) = choice {
                    settings.extras[extra as usize] = choice;
                }
                continue;
            }
            if key.trim() == "widgets" {
                settings.widgets = Widgets::parse(value);
                continue;
            }
            if key.trim() == "control_center" {
                settings.controls = Controls::parse(value);
                controls_given = true;
                continue;
            }
            if key.trim() == "downloads_view" {
                if let Some(view) = crate::stack::View::from_key(value.trim()) {
                    settings.downloads_view = view;
                }
                continue;
            }
            let Ok(value) = value.trim().parse::<f32>() else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            match key.trim() {
                "icon_size" => settings.icon_size = value.clamp(MIN_ICON, MAX_ICON),
                "magnification" => settings.magnification = value.clamp(MIN_MAGNIFY, MAX_MAGNIFY),
                "dock_reveal_delay" => {
                    settings.reveal_delay = value.clamp(DELAY_RANGE.0, DELAY_RANGE.1)
                }
                "genie_seconds" => {
                    settings.genie_seconds = value.clamp(GENIE_RANGE.0, GENIE_RANGE.1)
                }
                "dock_reveal_seconds" => {
                    settings.reveal_seconds = value.clamp(SLIDE_RANGE.0, SLIDE_RANGE.1)
                }
                "hide_menu_bar" => settings.hide_menu_bar = value != 0.0,
                "hide_over_maximized" => settings.hide_over_maximized = value != 0.0,
                "menu_bar_over_maximized" => {
                    settings.bar_over_maximized = value != 0.0;
                    bar_max_given = true;
                }
                "magnify" => settings.magnify = value != 0.0,
                "recent_items_count" => {
                    let count = RECENT_COUNTS.into_iter().find(|&c| f32::from(c) == value);
                    settings.recent_count = count.unwrap_or(settings.recent_count);
                }
                "start_at_login" => settings.start_at_login = value != 0.0,
                "spotlight_win_key" => old_win_key = Some(value != 0.0),
                // Before the Dock's screen could be chosen, this was all there was to say.
                "follow_pointer" => old_follow = Some(value != 0.0),
                "control_center_screenshot" => old_screenshot = Some(value != 0.0),
                "hot_corners" => corners_off = value == 0.0,
                "recent_items" => recent_off = value == 0.0,
                key => {
                    if let Some(info) = FEATURES.iter().find(|info| info.key == key) {
                        settings.features.set(info.feature, value != 0.0);
                    }
                }
            }
        }
        // Before the menu bar had its own, the Dock's switch covered both.
        if !bar_max_given {
            settings.bar_over_maximized = settings.hide_over_maximized;
        }
        if !dock_on_given && old_follow == Some(false) {
            settings.dock_on = DockOn::Main;
        }
        if !win_key_given && old_win_key == Some(false) {
            settings.win_key = WinTap::Start;
        }
        if corners_off {
            settings.corners = [Action::Nothing; 4];
        }
        if recent_off {
            settings.recent_count = 0;
        }
        if !controls_given && old_screenshot == Some(false) {
            settings
                .controls
                .replace(Kind::Screenshot, Kind::QuickSettings);
        }
        settings
    }

    /// The settings in a file somebody gave, if it holds any: a file with no setting of Limani's
    /// in it isn't one, and would only put every setting back to its default.
    pub fn from_file(text: &str) -> Option<Self> {
        let key = |line: &str| {
            let line = line.trim();
            (!line.starts_with('#')).then(|| line.split_once('=').map(|(k, _)| k.trim().to_owned()))
        };
        let ours: Vec<String> = Self::default()
            .to_text()
            .lines()
            .filter_map(|l| key(l).flatten())
            .collect();
        let holds = text
            .lines()
            .filter_map(|l| key(l).flatten())
            .any(|k| ours.contains(&k));
        holds.then(|| Self::parse(text))
    }

    pub fn to_text(self) -> String {
        let mut text = format!(
            "# Limani dock settings. Changes apply as soon as the file is saved.\n\
             \n\
             # Resting icon size in pixels at 100% display scaling ({MIN_ICON}-{MAX_ICON}).\n\
             icon_size = {}\n\
             \n\
             # Size of the icon under the pointer relative to its resting size\n\
             # ({MIN_MAGNIFY}-{MAX_MAGNIFY}), and whether magnification is on (1) or off (0).\n\
             magnification = {}\n\
             magnify = {}\n\
             \n\
             # When the Dock hides: seconds the pointer waits at the screen's edge before it\n\
             # comes (0-1), and seconds it takes to slide in (0.1-0.8).\n\
             dock_reveal_delay = {}\n\
             dock_reveal_seconds = {}\n\
             \n\
             # How long the genie effect takes to pour a window, in seconds (0.25-2).\n\
             genie_seconds = {}\n\
             \n\
             # 1: the menu bar shows only when the pointer reaches the top of the screen.\n\
             # 0: it always shows, and windows fit below it.\n\
             hide_menu_bar = {}\n\
             \n\
             # 1: while a maximized app is showing, the Dock slides away and it fills the\n\
             # screen; the Dock comes back when the pointer reaches its edge. 0: it doesn't.\n\
             hide_over_maximized = {}\n\
             \n\
             # The same for the menu bar.\n\
             menu_bar_over_maximized = {}\n\
             \n\
             # 1: Limani starts when you log in. 0: it doesn't.\n\
             start_at_login = {}\n\
             \n\
             # What a tap of the Windows key alone opens: apps, spotlight or start.\n\
             # Win+S opens Spotlight and Ctrl+Esc opens Start either way.\n\
             win_key = {}\n\
             \n# The screen the Dock is on: pointer (it follows), every, main, second or third.\n\
             dock_screen = {}\n\
             \n# The screen edge the Dock sits along: left, bottom or right.\n\
             dock_position = {}\n\
             \n# What Spotlight's web search uses: automatic (the default browser's own), google,\n\
             # duckduckgo, bing, brave or ecosia.\n\
             search_engine = {}\n\
             \n# An extra shortcut that opens Spotlight, such as Alt+Space or Ctrl+Shift+K.\n\
             # Empty for none; it is set in Settings.\n\
             spotlight_shortcut = {}\n",
            self.icon_size,
            self.magnification,
            u8::from(self.magnify),
            self.reveal_delay,
            self.reveal_seconds,
            self.genie_seconds,
            u8::from(self.hide_menu_bar),
            u8::from(self.hide_over_maximized),
            u8::from(self.bar_over_maximized),
            u8::from(self.start_at_login),
            self.win_key.key(),
            self.dock_on.key(),
            self.dock_side.key(),
            self.search_engine.key(),
            self.spotlight_shortcut.map(Chord::text).unwrap_or_default()
        );
        text.push_str(
            "\n# What each hot corner does: nothing, desktop, task_view, notifications,\n\
             # quick_settings, spotlight, start, lock, screen_saver or display_off.\n",
        );
        for ((name, _), action) in NAMES.iter().zip(self.corners) {
            text.push_str(&format!("{name} = {}\n", action.key()));
        }
        text.push_str(&format!(
            "\n# How Downloads and added folders open: fan, grid or list.\ndownloads_view = {}\n",
            self.downloads_view.key()
        ));
        text.push_str(&format!(
            "\n# Light or dark: auto (as Windows' mode), light or dark.\nappearance = {}\n",
            self.appearance.key()
        ));
        text.push_str(&format!(
            "\n# Accent colour: blue, purple, pink, red, orange, yellow, green, graphite or\n\
             # windows (as Windows' own).\naccent = {}\n",
            self.accent.key()
        ));
        text.push_str(&format!(
            "\n# Liquid Glass, while glass is on: clear or tinted (more solid).\nliquid_glass = {}\n",
            self.liquid_glass.key()
        ));
        text.push_str(&format!(
            "\n# The Buddy on the Dock: off, knight, wizard, santa, elf, gull, cat, turtle, capybara, bunny,\n# penguin, ghost, frog, octopus, dracula, redhood, otter, axolotl,\n# robot, dragon, statue, mimic, cerberus, anglerfish, reaper, diver,\n# raven or headless.\nbuddy = {}\n",
            self.buddy
                .checked_sub(1)
                .and_then(|i| crate::buddy::NAMES.get(usize::from(i)))
                .unwrap_or(&"off")
        ));
        text.push_str(&format!(
            "\n# The Buddy's color: original, blue, purple, pink, red, orange, yellow, green or\n\
             # graphite.\nbuddy_color = {}\n",
            self.buddy_colour.map_or("original", Accent::key)
        ));
        text.push_str(&format!(
            "\n# What the Buddy wears: none, crown, cap, sunglasses, headphones, scarf or bow. Those\n\
             # with a hat of their own wear only sunglasses and a scarf.\nbuddy_wear = {}\n",
            self.buddy_wear.map_or("none", crate::buddy::Wear::key)
        ));
        text.push_str(&format!(
            "\n# A season effect over the screen: off, auto (by the date), spring, summer, autumn or winter.\nseason = {}\n",
            self.season
                .checked_sub(1)
                .and_then(|i| crate::seasons::NAMES.get(usize::from(i)))
                .unwrap_or(&"off")
        ));
        text.push_str(&format!(
            "\n# Colour behind selected text: auto (the accent) or one of the accent's colours.\n\
             highlight = {}\n",
            self.highlight.map_or("auto", Accent::key)
        ));
        text.push_str(&format!(
            "\n# Icons in the settings window's sidebar: small, medium or large.\n\
             sidebar_icons = {}\n",
            self.sidebar.key()
        ));
        text.push_str(&format!(
            "\n# How many apps and documents Recent Items lists: 5, 10, 15 or 20, or 0 to leave it out.\n\
             recent_items_count = {}\n",
            self.recent_count
        ));
        for extra in Extra::ALL {
            let choices: Vec<&str> = extra.choices().iter().map(|c| c.key()).collect();
            text.push_str(&format!(
                "\n# {}: {}.\n{} = {}\n",
                extra.comment(),
                choices.join(", "),
                extra.key(),
                self.extras[extra as usize].key()
            ));
        }
        text.push_str(&format!(
            "\n# The controls Control Center shows, in order; Edit Controls changes them.\n\
             # {}.\ncontrol_center = {}\n",
            crate::control_layout::ALL.map(Kind::key).join(", "),
            self.controls.to_text()
        ));
        let all: Vec<&str> = Widget::ALL.iter().map(|w| w.key()).collect();
        text.push_str(&format!(
            "\n# The widgets Notification Center shows, in order; Edit Widgets changes them.\n\
             # {}.\nwidgets = {}\n",
            all.join(", "),
            self.widgets.to_text()
        ));
        text.push_str("\n# Features: 1 turns each on, 0 off.\n");
        for info in &FEATURES {
            text.push_str(&format!(
                "\n# {}.\n{} = {}\n",
                info.comment,
                info.key,
                u8::from(self.has(info.feature))
            ));
        }
        text
    }

    /// Returns whether the settings were written.
    pub fn save(self) -> bool {
        path().is_some_and(|path| self.save_unless_unreadable(&path))
    }

    /// Saving over a file that couldn't be read would lose everything in it.
    fn save_unless_unreadable(self, path: &Path) -> bool {
        !UNREADABLE.load(Ordering::Relaxed) && self.save_to(path)
    }

    fn save_to(self, path: &Path) -> bool {
        crate::files::write(path, &self.to_text()).is_ok()
    }
}

/// The settings file is there but couldn't be read the last time it was looked at.
static UNREADABLE: AtomicBool = AtomicBool::new(false);

pub fn path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Limani").join("settings.ini"))
}

/// Signals an event handle whenever something in the settings folder changes.
pub struct SettingsWatch {
    pub event: HANDLE,
}

impl SettingsWatch {
    pub fn new() -> Option<Self> {
        let dir = path()?.parent()?.to_path_buf();
        std::fs::create_dir_all(&dir).ok()?;
        let event = unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(dir.as_path()),
                false,
                FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
            )
        }
        .ok()?;
        Some(Self { event })
    }

    /// Asks for the next change. Each notification fires once, so this runs after every one.
    pub fn arm(&self) {
        unsafe {
            let _ = FindNextChangeNotification(self.event);
        }
    }
}

impl Drop for SettingsWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_had_the_shiba_gets_the_capybara() {
        let old = Settings::parse("buddy = shiba").buddy;
        assert_eq!(old, Settings::parse("buddy = capybara").buddy);
        assert_ne!(old, 0);
    }

    #[test]
    fn a_save_says_whether_it_was_written() {
        let dir = std::env::temp_dir().join(format!("limani-unsaved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.ini");
        assert!(Settings::default().save_to(&file));
        // A file where the folder should be.
        assert!(!Settings::default().save_to(&file.join("settings.ini")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("limani-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_file_with_settings_in_it_is_taken_as_settings() {
        // Anything else would only put every setting back to its default.
        for text in [
            "",
            "hello\nworld = 1\n",
            "# icon_size = 52\n",
            "just some notes",
        ] {
            assert!(Settings::from_file(text).is_none(), "{text:?}");
        }
        assert!(Settings::from_file("icon_size = 48\n").is_some());
        // What is exported comes back whole.
        let mut kept = Settings::default();
        kept.icon_size = 52.0;
        kept.hide_menu_bar = !kept.hide_menu_bar;
        kept.buddy = 3;
        let back = Settings::from_file(&kept.to_text()).unwrap();
        assert!(back == kept);
    }

    #[test]
    fn a_file_saved_as_utf16_keeps_its_settings() {
        let dir = folder("settings-utf16");
        let file = dir.join("settings.ini");
        let text = "icon_size = 61\n";
        let bytes: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        std::fs::write(&file, &bytes).unwrap();
        let settings = Settings::read_from(&file).unwrap();
        assert_eq!(settings.icon_size, 61.0);
        // Reading doesn't write: the file is as it was.
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_are_not_saved_while_the_file_cannot_be_read() {
        let dir = folder("settings-no-save");
        let file = dir.join("settings.ini");
        std::fs::write(&file, "icon_size = 61\n").unwrap();
        UNREADABLE.store(true, Ordering::Relaxed);
        Settings::default().save_unless_unreadable(&file);
        let kept = std::fs::read_to_string(&file).unwrap();
        UNREADABLE.store(false, Ordering::Relaxed);
        assert_eq!(kept, "icon_size = 61\n");
        // Readable again: saved as usual.
        Settings::default().save_unless_unreadable(&file);
        assert_eq!(
            Settings::read_from(&file).unwrap().icon_size,
            Settings::default().icon_size
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_replaced_by_defaults() {
        let dir = folder("settings-unreadable");
        let file = dir.join("settings.ini");
        std::fs::create_dir(&file).unwrap();
        assert!(Settings::read_from(&file).is_none());
        assert!(file.is_dir());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_file_is_made_with_the_defaults() {
        let dir = folder("settings-missing");
        let file = dir.join("settings.ini");
        let settings = Settings::read_from(&file).unwrap();
        assert_eq!(settings.icon_size, Settings::default().icon_size);
        assert!(file.is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_feature_sits_at_its_own_index() {
        for (i, info) in FEATURES.iter().enumerate() {
            assert_eq!(info.feature as usize, i, "{}", info.key);
        }
    }

    #[test]
    fn saved_settings_read_back_the_same() {
        let settings = Settings {
            icon_size: 52.0,
            reveal_delay: 0.4,
            reveal_seconds: 0.5,
            genie_seconds: 1.25,
            magnification: 1.35,
            magnify: false,
            hide_menu_bar: false,
            hide_over_maximized: false,
            bar_over_maximized: false,
            start_at_login: false,
            win_key: WinTap::Spotlight,
            search_engine: SearchEngine::DuckDuckGo,
            spotlight_shortcut: Chord::from_text("Ctrl+Shift+K"),
            dock_on: DockOn::Third,
            dock_side: DockSide::Left,
            features: {
                let mut features = Features::default();
                features.set(Feature::AttentionBounce, false);
                features.set(Feature::MenuBarDate, false);
                features
            },
            corners: [
                Action::Lock,
                Action::Nothing,
                Action::TaskView,
                Action::Spotlight,
            ],
            downloads_view: crate::stack::View::Grid,
            appearance: Appearance::Light,
            accent: Accent::Graphite,
            liquid_glass: LiquidGlass::Tinted,
            highlight: Some(Accent::Pink),
            buddy: 4,
            buddy_colour: Some(Accent::Green),
            buddy_wear: Some(crate::buddy::Wear::Scarf),
            season: 1,
            sidebar: SidebarSize::Large,
            recent_count: 15,
            extras: [
                Shown::Always,
                Shown::WhenActive,
                Shown::Never,
                Shown::Always,
                Shown::Always,
            ],
            controls: Controls::parse("sound, wifi, quick_settings"),
            widgets: Widgets::parse("clock, system"),
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
    }

    #[test]
    fn the_old_screenshot_switch_still_counts() {
        let off = Settings::parse("control_center_screenshot = 0").controls;
        assert!(off.shown().contains(&Kind::QuickSettings));
        assert!(!off.shown().contains(&Kind::Screenshot));
        let chosen = "control_center_screenshot = 0\ncontrol_center = screenshot";
        assert_eq!(Settings::parse(chosen).controls.shown(), [Kind::Screenshot]);
    }

    #[test]
    fn the_menu_bar_follows_the_old_switch_until_it_has_its_own() {
        let old = Settings::parse("hide_over_maximized = 0");
        assert!(!old.hide_over_maximized && !old.bar_over_maximized);
        let own = Settings::parse("hide_over_maximized = 0\nmenu_bar_over_maximized = 1");
        assert!(!own.hide_over_maximized && own.bar_over_maximized);
        let neither = Settings::parse("");
        assert!(neither.hide_over_maximized && neither.bar_over_maximized);
    }

    #[test]
    fn two_switches_make_a_hiding_and_back() {
        for hiding in Hiding::ALL {
            let (always, over) = hiding.switches();
            assert_eq!(Hiding::of(always, over), hiding);
        }
        // Hiding always covers hiding only over maximized apps.
        assert_eq!(Hiding::of(true, true), Hiding::Automatic);
    }

    #[test]
    fn dropped_switches_turned_off_stay_off() {
        let old = "hot_corner_bottom_left = desktop\nrecent_items_count = 10\n";
        let off = Settings::parse(&format!("{old}hot_corners = 0\nrecent_items = 0\n"));
        assert_eq!(off.corners, [Action::Nothing; 4]);
        assert_eq!(off.recent_count, 0);
        let on = Settings::parse(&format!("{old}hot_corners = 1\nrecent_items = 1\n"));
        assert_eq!(on.recent_count, 10);
        assert!(on.corners.contains(&Action::Desktop));
    }

    #[test]
    fn the_old_windows_key_switch_still_counts() {
        assert_eq!(
            Settings::parse("spotlight_win_key = 0").win_key,
            WinTap::Start
        );
        // On was the old default; the new default, Apps, takes its place.
        assert_eq!(
            Settings::parse("spotlight_win_key = 1").win_key,
            WinTap::Apps
        );
        assert_eq!(
            Settings::parse("spotlight_win_key = 0\nwin_key = spotlight").win_key,
            WinTap::Spotlight
        );
        assert_eq!(Settings::parse("").win_key, WinTap::Apps);
        assert_eq!(Settings::parse("").dock_on, DockOn::Pointer);
        let parsed = |text| Settings::parse(text).dock_on;
        assert_eq!(parsed("follow_pointer = 0"), DockOn::Main);
        assert_eq!(parsed("follow_pointer = 1"), DockOn::Pointer);
        assert_eq!(
            parsed("follow_pointer = 0\ndock_screen = every"),
            DockOn::Every
        );
    }

    #[test]
    fn previews_open_for_every_app_several_windows_or_never() {
        let mut features = Features::default();
        assert_eq!(PreviewWhen::of(&features), PreviewWhen::Every);
        for when in PreviewWhen::ALL {
            when.set(&mut features);
            assert_eq!(PreviewWhen::of(&features), when);
        }
        assert!(PreviewWhen::Every.opens(1) && !PreviewWhen::Every.opens(0));
        assert!(!PreviewWhen::Several.opens(1) && PreviewWhen::Several.opens(2));
        assert!(!PreviewWhen::Never.opens(2));
    }

    #[test]
    fn features_are_listed_in_their_own_order() {
        for (i, info) in FEATURES.iter().enumerate() {
            assert_eq!(info.feature as usize, i, "{} is out of place", info.key);
        }
    }

    #[test]
    fn bad_values_fall_back_or_are_clamped() {
        let settings = Settings::parse("icon_size = huge\nmagnification = 9\nother = 1\n");
        assert_eq!(settings.icon_size, Settings::default().icon_size);
        assert_eq!(settings.magnification, MAX_MAGNIFY);
    }

    #[test]
    fn the_search_engine_is_kept_and_a_bad_one_is_ignored() {
        assert_eq!(Settings::default().search_engine, SearchEngine::Automatic);
        for engine in SearchEngine::ALL {
            let text = format!("search_engine = {}", engine.key());
            assert_eq!(Settings::parse(&text).search_engine, engine);
        }
        assert_eq!(
            Settings::parse("search_engine = altavista").search_engine,
            SearchEngine::Automatic
        );
        let saved = Settings {
            search_engine: SearchEngine::Ecosia,
            ..Settings::default()
        };
        assert_eq!(
            Settings::parse(&saved.to_text()).search_engine,
            SearchEngine::Ecosia
        );
    }

    #[test]
    fn the_spotlight_shortcut_is_kept_and_only_safe_ones_count() {
        assert_eq!(Settings::default().spotlight_shortcut, None);
        for text in [
            "Alt+Space",
            "Ctrl+Space",
            "Ctrl+Shift+K",
            "Alt+Shift+4",
            "F5",
            "Ctrl+F12",
        ] {
            let chord = Chord::from_text(text).unwrap();
            assert_eq!(chord.text(), text);
            let saved = Settings {
                spotlight_shortcut: Some(chord),
                ..Settings::default()
            };
            assert_eq!(
                Settings::parse(&saved.to_text()).spotlight_shortcut,
                Some(chord)
            );
        }
        // Keys typing needs, AltGr, Shift alone, Alt+F4 and nonsense are refused.
        for text in [
            "",
            "K",
            "Ctrl+K",
            "Alt+K",
            "Shift+K",
            "Ctrl+Alt+K",
            "Ctrl+Alt+Shift+K",
            "Ctrl+Alt+Space",
            "Shift+Space",
            "Space",
            "Alt+F4",
            "Ctrl+Tab",
            "F13",
            "Ctrl+Shift+Ctrl",
            "Ctrl+K+L",
            "bogus",
        ] {
            assert_eq!(Chord::from_text(text), None, "{text}");
        }
        assert_eq!(
            Chord::from_text("alt + space"),
            Chord::new(0x20, Chord::ALT)
        );
        assert_eq!(
            Settings::parse("spotlight_shortcut = Alt+K").spotlight_shortcut,
            None
        );
    }
}
