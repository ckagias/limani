//! Limani's settings window, after macOS's System Settings: traffic lights and a sidebar of
//! pages with coloured icons on the left, in groups under a search field that finds any setting,
//! and on the right the chosen page, its title beside back and forward arrows above rounded
//! cards of rows. An option that only matters while the switch above it is on folds
//! away while that switch is off. Every change reaches the dock as it's made.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, IntRect, LineCap, LineJoin, LinearGradient,
    Paint, PathBuilder, Pixmap, PixmapPaint, Point, Rect, SpreadMode, Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, ClientToScreen, DIB_RGB_COLORS, EndPaint,
    HDC, InvalidateRect, PAINTSTRUCT, ScreenToClient, SetDIBitsToDevice,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    TrackMouseEvent, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_HOME, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTCAPTION, HTCLIENT, IsIconic, SW_MINIMIZE,
    SW_RESTORE, SW_SHOWNORMAL, ShowWindow, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE,
    WM_CAPTURECHANGED, WM_CHAR, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_PAINT, WM_SHOWWINDOW, WM_SIZE, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
    WNDCLASSEXW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HTMAXBUTTON, IDC_ARROW, IDC_HAND, IDC_IBEAM, IsZoomed, MINMAXINFO, WM_GETMINMAXINFO,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_SETCURSOR,
    WM_SETTINGCHANGE, WS_MAXIMIZEBOX, WS_THICKFRAME,
};
use windows::Win32::UI::WindowsAndMessaging::{SM_CXICON, SM_CXSMICON};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::w;

use crate::corners::Action;
use crate::field::{Change, Field, Place};
use crate::harbour;
use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::settings::{
    Accent, Appearance, Chord, DELAY_RANGE, DockOn, Extra, Feature, GENIE_RANGE, HIGHLIGHTS,
    LiquidGlass, MAGNIFY_RANGE, RECENT_COUNTS, SIZE_RANGE, SLIDE_RANGE, Settings, Shown,
    SidebarSize, highlight_label, recent_label,
};
use crate::settings_scenes::{self, Scene};
use crate::text;
use crate::traffic::{self, Light};

/// What the window shows and changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub settings: Settings,
    /// Windows' taskbar setting "Automatically hide the taskbar", which hides the Dock too.
    pub dock_hides: bool,
}

/// The diagnostics were copied: their button says so until the window closes.
static COPIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Restart was asked for: its button says so while Limani closes.
static RESTARTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// How the window reaches the dock.
pub struct Host {
    pub read: fn() -> Values,
    /// Applies the values; `done` is false while a slider is still being dragged, so the
    /// dock can follow along without saving each step.
    pub apply: fn(&Values, done: bool),
    /// Looks for a newer Limani.
    pub update: fn(),
    /// Looks for one quietly, for a user who has Limani check by itself.
    pub look: fn(),
    /// Closes the Dock and starts it again.
    pub restart: fn(),
    /// Takes on a newly chosen menu bar picture.
    pub mark: fn(),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Control {
    Size,
    /// How large the icons under the pointer grow, or not at all.
    Magnify,
    Login,
    WinKey,
    /// The search engine of Spotlight's web search, chosen from a menu.
    SearchEngine,
    /// The extra shortcut for Spotlight, recorded by pressing the keys.
    SpotlightShortcut,
    /// A feature's on/off switch.
    Feature(Feature),
    /// What a hot corner does, chosen from a menu; its place in `corners::NAMES`.
    Corner(usize),
    /// How the Downloads stack opens, chosen from segments.
    DownloadsView,
    /// A choice shown as small pictures of the screen: the Dock's side, how a window goes
    /// into it, when hovering shows previews, when the Dock and menu bar keep out of the way.
    Scene(Scene),
    /// Which screen the Dock stays on when it stays on one, chosen from segments.
    DockScreen,
    /// How long the pointer waits at the edge before a hidden Dock comes.
    RevealDelay,
    /// How long a hidden Dock takes to slide in.
    RevealSpeed,
    /// How long the genie effect takes.
    GenieSpeed,
    /// Light or dark, chosen from small pictures of each.
    Appearance,
    /// The accent colour, chosen from a row of dots.
    Accent,
    /// The colour behind selected text, chosen from a row of dots: the accent's own, or a colour.
    Highlight,
    /// The four hot corners, as a picture of the screen with a pop-up in each corner.
    Corners,
    /// How the clock reads in the menu bar, with the settings as they are now.
    ClockPreview,
    /// A picture of the screen with the Dock as it is set up now.
    DockPreview,
    /// The menu bar's background, see-through or blurred, chosen from two pictures.
    BarBackground,
    /// How large the sidebar's icons are, chosen from segments.
    SidebarSize,
    /// How many apps and documents Recent Items lists, chosen from a menu.
    RecentCount,
    /// The picture at the menu bar's far left, chosen from a menu.
    MenuBarIcon,
    /// When an extra item shows in the menu bar, chosen from segments.
    BarExtra(Extra),
    /// The button that opens the clock's own page.
    ClockOptions,
    /// Clear or Tinted glass, chosen from a menu.
    LiquidGlass,
    /// The Buddy on the Dock, picked from pictures: off, or one of its characters.
    Buddy,
    /// How the Buddy picked looks: only a picture.
    BuddyPreview,
    /// The colour of its outfit or fur, chosen from dots.
    BuddyColour,
    /// What it wears, chosen from pictures.
    BuddyWear,
    /// The season effect over the screen, picked from pictures.
    Season,
    /// What the season effect shows over while the PC is in use, chosen from segments.
    SeasonOver,
    /// The button that uninstalls Limani.
    Uninstall,
    /// The button that looks for a newer Limani.
    Update,
    /// The button that closes Limani and starts it again.
    Restart,
    /// The button that puts every setting back as it was when Limani was new.
    RestoreDefaults,
    /// The buttons that save the settings to a file of the user's choosing, take them from
    /// one, and copy a report of them for someone helping.
    ExportSettings,
    ImportSettings,
    CopyDiagnostics,
    /// The button that forgets what's been opened from Spotlight and Apps.
    DeleteHistory,
    /// The buttons under Desktop & Dock that open the Shortcuts and Hot Corners pages.
    OpenShortcuts,
    OpenCorners,
}

impl Control {
    fn is_slider(self) -> bool {
        matches!(
            self,
            Control::Size
                | Control::Magnify
                | Control::RevealDelay
                | Control::RevealSpeed
                | Control::GenieSpeed
        )
    }

    /// A pop-up menu of choices.
    fn is_choice(self) -> bool {
        matches!(
            self,
            Control::Corner(_)
                | Control::SearchEngine
                | Control::RecentCount
                | Control::MenuBarIcon
        )
    }

    /// A choice of up to three short names, shown as a row of segments with every option in
    /// view and picked with one click. Longer lists, and menus that do something, stay pop-ups.
    fn is_segmented(self) -> bool {
        matches!(
            self,
            Control::DownloadsView
                | Control::SidebarSize
                | Control::BarExtra(_)
                | Control::WinKey
                | Control::DockScreen
                | Control::SeasonOver
        )
    }

    /// Size and magnification stand side by side, each over its own track, as in System
    /// Settings: 0 is the left half of the row and 1 the right.
    fn half(self) -> Option<usize> {
        match self {
            Control::Size => Some(0),
            Control::Magnify => Some(1),
            _ => None,
        }
    }

    /// Choices laid out as pictures, each picked with one click.
    fn is_picker(self) -> bool {
        matches!(
            self,
            Control::Appearance
                | Control::LiquidGlass
                | Control::Buddy
                | Control::BuddyPreview
                | Control::BuddyColour
                | Control::BuddyWear
                | Control::Season
                | Control::Accent
                | Control::Highlight
                | Control::Corners
                | Control::ClockPreview
                | Control::DockPreview
                | Control::BarBackground
                | Control::Scene(_)
        )
    }

    /// A picture that stands in the middle of its card, wider than a choice's, with no name
    /// beside it.
    fn is_wide(self) -> bool {
        matches!(
            self,
            Control::Corners
                | Control::DockPreview
                | Control::Buddy
                | Control::BuddyPreview
                | Control::Season
        )
    }

    /// A push button.
    fn is_button(self) -> bool {
        matches!(
            self,
            Control::Uninstall
                | Control::Update
                | Control::Restart
                | Control::RestoreDefaults
                | Control::ExportSettings
                | Control::ImportSettings
                | Control::CopyDiagnostics
                | Control::ClockOptions
                | Control::DeleteHistory
                | Control::SpotlightShortcut
                | Control::OpenShortcuts
                | Control::OpenCorners
        )
    }
}

/// The menu bar items that are shown only while `MenuBarStatus` is also on. That feature has
/// no row of its own: an item's checkbox stands for both.
const STATUS_ITEMS: [Feature; 3] = [
    Feature::MenuBarVolume,
    Feature::MenuBarNetwork,
    Feature::MenuBarBattery,
];

/// The icon beside a menu bar item in the list of them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sign {
    Clock,
    ControlCenter,
    Spotlight,
    Sound,
    Network,
    Wifi,
    Battery,
    Charge,
    Language,
    Playing,
    Stats,
    Tray,
    Focus,
    Bluetooth,
    Display,
    Mirroring,
    Timer,
    Applications,
    Gear,
    Folders,
    Documents,
    Calculator,
    Web,
    Start,
    Downloads,
    RecycleBin,
    Recent,
    Group,
    Indicator,
    Badge,
    CustomIcon,
    Shortcut,
    Clipboard,
    Numbers,
    Switcher,
    Cycle,
    ForceQuit,
    Hide,
    QuickLook,
    Screenshot,
}

struct Row {
    control: Control,
    label: &'static str,
    caption: Option<&'static str>,
    /// Words a search finds the row by that its name and explanation don't hold.
    keys: &'static str,
    /// Hangs under the row above, and folds away while what it depends on is off.
    sub: bool,
    /// Makes the row a line of a list, as System Settings' list of menu bar items: a
    /// checkbox in place of a switch, then this icon and the name.
    sign: Option<Sign>,
    /// With a sign: a checkbox before it (a list of items) rather than a switch at the right.
    check: bool,
}

impl Row {
    /// A row for `control`, named `label`.
    const fn new(control: Control, label: &'static str) -> Row {
        Row {
            control,
            label,
            caption: None,
            keys: "",
            sub: false,
            sign: None,
            check: false,
        }
    }

    /// The same row, as a line of a list with `sign` for its icon.
    const fn item(self, sign: Sign) -> Row {
        Row {
            sign: Some(sign),
            check: true,
            ..self
        }
    }

    /// The same row with `sign` for its icon, and its switch at the right as ever.
    const fn icon(self, sign: Sign) -> Row {
        Row {
            sign: Some(sign),
            ..self
        }
    }

    /// The same row with a line of explanation under its name.
    const fn note(self, caption: &'static str) -> Row {
        Row {
            caption: Some(caption),
            ..self
        }
    }

    /// The same row, found by `keys` too.
    const fn keys(self, keys: &'static str) -> Row {
        Row { keys, ..self }
    }

    /// The same row, hanging under the one above it.
    const fn sub(self) -> Row {
        Row { sub: true, ..self }
    }
}

/// A row with a switch for `feature`.
const fn switch(feature: Feature, label: &'static str) -> Row {
    Row::new(Control::Feature(feature), label)
}

/// A rounded panel of rows, with a title above it or none.
struct Card {
    title: Option<&'static str>,
    /// A grey line or two under the title, as System Settings' sections have.
    note: Option<&'static str>,
    /// A card that only says what the page is: an icon, a name and a few words.
    intro: Option<Intro>,
    rows: &'static [Row],
    /// Plain buttons in a line under the page's cards, which lead to other pages.
    buttons: &'static [Control],
}

struct Intro {
    sign: Sign,
    title: &'static str,
    text: &'static str,
}

const fn card(title: &'static str, rows: &'static [Row]) -> Card {
    Card {
        title: Some(title),
        note: None,
        intro: None,
        rows,
        buttons: &[],
    }
}

/// A card with a title and a grey explanation of its section under it.
const fn described(title: &'static str, note: &'static str, rows: &'static [Row]) -> Card {
    Card {
        title: Some(title),
        note: Some(note),
        intro: None,
        rows,
        buttons: &[],
    }
}

const fn untitled(rows: &'static [Row]) -> Card {
    Card {
        title: None,
        note: None,
        intro: None,
        rows,
        buttons: &[],
    }
}

const fn intro(sign: Sign, title: &'static str, text: &'static str) -> Card {
    Card {
        title: None,
        note: None,
        intro: Some(Intro { sign, title, text }),
        rows: &[],
        buttons: &[],
    }
}

/// Buttons under a page's cards, each leading to a page of its own.
const fn footer(buttons: &'static [Control]) -> Card {
    Card {
        title: None,
        note: None,
        intro: None,
        rows: &[],
        buttons,
    }
}

/// The white sign on a page's sidebar tile.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Glyph {
    Paw,
    Dock,
    Windows,
    MenuBar,
    Search,
    Keyboard,
    Corners,
    Gear,
    Appearance,
}

struct Page {
    name: &'static str,
    glyph: Glyph,
    /// The tile's colour at its top and bottom.
    tile: ((u8, u8, u8), (u8, u8, u8)),
    cards: &'static [Card],
}

const PAGES: [Page; 10] = [
    Page {
        name: "General",
        glyph: Glyph::Gear,
        tile: ((161, 161, 166), (110, 110, 115)),
        cards: &[
            // The harbor, with the version and the update check on it.
            untitled(&[Row::new(
                Control::Update,
                concat!("Limani ", env!("CARGO_PKG_VERSION")),
            )]),
            untitled(
                &[
                    switch(Feature::UpdateCheck, "Check for updates automatically")
                        .keys("new version github online"),
                    Row::new(Control::Restart, "Restart Limani"),
                    Row::new(Control::RestoreDefaults, "Restore Defaults"),
                    Row::new(Control::Uninstall, "Uninstall Limani"),
                ],
            ),
            card("Startup", &[Row::new(Control::Login, "Open Limani at login").keys("startup boot start")]),
            card(
                "Backup & Support",
                &[
                    Row::new(Control::ExportSettings, "Export Settings")
                        .keys("backup save copy file ini"),
                    Row::new(Control::ImportSettings, "Import Settings")
                        .keys("restore load backup file ini"),
                    Row::new(Control::CopyDiagnostics, "Diagnostics")
                        .note("Copies the versions, screens and settings to paste when asking for help.")
                        .keys("report bug help support issue"),
                ],
            ),
        ],
    },
    Page {
        name: "Appearance",
        glyph: Glyph::Appearance,
        tile: ((88, 88, 92), (28, 28, 30)),
        cards: &[
            untitled(&[
                Row::new(Control::Appearance, "Appearance"),
                switch(Feature::Glass, "Glass effects").keys("blur transparency translucent"),
                Row::new(Control::LiquidGlass, "Liquid Glass").sub(),
            ]),
            card(
                "Theme",
                &[
                    Row::new(Control::Accent, "Accent color").keys("accent colour"),
                    Row::new(Control::Highlight, "Text highlight color")
                        .keys("text highlight colour"),
                ],
            ),
            described(
                "Seasons",
                "Auto follows the date: spring from March, summer from June, autumn from \
                 September and winter from December.",
                &[
                    Row::new(Control::Season, "Season")
                        .keys("effect snow winter leaves autumn petals spring fireflies summer auto"),
                    switch(Feature::SeasonIdle, "Only when I'm away").keys("idle"),
                    Row::new(Control::SeasonOver, "Show over")
                        .keys("everything desktop small windows maximized"),
                ],
            ),
            card(
                "Windows & Sidebar",
                &[
                    Row::new(Control::SidebarSize, "Sidebar icon size"),
                    switch(
                        Feature::WallpaperTint,
                        "Tint window background with wallpaper color",
                    )
                    .keys("colour"),
                ],
            ),
        ],
    },
    Page {
        name: "Buddy",
        glyph: Glyph::Paw,
        tile: ((76, 201, 214), (22, 140, 170)),
        cards: &[
            untitled(&[Row::new(Control::BuddyPreview, "Buddy preview")]),
            untitled(&[Row::new(Control::Buddy, "Buddy")
                .keys("companion mascot pet character")]),
            card(
                "Make It Yours",
                &[
                    Row::new(Control::BuddyColour, "Color")
                        .keys("colour recolor customize outfit fur"),
                    Row::new(Control::BuddyWear, "Accessory")
                        .keys("accessories hat crown cap sunglasses headphones scarf bow customize"),
                ],
            ),
        ],
    },
    Page {
        name: "Desktop & Dock",
        glyph: Glyph::Dock,
        tile: ((74, 163, 255), (10, 108, 240)),
        cards: &[
            untitled(&[Row::new(Control::DockPreview, "Dock preview")]),
            card(
                "Dock",
                &[
                    Row::new(Control::Size, "Size").keys("bigger smaller large small"),
                    Row::new(Control::Magnify, "Magnification").keys("zoom bigger enlarge"),
                ],
            ),
            card(
                "Position & Minimizing",
                &[
                Row::new(Control::Scene(Scene::DockSide), "Dock position on screen")
                    .keys("left right bottom side edge"),
                Row::new(Control::Scene(Scene::Minimize), "Minimized window animation")
                    .keys("genie scale effect"),
                Row::new(Control::GenieSpeed, "Genie duration").sub(),
                switch(
                    Feature::MinimizedTiles,
                    "Minimize windows into application icon",
                ),
                ],
            ),
            card(
                "Behavior",
                &[
                Row::new(Control::Scene(Scene::DockHiding), "Hide and show the Dock")
                    .keys("automatically auto-hide taskbar maximized"),
                Row::new(Control::RevealDelay, "Show delay").sub(),
                Row::new(Control::RevealSpeed, "Slide-in time").sub(),
                Row::new(Control::Scene(Scene::DockScreen), "Show the Dock on")
                    .keys("display monitor screen pointer every main second third"),
                Row::new(Control::DockScreen, "Screen").sub(),
                switch(Feature::ClickWallpaper, "Click wallpaper to show desktop").note(
                    "Click it again to bring the windows back.",
                ),
                ],
            ),
            card(
                "Icons",
                &[
                    switch(Feature::ShowIndicators, "Show indicators for open applications")
                        .icon(Sign::Indicator),
                    switch(Feature::Badges, "Show badges on icons").icon(Sign::Badge),
                    switch(Feature::CustomIcons, "Show custom icons").icon(Sign::CustomIcon),
                ],
            ),
            card(
                "In the Dock",
                &[
                    switch(Feature::AllApps, "Show the Apps button").icon(Sign::Applications),
                    switch(Feature::StartButton, "Show a Start button").icon(Sign::Start),
                    switch(Feature::ShowDownloads, "Show the Downloads stack")
                        .icon(Sign::Downloads),
                    Row::new(Control::DownloadsView, "Open stacks as").keys("fan grid list"),
                    switch(Feature::ShowRecycleBin, "Show the Recycle Bin")
                        .keys("trash")
                        .icon(Sign::RecycleBin),
                    switch(Feature::RecentApps, "Show recent apps in the Dock")
                        .icon(Sign::Recent),
                    switch(Feature::AppGroups, "Group apps").icon(Sign::Group),
                ],
            ),
            footer(&[Control::OpenShortcuts, Control::OpenCorners]),
        ],
    },
    Page {
        name: "Windows & Animations",
        glyph: Glyph::Windows,
        tile: ((181, 123, 255), (125, 63, 240)),
        cards: &[
            card(
                "Windows",
                &[
                    Row::new(Control::Scene(Scene::Previews), "Show window previews on hover")
                        .keys("thumbnail hover several never"),
                    switch(Feature::PeekPreviews, "Peek at a window from its preview").sub(),
                    switch(Feature::OtherDesktops, "Show windows from other desktops"),
                ],
            ),
            card(
                "Animations",
                &[
                    switch(Feature::LaunchBounce, "Animate opening applications"),
                    switch(
                        Feature::AttentionBounce,
                        "Bounce apps that need your attention",
                    ),
                    switch(Feature::ShakePointer, "Shake the mouse to find the pointer"),
                ],
            ),
        ],
    },
    Page {
        name: "Menu Bar",
        glyph: Glyph::MenuBar,
        tile: ((255, 159, 69), (240, 100, 10)),
        cards: &[
            untitled(&[
                switch(Feature::ShowMenuBar, "Show the menu bar"),
                switch(Feature::MenuBarAllScreens, "Show it on every screen").sub(),
                Row::new(Control::Scene(Scene::BarHiding), "Hide and show the menu bar")
                    .keys("automatically auto-hide maximized"),
                Row::new(Control::BarBackground, "Menu bar background")
                    .keys("blur blurred see-through transparent"),
                Row::new(Control::RecentCount, "Recent documents and applications"),
                Row::new(Control::MenuBarIcon, "Menu bar icon"),
            ]),
            card(
                "Menu Bar Controls",
                &[
                    Row::new(Control::ClockOptions, "Clock").item(Sign::Clock),
                    switch(Feature::ControlCenter, "Control Center")
                        .item(Sign::ControlCenter),
                    switch(Feature::MenuBarSpotlight, "Spotlight")
                        .item(Sign::Spotlight),
                    switch(Feature::MenuBarVolume, "Sound").item(Sign::Sound),
                    switch(Feature::MenuBarNetwork, "Network").item(Sign::Network),
                    switch(Feature::WifiMenu, "Wi-Fi")
                        .item(Sign::Wifi),
                    Row::new(Control::BarExtra(Extra::Focus), "Focus")
                        .item(Sign::Focus),
                    Row::new(Control::BarExtra(Extra::Bluetooth), "Bluetooth")
                        .item(Sign::Bluetooth),
                    Row::new(Control::BarExtra(Extra::Display), "Display")
                        .item(Sign::Display),
                    Row::new(Control::BarExtra(Extra::Mirroring), "Screen Mirroring")
                        .item(Sign::Mirroring),
                    Row::new(Control::BarExtra(Extra::Timer), "Timer")
                        .item(Sign::Timer),
                    switch(Feature::MenuBarBattery, "Battery")
                        .item(Sign::Battery),
                    switch(Feature::MenuBarBatteryPercent, "Show the percentage")
                        .sub(),
                    switch(Feature::MenuBarDeviceBattery, "Bluetooth device battery")
                        .item(Sign::Charge),
                    switch(Feature::MenuBarLanguage, "Text Input")
                        .item(Sign::Language),
                    switch(Feature::NowPlaying, "Now Playing")
                        .item(Sign::Playing),
                    switch(Feature::MusicVisualizer, "Music visualizer")
                        .sub(),
                    switch(Feature::MenuBarStats, "CPU, memory and network")
                        .item(Sign::Stats),
                ],
            ),
            described(
                "Allow in the Menu Bar",
                "Applications can add menu bar items, such as those that run in the background.",
                &[
                    switch(Feature::MenuBarTray, "Apps' tray icons").icon(Sign::Tray),
                    switch(Feature::MenuBarTrayArrow, "Tuck them behind an arrow").sub(),
                ],
            ),
        ],
    },
    Page {
        name: "Spotlight",
        glyph: Glyph::Search,
        tile: ((79, 208, 138), (23, 148, 79)),
        cards: &[
            intro(
                Sign::Spotlight,
                "Spotlight",
                "Spotlight helps you quickly find things on your PC, such as apps, settings and documents, and shows calculations and suggestions from the web.",
            ),
            described(
                "Search Results",
                "Allows content from these to appear in Spotlight.",
                &[
                    switch(Feature::SpotlightApps, "Applications").icon(Sign::Applications),
                    switch(Feature::SpotlightSettings, "Windows Settings").icon(Sign::Gear),
                    switch(Feature::SpotlightFolders, "Folders").icon(Sign::Folders),
                    switch(Feature::SpotlightDocuments, "Documents").icon(Sign::Documents),
                    switch(Feature::SpotlightCalculator, "Calculator").icon(Sign::Calculator),
                    switch(Feature::SpotlightWeb, "Web search").icon(Sign::Web),
                    Row::new(Control::SearchEngine, "Search the web with").sub(),
                ],
            ),
            untitled(&[
                switch(Feature::SpotlightHistory, "Remember what I open"),
                Row::new(Control::DeleteHistory, "Spotlight Search History")
                    .note("Limani keeps on this PC what you open from Spotlight and Apps, to rank it higher. Never what you type."),
                switch(Feature::SpotlightRunAsAdmin, "Run as administrator")
                    .note("Ctrl+Shift+Enter or Ctrl+Shift+click, or right-click a result."),
            ]),
        ],
    },
    Page {
        name: "Shortcuts & Switcher",
        glyph: Glyph::Keyboard,
        tile: ((125, 122, 255), (75, 71, 214)),
        cards: &[
            card(
                "Launch",
                &[
                    switch(Feature::SpotlightWinS, "Spotlight replaces Windows search")
                        .note("Win+S opens Spotlight.")
                        .icon(Sign::Spotlight),
                    Row::new(Control::WinKey, "Windows key")
                        .note("Ctrl+Esc still opens Start.")
                        .keys("opens apps spotlight start menu tap")
                        .icon(Sign::Start),
                    Row::new(Control::SpotlightShortcut, "Extra Spotlight shortcut")
                        .note("Esc cancels, Delete removes it.")
                        .icon(Sign::Shortcut),
                    switch(Feature::ClipboardHistory, "Clipboard history")
                        .note("Ctrl+4 in Spotlight. Passwords are never kept.")
                        .icon(Sign::Clipboard),
                    switch(Feature::NumberHotkeys, "Open Dock apps by number")
                        .note("Win+1 to 9 and Win+0")
                        .icon(Sign::Numbers),
                    switch(Feature::SettingsShortcut, "Open Limani Settings")
                        .note("Win+Shift+D")
                        .keys("preferences options")
                        .icon(Sign::Gear),
                ],
            ),
            card(
                "Switching & Tools",
                &[
                    switch(Feature::AppSwitcher, "App Switcher")
                        .note("Alt+Tab. Games keep Windows' own.")
                        .keys("alt tab switch")
                        .icon(Sign::Switcher),
                    switch(Feature::CycleWindows, "Cycle an app's windows")
                        .note("Alt+`")
                        .icon(Sign::Cycle),
                    switch(Feature::ForceQuitWindow, "Force Quit window")
                        .note("Ctrl+Alt+Esc")
                        .keys("kill task end close frozen")
                        .icon(Sign::ForceQuit),
                    switch(Feature::HideShortcuts, "Hide apps")
                        .note("Win+H and Win+Alt+H. Replaces voice typing's Win+H.")
                        .icon(Sign::Hide),
                    switch(Feature::QuickLook, "Quick Look")
                        .note("Space in File Explorer")
                        .keys("preview peek space")
                        .icon(Sign::QuickLook),
                    switch(Feature::Screenshots, "Screenshots")
                        .note("Win+Shift+3, 4 and 5")
                        .keys("capture snip screen grab")
                        .icon(Sign::Screenshot),
                ],
            ),
        ],
    },
    Page {
        name: "Hot Corners",
        glyph: Glyph::Corners,
        tile: ((255, 107, 138), (224, 36, 79)),
        cards: &[described(
            "Corner Actions",
            "Move the pointer into a corner of the screen to do what you choose here.",
            &[Row::new(Control::Corners, "Hot Corners")
                .keys("top left top right bottom left bottom right corner screen")],
        )],
    },
    // Not in the sidebar: the Clock Options button on Menu Bar leads here.
    Page {
        name: "Clock",
        glyph: Glyph::MenuBar,
        tile: ((255, 159, 69), (240, 100, 10)),
        cards: &[
            untitled(&[Row::new(Control::ClockPreview, "Preview")]),
            untitled(&[
                switch(Feature::MenuBarDate, "Show the date"),
                switch(Feature::ClockWeekday, "Show the day of the week").sub(),
                switch(Feature::ClockSeconds, "Show seconds"),
                switch(Feature::Clock24Hour, "Use a 24-hour clock"),
            ]),
            untitled(&[
                switch(
                    Feature::NotificationCenter,
                    "Clicking the clock opens Notification Center",
                ),
            ]),
        ],
    },
];

/// How many of the pages the sidebar lists: the first ones.
const LISTED: usize = 9;
const MENU_BAR: usize = 5;
const SHORTCUTS: usize = 7;
const CORNERS: usize = 8;
const CLOCK: usize = 9;

/// The page the sidebar lights while `page` is shown.
fn listed(page: usize) -> usize {
    if page == CLOCK { MENU_BAR } else { page }
}

/// The pages that start a group in the sidebar, set apart by a gap, as System Settings' are.
const GROUPS: [usize; 2] = [3, 7];

/// The window's size at 100% scaling.
const WIDTH: f32 = 860.0;
/// The smallest the window can be made, at 100% scaling.
const MIN_SIZE: (f32, f32) = (680.0, 480.0);
/// The widest the cards grow in a wide window; past it they stay centred.
const MAX_COLUMN: f32 = 760.0;
const HEIGHT: f32 = 640.0;
/// The sidebar's width.
const SIDEBAR: f32 = 200.0;
/// The strip along the top that holds the traffic lights and the page's title, and drags
/// the window.
const HEADER: f32 = 52.0;
/// Where the traffic lights' top left is.
const LIGHTS: (f32, f32) = (21.0, 21.0);
/// The sidebar's pages: their height and the space beside them.
const NAV_ROW: f32 = 32.0;
const NAV_PAD: f32 = 16.0;
/// The space right of a sidebar row, and the width of one.
const NAV_END: f32 = 10.0;
const NAV_WIDE: f32 = SIDEBAR - NAV_PAD - NAV_END;
const GROUP_GAP: f32 = 12.0;
/// The search field's height, under the traffic lights.
const SEARCH: f32 = 28.0;
/// Where the list of pages starts, under the search field, and the room kept below it.
const LIST_TOP: f32 = HEADER + SEARCH + 10.0;
const FOOT: f32 = 40.0;
/// The sidebar floats: how far it stands in from the window's edges, and its corners.
const PANEL_INSET: f32 = 8.0;
const PANEL_RADIUS: f32 = 18.0;
/// The corners of a card, and of the pictures that fill one.
const CARD_RADIUS: f32 = 18.0;
/// A setting found by a search: its text size, from one line of its name to the next, and
/// where the name starts in its entry, past the pages' icons.
const FOUND_SIZE: f32 = 12.0;
const FOUND_LINE: f32 = 15.0;
const FOUND_INDENT: f32 = 36.0;
/// Blinks the search field's caret while it's typed in.
/// The what's-new card: its width, the space at its edges, what stands above the
/// highlights (the icon and title), and their text.
const NEWS_WIDTH: f32 = 400.0;
const NEWS_PAD: f32 = 22.0;
const NEWS_HEAD: f32 = 102.0;
const NEWS_TEXT: f32 = 12.5;
const NEWS_LINE: f32 = 17.0;
const NEWS_GAP: f32 = 7.0;
const NEWS_INDENT: f32 = 14.0;
/// Between the highlights and the buttons.
const NEWS_FOOT: f32 = 10.0;

const CARET_TIMER: usize = 1;
/// Moves the clock's preview on, each second, while the clock's page is shown.
const CLOCK_TIMER: usize = 2;
/// Moves the Buddy and the water on, while its page is in front.
const STAGE_TIMER: usize = 3;
const STAGE_MS: u32 = 15;
/// The Buddy's page, its place in `PAGES`.
const BUDDY_PAGE: usize = 2;
/// The height of the Buddy's stage, and of the picture at the top of General.
const STAGE: f32 = 192.0;
const HERO: f32 = 150.0;
/// How far down that picture the button stands, under the name and the version.
const HERO_BUTTON_TOP: f32 = 76.0;
/// The harbor at the sidebar's foot: its height, how far its bottom stands above the
/// window's, and how many of its own pixels from the bottom have something in them.
const SHORE: f32 = 164.0;
const SHORE_FOOT: f32 = 40.0;
const SHORE_HIGH: f32 = 50.0;
/// The page's margin left and right of its cards.
const GUTTER: f32 = 24.0;
/// How far a row's name stands in from its card's edge, and a sub row's.
const INDENT: f32 = 12.0;
const SUB_INDENT: f32 = 32.0;
/// A row's height without a caption; its name and control sit halfway down.
const ROW: f32 = 36.0;
/// From one line of a caption to the next, and the caption's text size.
const CAPTION_LINE: f32 = 15.0;

/// How far the middle of a name and the `lines` of explanation under it lies below the middle
/// of the name's own line: what an icon and the control of a row with an explanation are
/// lowered by, to stand level with all its words, as in System Settings.
fn block_shift(lines: usize, scale: f32) -> f32 {
    if lines == 0 {
        return 0.0;
    }
    (17.0 + CAPTION_LINE * (lines - 1) as f32) / 2.0 * scale
}
const CAPTION_SIZE: f32 = 11.5;
/// The back and forward arrows' capsule: its top and size.
const ARROWS_TOP: f32 = 9.0;
const ARROWS: (f32, f32) = (64.0, 30.0);
/// The controls' sizes.
const SWITCH: (f32, f32) = (36.0, 18.0);
/// In a list of items: the checkbox's side, the icon's, and where the icon and the name
/// stand in from the card's edge.
const CHECK: f32 = 16.0;
const SIGN: f32 = 20.0;
/// The icon on a card that introduces its page.
const INTRO_ICON: f32 = 32.0;
const SIGN_INDENT: f32 = INDENT + CHECK + 10.0;
const ITEM_INDENT: f32 = SIGN_INDENT + SIGN + 8.0;
/// A row with an icon and a switch: the icon stands at the card's edge, then the name.
const ICON_INDENT: f32 = INDENT + SIGN + 8.0;
const SLIDER: (f32, f32) = (256.0, 28.0);
/// The room the slider leaves for its value at its right.
const SLIDER_VALUE: f32 = 52.0;
/// The row of two sliders side by side: the space between them, its height, and where in it
/// the tracks and the marks under them are.
const PAIR_GAP: f32 = 24.0;
const PAIR_ROW: f32 = 68.0;
const PAIR_TRACK: f32 = 34.0;
const PAIR_MARKS: f32 = 54.0;
/// How far along Magnification's track the smallest size is; Off is at its start.
const MAGNIFY_FROM: f32 = 0.2;
/// A slider's knob, shaped as macOS's, and its track's thickness.
const KNOB: (f32, f32) = (20.0, 14.0);
const TRACK: f32 = 6.0;
/// The most room a pop-up takes: its value and chevrons stand at the right of it.
const CHOICE: (f32, f32) = (170.0, 22.0);
/// What a pop-up takes besides its value: the chevrons' disc and the space around the two.
const CHOICE_EXTRA: f32 = 30.0;
const BUTTON: (f32, f32) = (160.0, 22.0);
const OPTIONS_BUTTON: (f32, f32) = (130.0, 22.0);
/// The buttons under a page's cards, and the space between them.
const FOOT_BUTTON: (f32, f32) = (110.0, 22.0);
const FOOT_GAP: f32 = 10.0;

/// The width of the small picture left of a switch that shows what it does, in points, and
/// the gap between the two.
fn chip_width(control: Control) -> Option<f32> {
    let Control::Feature(feature) = control else {
        return None;
    };
    match feature {
        Feature::MusicVisualizer => Some(118.0),
        Feature::MenuBarBatteryPercent
        | Feature::ShakePointer
        | Feature::Glass
        | Feature::WallpaperTint
        | Feature::LaunchBounce
        | Feature::AttentionBounce => Some(62.0),
        _ => None,
    }
}
const CHIP_GAP: f32 = 18.0;

/// Below this card width, in points, a row of pictures stands under its name, not beside it:
/// there isn't room for both, and the name would be cut short.
const STACK_BELOW: f32 = 610.0;

fn stacks(control: Control, card_width: f32, scale: f32) -> bool {
    matches!(
        control,
        Control::Scene(_) | Control::BarBackground | Control::BuddyWear | Control::SeasonOver
    ) && card_width < STACK_BELOW * scale
}

/// What `control` needs that isn't there: a second screen, Windows' transparency. The menu
/// bar's own rows say nothing while the bar is off, as they're dimmed for that.
fn lacks(control: Control, screens: i32, transparent: bool, bar: bool) -> Option<&'static str> {
    match control {
        Control::DockScreen | Control::Scene(Scene::DockScreen) if screens < 2 => {
            Some("Needs a second screen.")
        }
        Control::Feature(Feature::MenuBarAllScreens) if bar && screens < 2 => {
            Some("Needs a second screen.")
        }
        Control::Feature(Feature::Glass) if !transparent => {
            Some("Needs Windows' Transparency effects.")
        }
        _ => None,
    }
}

/// The appearance picker: each choice's cell, the picture in it, and the room above it.
const LOOK_CELL: f32 = 86.0;
const LOOK: (f32, f32) = (64.0, 42.0);
/// The season picker: each choice's cell, the picture in it, and its name, off first.
const SEASON_CELL: f32 = 68.0;
const SEASON: (f32, f32) = (56.0, 40.0);
const SEASON_NAMES: [&str; 6] = ["Off", "Auto", "Spring", "Summer", "Autumn", "Winter"];

/// The Buddy picker: Off and each character, one cell each, and the side of a picture.
const BUDDY_CHOICES: usize = crate::buddy::NAMES.len() + 1;
/// The order the picker shows them in, after Off: the people and the creatures of stories, then
/// the animals. The settings file keeps names, and `NAMES` the order of the art.
const ROSTER: [&str; crate::buddy::NAMES.len()] = [
    "knight",
    "wizard",
    "santa",
    "elf",
    "redhood",
    "dracula",
    "headless",
    "reaper",
    "statue",
    "ghost",
    "diver",
    "robot",
    "mimic",
    "dragon",
    "cerberus",
    "raven",
    "cat",
    "capybara",
    "bunny",
    "otter",
    "axolotl",
    "frog",
    "turtle",
    "penguin",
    "gull",
    "octopus",
    "anglerfish",
];

/// What the `buddy` setting is for the picker's cell `cell`: 0, off, for the first.
fn in_cell(cell: usize) -> u8 {
    cell.checked_sub(1)
        .and_then(|i| {
            let name = ROSTER.get(i)?;
            crate::buddy::NAMES.iter().position(|n| n == name)
        })
        .map_or(0, |index| index as u8 + 1)
}
/// What a Buddy is called in Settings: its name in `buddy::NAMES` with a capital, but for the
/// one whose name there is two words run together. Red Riding Hood in full overflows its cell.
fn buddy_label(name: &str) -> String {
    if name == "redhood" {
        return "Red Hood".to_owned();
    }
    let mut label = name.to_owned();
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}
const BUDDY_CELL: f32 = 60.0;
/// How many sit in a row, and so how many rows there are, and how far one row is from the next.
const BUDDY_PER_ROW: usize = 7;
const BUDDY_ROWS: usize = BUDDY_CHOICES.div_ceil(BUDDY_PER_ROW);
const BUDDY_STRIDE: f32 = 60.0;
/// How far under a Buddy's picture the middle of its name is.
const NAME_UNDER: f32 = 8.0;
/// The corners of what is lit as chosen in the sidebar and on the Buddy's page.
const CHOSEN_ROUND: f32 = 7.0;
/// The top and bottom of what is lit behind a chosen Buddy or accessory, close round what is
/// drawn: a picture's first rows are mostly empty, and the name ends a little under its middle.
fn chosen_span(picture_top: f32, px: u32, s: f32) -> (f32, f32) {
    let tall = (crate::buddy::SIDE * px) as f32;
    let top = picture_top + 3.0 * px as f32 - 3.0 * s;
    (top, picture_top + tall + (NAME_UNDER + 11.0) * s)
}
/// The room around the Buddies in their card.
const ROSTER_PAD: f32 = 4.0;
/// The accessory picker's height.
const WEAR_HIGH: f32 = 62.0;
/// The accessory picker: none and each one, in cells as wide as the Buddies'.
const WEAR_CHOICES: usize = crate::buddy::Wear::ALL.len() + 1;
/// The accent picker: each dot's cell and the dot's radius.
const DOT_CELL: f32 = 28.0;
const DOT: f32 = 8.0;
/// The clock's preview: a strip the size of this, in points.
const CLOCK_PREVIEW: (f32, f32) = (330.0, 36.0);
/// The line under a picker that names what's chosen.
const PICK_NAME: f32 = 16.0;

/// How far a picker's top stands below its row's, and its size.
fn picker(control: Control) -> (f32, f32, f32) {
    match control {
        Control::Appearance => (
            12.0,
            LOOK_CELL * Appearance::ALL.len() as f32,
            LOOK.1 + 6.0 + PICK_NAME,
        ),
        Control::LiquidGlass => (
            12.0,
            LOOK_CELL * LiquidGlass::ALL.len() as f32,
            LOOK.1 + 6.0 + PICK_NAME,
        ),
        // As wide as its card (`picture_width`).
        Control::Buddy => (
            ROSTER_PAD,
            BUDDY_CELL * BUDDY_PER_ROW as f32,
            BUDDY_ROWS as f32 * BUDDY_STRIDE,
        ),
        Control::BuddyPreview => (0.0, BUDDY_CELL * BUDDY_PER_ROW as f32, STAGE),
        Control::BuddyColour => (
            8.0,
            DOT_CELL * crate::buddy::COLOURS.len() as f32,
            2.0 * DOT + 4.0 + PICK_NAME,
        ),
        Control::BuddyWear => (6.0, BUDDY_CELL * WEAR_CHOICES as f32, WEAR_HIGH),
        Control::Season => (
            12.0,
            SEASON_CELL * SEASON_NAMES.len() as f32,
            SEASON.1 + 6.0 + PICK_NAME,
        ),
        Control::Scene(_) => (
            12.0,
            settings_scenes::CELL * Scene::COUNT as f32,
            settings_scenes::PICTURE.1 + 6.0 + PICK_NAME,
        ),
        Control::Highlight => (
            8.0,
            DOT_CELL * HIGHLIGHTS.len() as f32,
            2.0 * DOT + 4.0 + PICK_NAME,
        ),
        Control::Corners => (12.0, settings_scenes::CORNERS.0, settings_scenes::CORNERS.1),
        Control::DockPreview => (
            12.0,
            settings_scenes::DOCK_PREVIEW.0,
            settings_scenes::DOCK_PREVIEW.1,
        ),
        Control::BarBackground => (
            12.0,
            settings_scenes::CELL * 2.0,
            settings_scenes::PICTURE.1 + 6.0 + PICK_NAME,
        ),
        Control::ClockPreview => (10.0, CLOCK_PREVIEW.0, CLOCK_PREVIEW.1),
        _ => (
            8.0,
            DOT_CELL * Accent::ALL.len() as f32,
            2.0 * DOT + 4.0 + PICK_NAME,
        ),
    }
}

/// The four buttons of the hot corners' picture, in the corners' order: top left, top right,
/// bottom left, bottom right. `target` is the picture, whose scale tells the buttons' size.
fn corner_buttons(target: Rect) -> [Rect; 4] {
    let s = target.width() / settings_scenes::CORNERS.0;
    let (w, h) = (
        settings_scenes::CORNER_BUTTON.0 * s,
        settings_scenes::CORNER_BUTTON.1 * s,
    );
    let inset = settings_scenes::CORNER_INSET * s;
    let (left, right) = (target.left() + inset, target.right() - inset - w);
    let top = target.top() + settings_scenes::CORNER_TOP * s;
    let bottom = target.bottom() - inset - h;
    let at = |x: f32, y: f32| Rect::from_xywh(x, y, w, h).unwrap_or(target);
    [
        at(left, top),
        at(right, top),
        at(left, bottom),
        at(right, bottom),
    ]
}

/// The names on a segmented control's segments, in the order of the choices.
fn segments(control: Control) -> Vec<&'static str> {
    match control {
        Control::DownloadsView => crate::stack::View::ALL
            .into_iter()
            .map(crate::stack::View::label)
            .collect(),
        Control::SidebarSize => SidebarSize::ALL
            .into_iter()
            .map(SidebarSize::label)
            .collect(),
        Control::WinKey => crate::settings::WinTap::ALL
            .into_iter()
            .map(crate::settings::WinTap::label)
            .collect(),
        Control::DockScreen => DockOn::fixed_choices(crate::shell::screens().len())
            .iter()
            .map(|screen| screen.label())
            .collect(),
        // Off, then on, of `Feature::SeasonDesktop`.
        Control::SeasonOver => vec!["Everything", "Desktop and small windows"],
        // An item with only one way to show has just its box.
        Control::BarExtra(extra) if extra.choices().len() < 3 => Vec::new(),
        Control::BarExtra(extra) => extra.choices()[1..]
            .iter()
            .map(|shown| match shown {
                Shown::Always => "Always",
                _ => "When Active",
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The room a segment needs for its name, in points, and the segmented control's height.
const SEGMENT_PAD: f32 = 12.0;
const SEGMENT_HEIGHT: f32 = 22.0;
const SEGMENT_MIN: f32 = 52.0;

/// Which of a picker's choices is at `(x, y)`, `target` being where the picker is.
fn option_at(control: Control, target: Rect, x: f32, y: f32) -> Option<usize> {
    if control == Control::Corners {
        return corner_buttons(target)
            .iter()
            .position(|b| x >= b.left() && x < b.right() && y >= b.top() && y < b.bottom());
    }
    let count = match control {
        Control::Appearance => Appearance::ALL.len(),
        Control::LiquidGlass => LiquidGlass::ALL.len(),
        Control::Buddy => BUDDY_CHOICES,
        Control::BuddyColour => crate::buddy::COLOURS.len(),
        Control::BuddyWear => WEAR_CHOICES,
        Control::Season => SEASON_NAMES.len(),
        Control::Scene(_) => Scene::COUNT,
        Control::Accent => Accent::ALL.len(),
        Control::Highlight => HIGHLIGHTS.len(),
        Control::BarBackground => 2,
        c if c.is_segmented() => segments(c).len(),
        _ => return None,
    };
    if x < target.left() || x >= target.right() || y < target.top() || y >= target.bottom() {
        return None;
    }
    if control == Control::Buddy {
        // Several to a row: the cell is a column of this row.
        let cell = target.width() / BUDDY_PER_ROW as f32;
        let column = (((x - target.left()) / cell) as usize).min(BUDDY_PER_ROW - 1);
        let stride = target.height() / BUDDY_ROWS as f32;
        let row = (((y - target.top()) / stride) as usize).min(BUDDY_ROWS - 1);
        let i = row * BUDDY_PER_ROW + column;
        return (i < count).then_some(i);
    }
    let cell = target.width() / count as f32;
    Some((((x - target.left()) / cell) as usize).min(count - 1))
}

/// A small picture of the screen as it looks in dark or light: the menu bar, a window and the
/// Dock on a wallpaper.
fn miniature(s: f32, dark: bool) -> Option<Pixmap> {
    let (w, h) = (LOOK.0 * s, LOOK.1 * s);
    let mut canvas = Pixmap::new(w.round() as u32, h.round() as u32)?;
    let (top, bottom) = if dark {
        ((52, 46, 120), (16, 22, 58))
    } else {
        ((122, 178, 255), (188, 214, 250))
    };
    let shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, h),
        vec![
            GradientStop::new(0.0, rgb(top)),
            GradientStop::new(1.0, rgb(bottom)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    let paint = Paint {
        shader,
        ..Paint::default()
    };
    canvas.fill_shape(&rounded_rect(0.0, 0.0, w, h, 6.0 * s)?, &paint);
    let grey = |v: u8, alpha: u8| Color::from_rgba8(v, v, v, alpha);
    let fill = |canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, colour: Color| {
        crate::render::fill_rounded(canvas, x * s, y * s, w * s, h * s, r * s, colour);
    };
    let (bar, window, line) = if dark {
        (grey(20, 170), grey(40, 255), grey(255, 60))
    } else {
        (grey(255, 190), grey(252, 255), grey(0, 45))
    };
    fill(&mut canvas, 4.0, 3.0, 56.0, 3.5, 1.7, bar);
    fill(&mut canvas, 11.0, 11.0, 42.0, 21.0, 3.0, window);
    for (i, light) in [(255, 95, 87), (254, 188, 46), (40, 200, 64)]
        .into_iter()
        .enumerate()
    {
        let x = (15.0 + 4.5 * i as f32) * s;
        crate::render::circle(&mut canvas, x, 15.0 * s, 1.5 * s, rgb(light));
    }
    let accent = crate::theme::accent(255);
    fill(&mut canvas, 14.0, 19.5, 36.0, 4.0, 1.5, accent);
    fill(&mut canvas, 14.0, 26.0, 28.0, 2.0, 1.0, line);
    fill(&mut canvas, 17.0, 34.5, 30.0, 5.0, 2.0, bar);
    Some(canvas)
}

/// The picture for `look`: following Windows is light on its left half, dark on its right.
fn look_picture(s: f32, look: Appearance) -> Option<Pixmap> {
    let mut picture = miniature(s, look == Appearance::Dark)?;
    if look == Appearance::Auto {
        let dark = miniature(s, true)?;
        let width = picture.width() as usize;
        for (i, (pixel, &other)) in picture
            .pixels_mut()
            .iter_mut()
            .zip(dark.pixels())
            .enumerate()
        {
            if i % width >= width / 2 {
                *pixel = other;
            }
        }
    }
    Some(picture)
}

/// A small picture of a panel of glass over a wallpaper: Clear lets the wallpaper's colours
/// through, Tinted holds them back.
fn glass_picture(s: f32, glass: LiquidGlass) -> Option<Pixmap> {
    let dark = crate::theme::dark();
    let mut canvas = miniature(s, dark)?;
    // Take the window and Dock back off, leaving the wallpaper.
    let (w, h) = (canvas.width() as f32, canvas.height() as f32);
    let (top, bottom) = if dark {
        ((70, 58, 170), (20, 26, 72))
    } else {
        ((110, 170, 255), (190, 150, 230))
    };
    let shader = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, h),
        vec![
            GradientStop::new(0.0, rgb(top)),
            GradientStop::new(1.0, rgb(bottom)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    canvas.fill_shape(
        &rounded_rect(0.0, 0.0, w, h, 6.0 * s)?,
        &Paint {
            shader,
            ..Paint::default()
        },
    );
    // Colours for the glass to show, or hide.
    crate::render::circle(
        &mut canvas,
        20.0 * s,
        29.0 * s,
        9.0 * s,
        Color::from_rgba8(255, 92, 150, 230),
    );
    crate::render::circle(
        &mut canvas,
        46.0 * s,
        15.0 * s,
        8.0 * s,
        Color::from_rgba8(70, 214, 255, 230),
    );
    let (x, y, pw, ph, r) = (9.0 * s, 10.0 * s, 46.0 * s, 22.0 * s, 8.0 * s);
    let fill = match (glass, dark) {
        (LiquidGlass::Clear, true) => Color::from_rgba8(255, 255, 255, 34),
        (LiquidGlass::Clear, false) => Color::from_rgba8(255, 255, 255, 70),
        (LiquidGlass::Tinted, true) => Color::from_rgba8(34, 34, 40, 185),
        (LiquidGlass::Tinted, false) => Color::from_rgba8(248, 248, 250, 195),
    };
    crate::render::fill_rounded(&mut canvas, x, y, pw, ph, r, fill);
    ring(
        &mut canvas,
        x + 0.5,
        y + 0.5,
        pw - 1.0,
        ph - 1.0,
        r,
        1.0,
        Color::from_rgba8(255, 255, 255, 150),
    );
    Some(canvas)
}

/// A ring around a rounded shape, `width` thick.
#[allow(clippy::too_many_arguments)]
fn ring(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, colour: Color) {
    if let Some(shape) = rounded_rect(x, y, w, h, r) {
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        canvas.stroke_shape(&shape, &crate::render::paint(colour), &stroke);
    }
}

/// An accent's dot: its colour, or a wheel of them all for Windows' own.
fn dot(canvas: &mut Pixmap, cx: f32, cy: f32, r: f32, accent: Accent, opacity: f32) {
    let fade = |mut c: Color| {
        c.apply_opacity(opacity);
        c
    };
    if let Some(colour) = accent.colour() {
        crate::render::circle(canvas, cx, cy, r, fade(rgb(colour)));
        return;
    }
    let colours: Vec<_> = Accent::ALL
        .into_iter()
        .filter(|&a| a != Accent::Graphite)
        .filter_map(Accent::colour)
        .collect();
    crate::render::circle(canvas, cx, cy, r, fade(rgb(colours[0])));
    // Each wedge runs to the end of the circle, so no seam shows between two.
    for (i, &colour) in colours.iter().enumerate().skip(1) {
        let from = i as f32 / colours.len() as f32;
        let mut wedge = PathBuilder::new();
        wedge.move_to(cx, cy);
        for step in 0..=32 {
            let turn = from + (1.0 - from) * step as f32 / 32.0;
            let angle = turn * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            wedge.line_to(cx + r * angle.cos(), cy + r * angle.sin());
        }
        wedge.close();
        if let Some(wedge) = wedge.finish() {
            canvas.fill_shape(&wedge, &crate::render::paint(fade(rgb(colour))));
        }
    }
}

/// How far a line of text of `size` pixels is raised so that the middle of its capitals, not
/// of the line's whole height with room for descenders, is level with the middle it's given:
/// that makes it stand level with an icon or a switch beside it.
fn lift(size: f32) -> f32 {
    size * 0.1
}

/// Writes `text` centred on `cx`, kept from running past `limit` on the right.
#[allow(clippy::too_many_arguments)]
fn write_centred(
    canvas: &mut Pixmap,
    text: &str,
    size: f32,
    bold: bool,
    cx: f32,
    mid: f32,
    limit: f32,
    opacity: f32,
) {
    let style = text::Style { size, bold };
    if let Some((glyphs, used)) = render(text, &style, (size * 12.0) as u32) {
        let x = (cx - used as f32 / 2.0).min(limit - used as f32);
        let y = mid - glyphs.height() as f32 / 2.0 - lift(size);
        crate::render::blit_text(canvas, &glyphs, x, y, opacity);
    }
}

/// What a drawn text depends on: the text, its size and weight, its width, and light or dark.
type TextKey = (String, u32, bool, u32, bool);

/// A drawn text and the width it takes; None for one with nothing to draw.
type Drawn = Option<(Rc<Pixmap>, u32)>;

thread_local! {
    /// What each extra menu bar item showed before its box was unticked, to come back when it's
    /// ticked again; Never until one has been unticked.
    static KEPT: Cell<[Shown; 5]> = const { Cell::new([Shown::Never; 5]) };
}

/// What `extra` shows when its box is ticked: what it showed before it was unticked, or its
/// first choice.
fn kept(extra: Extra) -> Shown {
    match KEPT.get()[extra as usize] {
        Shown::Never => extra.choices()[1],
        shown => shown,
    }
}

thread_local! {
    /// The texts the window has drawn, as DirectWrite made them, while it's open: a page
    /// drawn again for each step of a slider would otherwise render every one again.
    static TEXTS: RefCell<HashMap<TextKey, Drawn>> =
        RefCell::new(HashMap::new());
}

/// The most texts kept; more than a page and the sidebar have, so it only fills with searches.
const MOST_TEXTS: usize = 400;

/// `text::render`, from the texts already drawn if it's one of them.
fn render(text: &str, style: &text::Style, max_width: u32) -> Drawn {
    // The pictures are drawn in the colour they'll be shown in, so light and dark differ.
    let key = (
        text.to_owned(),
        style.size.to_bits(),
        style.bold,
        max_width,
        crate::theme::dark(),
    );
    if let Some(found) = TEXTS.with_borrow(|texts| texts.get(&key).cloned()) {
        return found;
    }
    let made = text::render(text, style, max_width)
        .map(|(picture, used)| (Rc::new(cropped(picture, used)), used));
    TEXTS.with_borrow_mut(|texts| {
        if texts.len() >= MOST_TEXTS {
            texts.clear();
        }
        texts.insert(key, made.clone());
    });
    made
}

/// `picture` without most of the clear room right of its text, which takes `used` of it: a
/// drawn text is as wide as the room it was given, often several times the words.
fn cropped(picture: Pixmap, used: u32) -> Pixmap {
    // Two more, for a letter that leans past its place.
    let width = used.saturating_add(2).min(picture.width());
    IntRect::from_xywh(0, 0, width, picture.height())
        .filter(|_| width < picture.width())
        .and_then(|area| picture.clone_rect(area))
        .unwrap_or(picture)
}

type BackdropKey = (u32, u32, bool, (u8, u8, u8));

thread_local! {
    /// The sidebar's shadow and fill as last drawn, while the window is open.
    static BACKDROP: RefCell<Option<(BackdropKey, Pixmap)>> = const { RefCell::new(None) };
}

/// The sidebar's panel for a window `height` high at scale `s`, its shadow round it and clear
/// beyond.
fn backdrop(s: f32, height: f32) -> Option<Pixmap> {
    let (x, y) = (PANEL_INSET * s, PANEL_INSET * s);
    let (w, h) = ((SIDEBAR - PANEL_INSET) * s, height - 2.0 * y);
    let r = PANEL_RADIUS * s;
    // Wide enough for the shadow's outermost ring.
    let across = ((SIDEBAR + 8.0) * s).ceil() as u32;
    let mut picture = Pixmap::new(across, height.round().max(1.0) as u32)?;
    // Its shadow: a few faint rings, one outside the other.
    let dark = crate::theme::dark();
    for ring_at in 0..5 {
        let out = (ring_at as f32 + 0.5) * s;
        let alpha = (5 - ring_at) * if dark { 9 } else { 3 };
        let (wide, high) = (w + 2.0 * out, h + 2.0 * out);
        let (ox, oy) = (x - out, y - out + 2.0 * s);
        let shade = Color::from_rgba8(0, 0, 0, alpha);
        ring(&mut picture, ox, oy, wide, high, r + out, s, shade);
    }
    let panel = rounded_rect(x, y, w, h, r)?;
    picture.fill_shape(&panel, &crate::render::paint(rgb(sidebar_bg())));
    // A little colour falling on it from the top left.
    let tint = |alpha| Color::from_rgba8(90, 90, 190, alpha);
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x + h * 0.12, y + h * 0.45),
        vec![
            GradientStop::new(0.0, tint(if dark { 72 } else { 40 })),
            GradientStop::new(1.0, tint(0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        picture.fill_shape(&panel, &paint);
    }
    Some(picture)
}

/// Sent when the pointer leaves, once asked for with `TrackMouseEvent`.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The same for the parts of the window Windows treats as its frame: here, the green light.
const WM_NCMOUSELEAVE: u32 = 0x02A2;

/// Whether `(x, y)` is on `target`, or close enough around it to count, at scale `s`.
fn grabs(target: &Rect, x: f32, y: f32, s: f32) -> bool {
    let grow = 6.0 * s;
    x >= target.left() - grow
        && x <= target.right() + grow
        && y >= target.top() - grow
        && y <= target.bottom() + grow
}

/// The page's background.
fn content() -> (u8, u8, u8) {
    crate::theme::window(crate::theme::pick((30, 30, 32), (242, 242, 247)))
}

/// The sidebar's background.
fn sidebar_bg() -> (u8, u8, u8) {
    crate::theme::window(crate::theme::pick((37, 37, 40), (232, 232, 237)))
}

/// A card's background: a little lighter than the page in dark, white in light.
fn card_fill() -> Color {
    crate::theme::pick(ink(0.06), Color::WHITE)
}

/// Text, lines and faint fills at `alpha`: white in dark, a near-black in light.
/// `colour` as it looks on the page's background, solid.
fn over_content(colour: Color) -> Color {
    let (r, g, b) = content();
    let a = colour.alpha();
    let mix = |over: f32, under: u8| over * a + f32::from(under) / 255.0 * (1.0 - a);
    Color::from_rgba(
        mix(colour.red(), r),
        mix(colour.green(), g),
        mix(colour.blue(), b),
        1.0,
    )
    .unwrap_or(colour)
}

fn ink(alpha: f32) -> Color {
    crate::theme::ink((alpha * 255.0).round() as u8)
}
const RED: (u8, u8, u8) = (255, 69, 58);

/// White at `alpha` (0 to 1), the way the window draws its lines and fills.
fn white(alpha: f32) -> Color {
    Color::from_rgba8(255, 255, 255, (alpha * 255.0).round() as u8)
}

fn rgb((r, g, b): (u8, u8, u8)) -> Color {
    Color::from_rgba8(r, g, b, 255)
}

/// Wrapped lines, by the text, the width it was given and its size in pixels.
type Wrapped = HashMap<(&'static str, u32, u32), Vec<String>>;

/// A line of the sidebar: a page, or a setting a search found on one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Entry {
    Page(usize),
    Setting(usize, Control),
    /// A newer Limani is out: above the pages, as System Settings says so.
    Update,
}

/// Where a sidebar entry is, `top` counted from the top of the list.
struct Nav {
    entry: Entry,
    top: f32,
    height: f32,
    /// A found setting's name, broken into lines.
    lines: Vec<String>,
}

/// The pages and settings that have every word of `query`, each page before what's found on
/// it, the pages whose name has them all first. A setting is found by its name, explanation and section; its page's name helps, but
/// isn't enough by itself, except for a setting on a page it leads to.
fn matches(query: &str) -> Vec<(Entry, &'static str)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let (mut named, mut others) = (Vec::new(), Vec::new());
    if words.is_empty() {
        return named;
    }
    for (i, page) in PAGES.iter().enumerate().take(LISTED) {
        let name = page.name.to_lowercase();
        let mut rows = Vec::new();
        // A page's own settings, and those on a page it leads to.
        for on in (0..PAGES.len()).filter(|&on| listed(on) == i) {
            let under = PAGES[on].name.to_lowercase();
            for card in PAGES[on].cards {
                for row in card.rows {
                    let text = [
                        card.title.unwrap_or_default(),
                        row.label,
                        row.caption.unwrap_or_default(),
                        row.keys,
                    ]
                    .join(" ")
                    .to_lowercase();
                    // The name of a page led to is enough, as a card's title is.
                    if words
                        .iter()
                        .any(|w| text.contains(w) || (on != i && under.contains(w)))
                        && words
                            .iter()
                            .all(|w| text.contains(w) || name.contains(w) || under.contains(w))
                    {
                        rows.push((Entry::Setting(on, row.control), row.label));
                    }
                }
            }
        }
        let found = if words.iter().all(|w| name.contains(w)) {
            &mut named
        } else if rows.is_empty() {
            continue;
        } else {
            &mut others
        };
        found.push((Entry::Page(i), page.name));
        found.append(&mut rows);
    }
    named.append(&mut others);
    named
}

struct Window {
    hwnd: HWND,
    scale: f32,
    /// The window's size in pixels.
    width: f32,
    height: f32,
    host: Host,
    values: Values,
    /// The page shown, its place in `PAGES`.
    page: usize,
    /// The pages shown since the window opened, for the arrows, and where in them it is.
    history: Vec<usize>,
    at: usize,
    /// The sidebar's search field, and whether it has the keyboard.
    search: Field,
    typing: bool,
    /// What the search found, and which of it was opened last.
    results: Vec<(Entry, &'static str)>,
    picked: Option<usize>,
    /// The row a search led to, lit until something else is done with the page.
    found: Option<Control>,
    /// How far the sidebar's list is scrolled down, in pixels.
    nav_scroll: f32,
    /// Captions already broken into lines, by their width and the scale: wrapping renders
    /// text, too slow to repeat every time the pointer moves.
    wrapped: RefCell<Wrapped>,
    /// The slider being dragged.
    dragging: Option<Control>,
    /// The magnified size when the drag began.
    magnified_before: f32,
    last_live: Instant,
    /// How far the page is scrolled down, in pixels, when it's taller than the window.
    scroll: f32,
    /// A choice's button was pressed: its menu opens once the window isn't borrowed, below
    /// this point on screen.
    choice_menu: Option<(Control, POINT)>,
    /// The shortcut button is waiting for the keys of a new Spotlight shortcut.
    recording: bool,
    /// The key of a system key press (with Alt, or F10) the recorder took: what Windows would
    /// make of it, a menu or a beep, is held back until the key is let go.
    swallowing: Option<u16>,
    /// The window is in front.
    active: bool,
    /// What the pointer is over.
    hover: Hover,
    /// The traffic light being pressed.
    pressed: Option<Light>,
    /// Whether Windows will say when the pointer leaves the inside, and the green light.
    tracking: bool,
    frame_tracking: bool,
    /// The what's-new card is up, over the whole window.
    news: bool,
    /// A newer Limani is known to be out.
    newer: bool,
    /// How far the Buddy's stage has played, in milliseconds.
    stage_ms: u64,
    /// When `stage_ms` was last brought up to date.
    stage_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hover {
    Nothing,
    Lights,
    /// A sidebar entry, its place in the list.
    Entry(usize),
    /// The back arrow, or else the forward one.
    Arrow(bool),
    /// A button or a choice in the page.
    Control(Control),
    /// A button of the what's-new card.
    News(NewsButton),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum NewsButton {
    ReleaseNotes,
    Ok,
}

/// Where the what's-new card and what's on it are.
struct News {
    card: Rect,
    /// Each highlight, broken into lines.
    points: Vec<Vec<String>>,
    more: Rect,
    ok: Rect,
}

/// What a press on the window turned out to need, done once it's no longer borrowed.
enum After {
    Nothing,
    Apply(Values, bool),
    Close,
    Minimize,
    /// The green light: into full screen, or back.
    FullScreen,
    /// The new version's page, in the browser.
    ReleaseNotes,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    /// The page last shown, shown again the next time the window opens.
    static LAST_PAGE: Cell<usize> = const { Cell::new(0) };
    /// Where the window was before it went full screen, while it is.
    static FULL: Cell<Option<RECT>> = const { Cell::new(None) };
}

/// Where a row and its control are. `y` counts from the top of the page's scrolling area.
struct Placed {
    control: Control,
    row: Rect,
    target: Rect,
    /// The row's place in its card: 0 is the first.
    index: usize,
    /// How far the name stands in from the card's edge, at 100%.
    indent: f32,
    sign: Option<Sign>,
    /// The sign has a checkbox before it, in place of a switch.
    check: bool,
    /// How far the sign stands in from the card's edge, at 100%.
    sign_at: f32,
    label: &'static str,
    /// The width the name and caption have, left of the control.
    room: u32,
    /// The caption, broken into lines that fit it.
    lines: Vec<String>,
}

/// A card's panel, and its title's middle if it has one.
struct Panel {
    rect: Rect,
    title: Option<(&'static str, f32)>,
    /// The title's explanation, in lines.
    note: Vec<String>,
    intro: Option<IntroLaid>,
}

struct IntroLaid {
    sign: Sign,
    title: &'static str,
    lines: Vec<String>,
    room: u32,
}

struct Laid {
    rows: Vec<Placed>,
    panels: Vec<Panel>,
    /// The bottom of the page.
    bottom: f32,
}

/// Shows `values` in the window if it's open, after the settings changed elsewhere (the file
/// was edited, or the Dock was resized by its divider).
pub fn show_values(values: Values) {
    WINDOW.with(|w| {
        if let Ok(mut w) = w.try_borrow_mut()
            && let Some(w) = w.as_mut()
            && w.values != values
        {
            w.values = values;
            w.clamp_scroll();
            w.redraw();
        }
    });
    retint(false);
}

/// Whether the settings window is open.
pub fn is_open() -> bool {
    WINDOW.with(|w| w.try_borrow().is_ok_and(|w| w.is_some()))
}

/// Shows or drops the sidebar's line for a newer Limani, once a check has ended.
pub fn update_checked() {
    WINDOW.with(|w| {
        if let Ok(mut w) = w.try_borrow_mut()
            && let Some(w) = w.as_mut()
        {
            w.newer = crate::update::available();
            w.unhover_list();
            w.clamp_scroll();
            w.redraw();
        }
    });
}

/// Draws the window again if it's open, after something besides the settings changed.
pub fn redraw() {
    WINDOW.with(|w| {
        if let Ok(w) = w.try_borrow()
            && let Some(w) = w.as_ref()
        {
            w.redraw();
        }
    });
}

/// Takes the wallpaper's colour behind the window into its background, or lets go of it
/// with the switch off. `again` reads the wallpaper anew.
pub fn retint(again: bool) {
    let Some((hwnd, on)) = WINDOW.with(|w| {
        let w = w.try_borrow().ok()?;
        let w = w.as_ref()?;
        Some((w.hwnd, w.values.settings.has(Feature::WallpaperTint)))
    }) else {
        return;
    };
    if on && !again && crate::theme::has_tint() {
        return;
    }
    let colour = on
        .then(|| crate::lens::wallpaper_colour(crate::shell::screen_of(hwnd).monitor))
        .flatten();
    if crate::theme::set_tint(colour) {
        redraw();
    }
}

/// Opens the settings window, or brings it forward if it's open.
pub fn open(host: Host) {
    let open = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = open {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
        }
        crate::running::activate(hwnd);
        return;
    }
    register_class();
    let scale = crate::shell::primary_scale();
    let screen = crate::shell::primary_screen().work;
    let width = (WIDTH * scale).round() as i32;
    // Taller than the screen allows, the page scrolls.
    let height =
        ((HEIGHT * scale).round() as i32).min(((screen.bottom - screen.top) as f32 * 0.85) as i32);
    let x = screen.left + (screen.right - screen.left - width) / 2;
    let y = screen.top + (screen.bottom - screen.top - height) / 3;
    // A captioned window, so it has Windows' shadow, a taskbar button and minimizes; its
    // whole inside is drawn by Limani, the caption included (`WM_NCCALCSIZE`).
    let style =
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("LimaniSettings"),
            w!("Limani Settings"),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }) else {
        return;
    };
    unsafe {
        // Dark edges, and round corners on Windows 11, as a macOS window has.
        let dark = windows::core::BOOL::from(true);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        let round: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
    }
    let values = (host.read)();
    if values.settings.has(Feature::UpdateCheck) {
        (host.look)();
    }
    let page = LAST_PAGE.get().min(PAGES.len() - 1);
    WINDOW.with_borrow_mut(|w| {
        *w = Some(Window {
            hwnd,
            scale,
            width: width as f32,
            height: height as f32,
            host,
            values,
            page,
            history: vec![page],
            at: 0,
            // No caret until the field has the keyboard.
            search: {
                let mut search = Field::default();
                search.caret_on = false;
                search
            },
            typing: false,
            results: Vec::new(),
            picked: None,
            found: None,
            nav_scroll: 0.0,
            wrapped: RefCell::default(),
            dragging: None,
            magnified_before: values.settings.magnification,
            last_live: Instant::now(),
            scroll: 0.0,
            choice_menu: None,
            recording: false,
            swallowing: None,
            active: true,
            hover: Hover::Nothing,
            pressed: None,
            tracking: false,
            frame_tracking: false,
            news: crate::whats_new::take(),
            newer: crate::update::available(),
            stage_ms: 0,
            stage_at: Instant::now(),
        })
    });
    retint(true);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    // A plain request is ignored after a keyboard shortcut, whose keys went to another app.
    crate::running::activate(hwnd);
    // Windows may leave another app in front: then the stage waits until this one is.
    WINDOW.with_borrow_mut(|w| {
        if let Some(w) = w.as_mut() {
            w.active = unsafe { GetForegroundWindow() } == hwnd;
            w.stir();
        }
    });
}

impl Window {
    /// What a row needs that this PC lacks, in words for its explanation. A row that waits
    /// on another switch has no such reason: it folds away instead.
    fn lacks(&self, control: Control) -> Option<&'static str> {
        if control == Control::RestoreDefaults
            && self.values.settings == Settings::default()
            && !crate::custom_icons::has(crate::custom_icons::MENU_BAR_MARK)
        {
            return Some("Every setting is already as it was.");
        }
        lacks(
            control,
            crate::devices::screens(),
            crate::glass::transparent(),
            self.values.settings.features.has(Feature::ShowMenuBar),
        )
    }

    fn enabled(&self, control: Control) -> bool {
        let features = &self.values.settings.features;
        let bar = features.has(Feature::ShowMenuBar);
        if self.lacks(control).is_some() {
            return false;
        }
        match control {
            Control::Feature(Feature::MenuBarAllScreens) => bar,
            Control::Feature(Feature::PeekPreviews) => features.has(Feature::ShowPreviews),
            Control::GenieSpeed => features.has(Feature::Genie),
            Control::DockScreen => self.values.settings.dock_on.fixed().is_some(),
            Control::Scene(Scene::BarHiding)
            | Control::Feature(
                Feature::MenuBarTray
                | Feature::MenuBarDate
                | Feature::ClockSeconds
                | Feature::Clock24Hour
                | Feature::NowPlaying
                | Feature::MenuBarStats
                | Feature::MenuBarDeviceBattery
                | Feature::MenuBarLanguage
                | Feature::ControlCenter
                | Feature::MenuBarSpotlight
                | Feature::NotificationCenter,
            ) => bar,
            Control::SearchEngine => features.has(Feature::SpotlightWeb),
            Control::Feature(Feature::ClockWeekday) => bar && features.has(Feature::MenuBarDate),
            Control::Feature(Feature::MusicVisualizer) => bar && features.has(Feature::NowPlaying),
            Control::Feature(Feature::MenuBarTrayArrow) => {
                bar && features.has(Feature::MenuBarTray)
            }
            Control::ClockOptions => bar,
            Control::Feature(feature) if STATUS_ITEMS.contains(&feature) => bar,
            Control::Feature(Feature::MenuBarBatteryPercent) => {
                bar && features.has(Feature::MenuBarStatus) && features.has(Feature::MenuBarBattery)
            }
            Control::Feature(Feature::WifiMenu) => {
                bar && features.has(Feature::MenuBarStatus) && features.has(Feature::MenuBarNetwork)
            }
            // Without glass the bar is solid either way.
            Control::BarBackground => bar && features.has(Feature::Glass),
            Control::Feature(Feature::SeasonIdle) => self.values.settings.season > 0,
            Control::BuddyColour | Control::BuddyWear => self.values.settings.buddy > 0,
            // Left for when the PC is alone, there's nothing on screen to keep clear of.
            Control::SeasonOver => {
                self.values.settings.season > 0 && !features.has(Feature::SeasonIdle)
            }
            Control::RevealDelay | Control::RevealSpeed => {
                self.values.dock_hides || self.values.settings.hide_over_maximized
            }
            Control::BarExtra(_) => features.has(Feature::ShowMenuBar),
            Control::RecentCount | Control::MenuBarIcon => features.has(Feature::ShowMenuBar),
            Control::LiquidGlass => features.has(Feature::Glass) && crate::glass::transparent(),
            Control::Update => !crate::update::busy(),
            Control::DeleteHistory => crate::search::has_history(),
            Control::Restart => !RESTARTING.load(std::sync::atomic::Ordering::Relaxed),
            Control::RestoreDefaults => {
                self.values.settings != Settings::default()
                    || crate::custom_icons::has(crate::custom_icons::MENU_BAR_MARK)
            }
            _ => true,
        }
    }

    /// `caption` in lines no wider than `room`.
    fn wrapped(&self, caption: &'static str, room: u32) -> Vec<String> {
        self.broken(caption, CAPTION_SIZE, room)
    }

    /// `words` in lines no wider than `room` at text size `size`.
    fn broken(&self, words: &'static str, size: f32, room: u32) -> Vec<String> {
        let size = size * self.scale;
        let key = (words, room, size.to_bits());
        if let Some(lines) = self.wrapped.borrow().get(&key) {
            return lines.clone();
        }
        let style = text::Style { size, bold: false };
        let lines = crate::dialog::wrap(words, &style, room);
        let mut cache = self.wrapped.borrow_mut();
        // Dragging an edge asks for a new width at every step.
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(key, lines.clone());
        lines
    }

    /// Places the page's cards, rows and controls, leaving out sub rows that are folded away.
    fn layout(&self) -> Laid {
        let s = self.scale;
        let (left, right) = self.column();
        let mut y = 4.0 * s;
        let mut rows = Vec::new();
        let mut panels: Vec<Panel> = Vec::new();
        for card in PAGES[self.page].cards {
            let mut note = Vec::new();
            let title = card.title.map(|title| {
                // A new section stands a little further from the one above.
                if !panels.is_empty() {
                    y += 6.0 * s;
                }
                let mid = y + 10.0 * s;
                y += 28.0 * s;
                if let Some(text) = card.note {
                    let room = (right - left - 2.0 * INDENT * s).max(1.0) as u32;
                    note = self.wrapped(text, room);
                    y += (CAPTION_LINE * note.len() as f32 - 3.0) * s;
                }
                (title, mid)
            });
            let top = y;
            if let Some(intro) = &card.intro {
                let room = (right - left - (2.0 * INDENT + INTRO_ICON + 12.0) * s).max(1.0) as u32;
                let lines = self.wrapped(intro.text, room);
                let h = (ROW - 3.0 + CAPTION_LINE * lines.len() as f32) * s;
                if !panels.is_empty() {
                    y += 6.0 * s;
                }
                let top = y;
                y += h;
                panels.push(Panel {
                    rect: Rect::from_ltrb(left, top, right, y).unwrap(),
                    title: None,
                    note: Vec::new(),
                    intro: Some(IntroLaid {
                        sign: intro.sign,
                        title: intro.title,
                        lines,
                        room,
                    }),
                });
                y += 10.0 * s;
                continue;
            }
            if !card.buttons.is_empty() {
                let (w, h) = (FOOT_BUTTON.0 * s, FOOT_BUTTON.1 * s);
                let count = card.buttons.len() as f32;
                let mut x = right - count * w - (count - 1.0) * FOOT_GAP * s;
                for &control in card.buttons {
                    let target = Rect::from_xywh(x, y + 3.0 * s, w, h).unwrap();
                    rows.push(Placed {
                        control,
                        row: target,
                        target,
                        index: 0,
                        indent: INDENT,
                        sign: None,
                        check: false,
                        sign_at: 0.0,
                        label: "",
                        room: 0,
                        lines: Vec::new(),
                    });
                    x += w + FOOT_GAP * s;
                }
                y += h + 14.0 * s;
                continue;
            }
            let mut index = 0;
            let mut parent_name: Option<f32> = None;
            for row in card.rows {
                // A row that lacks something stays, dimmed, to say what.
                let lacks = self.lacks(row.control);
                if row.sub && lacks.is_none() && !self.enabled(row.control) {
                    continue;
                }
                if let Some(half) = row.control.half() {
                    let width = (right - left - (2.0 * INDENT + PAIR_GAP) * s) / 2.0;
                    let x = left + INDENT * s + half as f32 * (width + PAIR_GAP * s);
                    let (h, high) = (PAIR_ROW * s, SLIDER.1 * s);
                    let top = y + PAIR_TRACK * s - high / 2.0;
                    rows.push(Placed {
                        control: row.control,
                        row: Rect::from_ltrb(left, y, right, y + h).unwrap(),
                        target: Rect::from_xywh(x, top, width, high).unwrap(),
                        index,
                        indent: INDENT,
                        sign: None,
                        check: false,
                        sign_at: 0.0,
                        label: row.label,
                        room: width as u32,
                        lines: Vec::new(),
                    });
                    // The right half ends the row.
                    if half == 1 {
                        index += 1;
                        y += h;
                    }
                    continue;
                }
                if row.control == Control::Update {
                    let h = HERO * s;
                    let w = BUTTON.0 * s;
                    let x = ((left + right - w) / 2.0).round();
                    let target =
                        Rect::from_xywh(x, y + HERO_BUTTON_TOP * s, w, BUTTON.1 * s).unwrap();
                    rows.push(Placed {
                        control: row.control,
                        row: Rect::from_ltrb(left, y, right, y + h).unwrap(),
                        target,
                        index,
                        indent: INDENT,
                        sign: None,
                        check: false,
                        sign_at: 0.0,
                        label: row.label,
                        room: (right - x).max(1.0) as u32,
                        lines: Vec::new(),
                    });
                    index += 1;
                    y += h;
                    continue;
                }
                // The control stays level with the name, however long the caption.
                let mid = y + ROW / 2.0 * s;
                let end = right - INDENT * s;
                let target = |(w, h): (f32, f32)| {
                    Rect::from_xywh(end - w * s, mid - h * s / 2.0, w * s, h * s).unwrap()
                };
                let stacked = stacks(row.control, right - left, s);
                let target = if row.control.is_picker() {
                    let (above, w, h) = picker(row.control);
                    // The Buddy's stage and the Buddies fill their card.
                    let w = match row.control {
                        Control::BuddyPreview => (right - left) / s,
                        Control::Buddy => (right - left) / s - 2.0 * ROSTER_PAD,
                        _ => w,
                    };
                    // The hot corners' picture stands in the middle of the card, and so do
                    // pictures with no room beside their name, under it.
                    let x = if row.control.is_wide() || stacked {
                        left + (right - left - w * s) / 2.0
                    } else {
                        end - w * s
                    };
                    let top = if stacked {
                        y + (ROW - 4.0) * s
                    } else {
                        y + above * s
                    };
                    Rect::from_xywh(x, top, w * s, h * s).unwrap()
                } else if row.control.is_slider() {
                    // The track, leaving room at its right for the value.
                    let (w, h) = SLIDER;
                    Rect::from_xywh(
                        end - w * s,
                        mid - h * s / 2.0,
                        (w - SLIDER_VALUE) * s,
                        h * s,
                    )
                    .unwrap()
                } else if row.control.is_segmented() {
                    // Every segment as wide as the longest name, and all in view.
                    let (w, h) = self.segmented_size(row.control);
                    if stacked {
                        // In the middle of the card, under its name.
                        let x = left + (right - left - w * s) / 2.0;
                        Rect::from_xywh(x, y + (ROW - 4.0) * s, w * s, h * s).unwrap()
                    } else {
                        target((w, h))
                    }
                } else if let Some(value) = self.chosen(row.control) {
                    // Only as wide as what's drawn: the value, the chevrons and the wash.
                    let style = text::Style {
                        size: 13.0 * s,
                        bold: false,
                    };
                    let most = (CHOICE.0 - CHOICE_EXTRA) * s;
                    let used = render(value, &style, most as u32).map_or(0, |(_, w)| w);
                    target((used as f32 / s + CHOICE_EXTRA, CHOICE.1))
                } else if row.control == Control::ClockOptions {
                    target(OPTIONS_BUTTON)
                } else if row.control.is_button() {
                    target(BUTTON)
                } else if row.check {
                    let side = CHECK * s;
                    Rect::from_xywh(left + INDENT * s, mid - side / 2.0, side, side).unwrap()
                } else {
                    target(SWITCH)
                };
                let indent = match (row.sign, row.check, row.sub) {
                    (Some(_), true, _) => ITEM_INDENT,
                    (Some(_), false, _) => ICON_INDENT,
                    // Under a row with an icon, a step in from its name.
                    (None, _, true) => {
                        parent_name.map_or(SUB_INDENT, |at| at + SUB_INDENT - INDENT)
                    }
                    (None, _, false) => INDENT,
                };
                if !row.sub {
                    parent_name = row.sign.map(|_| indent);
                }
                // A caption doesn't rewrap when a pop-up's value changes its width.
                let edge = if row.control.is_choice() {
                    end - CHOICE.0 * s
                } else if stacked {
                    right
                } else if target.left() < left + indent * s {
                    // A checkbox is left of the name, which then has the rest of the row.
                    right
                } else {
                    target.left() - chip_width(row.control).map_or(0.0, |w| (w + CHIP_GAP) * s)
                };
                let room = (edge - left - indent * s - 16.0 * s).max(1.0) as u32;
                let said = match row.control {
                    Control::Update => crate::update::note(),
                    // Says why some of the accessories are greyed out.
                    Control::BuddyWear if !(1..WEAR_CHOICES).all(|i| self.wearable(i)) => {
                        Some("Its own hat leaves room for sunglasses and a scarf.")
                    }
                    _ => None,
                };
                let lines = lacks
                    .or(said)
                    .or(row.caption)
                    .map(|caption| self.wrapped(caption, room))
                    .unwrap_or_default();
                let text = if lines.is_empty() {
                    ROW
                } else {
                    ROW - 3.0 + CAPTION_LINE * lines.len() as f32
                };
                // A picker is taller than a line of text.
                let h = if row.control.is_picker() {
                    let (above, _, h) = picker(row.control);
                    if stacked {
                        text - 4.0 + h + above
                    } else {
                        text.max(2.0 * above + h)
                    }
                } else if stacked {
                    // Segments under their name, with the same room below them.
                    text + SEGMENT_HEIGHT + 8.0
                } else {
                    text
                } * s;
                // A control stands level with the middle of the words, name and explanation both.
                let target = if !lines.is_empty()
                    && !row.check
                    && !row.control.is_picker()
                    && !row.control.is_slider()
                    && !stacked
                {
                    let level = block_shift(lines.len(), s);
                    Rect::from_xywh(
                        target.left(),
                        target.top() + level,
                        target.width(),
                        target.height(),
                    )
                    .unwrap()
                } else if stacked {
                    // Pictures under their name stand under its explanation too.
                    Rect::from_xywh(
                        target.left(),
                        target.top() + (text - ROW) * s,
                        target.width(),
                        target.height(),
                    )
                    .unwrap()
                } else {
                    target
                };
                rows.push(Placed {
                    control: row.control,
                    row: Rect::from_ltrb(left, y, right, y + h).unwrap(),
                    target,
                    index,
                    indent,
                    sign: row.sign,
                    check: row.check,
                    sign_at: if row.check { SIGN_INDENT } else { INDENT },
                    label: row.label,
                    room,
                    lines,
                });
                index += 1;
                y += h;
            }
            if index > 0 {
                panels.push(Panel {
                    rect: Rect::from_ltrb(left, top, right, y).unwrap(),
                    title,
                    note,
                    intro: None,
                });
            }
            y += 10.0 * s;
        }
        Laid {
            rows,
            panels,
            bottom: y + 12.0 * s,
        }
    }

    /// Where the cards' left and right edges are: the page's width less its margins, and
    /// centred no wider than `MAX_COLUMN`.
    fn column(&self) -> (f32, f32) {
        let s = self.scale;
        let room = self.width - SIDEBAR * s;
        let width = (room - 2.0 * GUTTER * s).min(MAX_COLUMN * s).max(1.0);
        let left = SIDEBAR * s + (room - width) / 2.0;
        (left, left + width)
    }

    /// The height of the page's scrolling area.
    fn view_height(&self) -> f32 {
        self.height - HEADER * self.scale
    }

    fn clamp_scroll(&mut self) {
        let most = (self.layout().bottom - self.view_height()).max(0.0);
        self.scroll = self.scroll.clamp(0.0, most);
        let most = (self.nav_height() - self.list_height()).max(0.0);
        self.nav_scroll = self.nav_scroll.clamp(0.0, most);
    }

    /// Goes to `page`, forgetting the pages the forward arrow led to.
    fn show_page(&mut self, page: usize) {
        let page = page.min(PAGES.len() - 1);
        if page != self.page {
            self.history.truncate(self.at + 1);
            self.history.push(page);
            self.at += 1;
            self.turn_to(page);
        }
    }

    /// Whether the back arrow, or else the forward one, has a page to go to.
    fn can_go(&self, back: bool) -> bool {
        if back {
            self.at > 0
        } else {
            self.at + 1 < self.history.len()
        }
    }

    fn go(&mut self, back: bool) {
        if self.can_go(back) {
            self.at = if back { self.at - 1 } else { self.at + 1 };
            self.turn_to(self.history[self.at]);
        }
    }

    fn turn_to(&mut self, page: usize) {
        self.page = page;
        self.scroll = 0.0;
        self.dragging = None;
        self.found = None;
        self.picked = None;
        LAST_PAGE.set(listed(page));
        // Only the page in front keeps its texts: every page's at once would be megabytes.
        TEXTS.with_borrow_mut(HashMap::clear);
        if page == CLOCK {
            crate::win::start_timer(self.hwnd, CLOCK_TIMER, 1000);
        } else {
            crate::win::stop_timer(self.hwnd, CLOCK_TIMER);
        }
        self.stir();
        self.redraw();
    }

    /// Runs the stage's timer while the Buddy's page is in front, unless Windows' animation
    /// effects are off, and stops it otherwise.
    fn stir(&self) {
        // The tests' window has no handle.
        if self.hwnd.is_invalid() {
            return;
        }
        if self.page == BUDDY_PAGE && self.active && animations() {
            crate::win::start_timer(self.hwnd, STAGE_TIMER, STAGE_MS);
        } else {
            crate::win::stop_timer(self.hwnd, STAGE_TIMER);
        }
    }

    /// Moves the stage on by the time that has passed: Windows' timers run late by what they
    /// like, so counting them would slow the stroll. A long gap, as after another app was in
    /// front, counts for little.
    fn tick_stage(&mut self) {
        let most = Duration::from_millis(100);
        let passed = self.stage_at.elapsed();
        if passed > most {
            self.stage_at = Instant::now();
            self.stage_ms += most.as_millis() as u64;
        } else {
            // Whole milliseconds, what is left of one kept for the next.
            let ms = passed.as_millis() as u64;
            self.stage_at += Duration::from_millis(ms);
            self.stage_ms += ms;
        }
    }

    /// Where the stage is on the window, in whole pixels: left, top, width and height.
    fn stage_place(&self) -> Option<(i32, i32, u32, u32)> {
        if self.page != BUDDY_PAGE {
            return None;
        }
        let laid = self.layout();
        let stage = laid
            .rows
            .iter()
            .find(|p| p.control == Control::BuddyPreview)?;
        let top = HEADER * self.scale - self.scroll + stage.target.top();
        Some((
            stage.target.left().round() as i32,
            top.round() as i32,
            stage.target.width().round() as u32,
            stage.target.height().round() as u32,
        ))
    }

    /// The arrow at `(x, y)`: the back one (`true`) or the forward one.
    fn arrow_at(&self, x: f32, y: f32) -> Option<bool> {
        let s = self.scale;
        let (left, _) = self.column();
        let (w, h) = (ARROWS.0 * s, ARROWS.1 * s);
        let inside = x >= left && x < left + w && y >= ARROWS_TOP * s && y < ARROWS_TOP * s + h;
        inside.then(|| x < left + w / 2.0)
    }

    /// Whether the sidebar lists what a search found, not the pages.
    fn searching(&self) -> bool {
        !self.search.query.trim().is_empty()
    }

    /// The sidebar's list: the pages in their groups, or what the search found.
    fn nav(&self) -> Vec<Nav> {
        let s = self.scale;
        let searching = self.searching();
        let entries: Vec<(Entry, &'static str)> = if searching {
            self.results.clone()
        } else {
            let update = (self.newer && self.values.settings.has(Feature::UpdateCheck))
                .then_some((Entry::Update, "Update Available"));
            update
                .into_iter()
                .chain((0..LISTED).map(|i| (Entry::Page(i), PAGES[i].name)))
                .collect()
        };
        let room = ((NAV_WIDE - FOUND_INDENT - 8.0) * s) as u32;
        let mut top = 0.0;
        entries
            .into_iter()
            .map(|(entry, name)| {
                let (lines, height) = match entry {
                    Entry::Page(i) => {
                        let apart = if searching {
                            top > 0.0
                        } else {
                            // The first page too, under the line for a newer Limani.
                            GROUPS.contains(&i) || (i == 0 && top > 0.0)
                        };
                        if apart {
                            top += if searching { 6.0 } else { GROUP_GAP } * s;
                        }
                        (Vec::new(), self.sidebar_look().0 * s)
                    }
                    Entry::Setting(..) => {
                        let lines = self.broken(name, FOUND_SIZE, room);
                        let height = (10.0 + FOUND_LINE * lines.len() as f32) * s;
                        (lines, height)
                    }
                    Entry::Update => (Vec::new(), self.sidebar_look().0 * s),
                };
                let nav = Nav {
                    entry,
                    top,
                    height,
                    lines,
                };
                top += height;
                nav
            })
            .collect()
    }

    /// The sidebar's rows at the chosen icon size: a row's height, its tile's side and the
    /// size of its name.
    fn sidebar_look(&self) -> (f32, f32, f32) {
        match self.values.settings.sidebar {
            SidebarSize::Small => (28.0, 18.0, 12.0),
            SidebarSize::Medium => (NAV_ROW, 22.0, 13.0),
            SidebarSize::Large => (38.0, 28.0, 14.5),
        }
    }

    fn nav_height(&self) -> f32 {
        self.nav().last().map_or(0.0, |n| n.top + n.height)
    }

    /// The height the sidebar's list shows in.
    fn list_height(&self) -> f32 {
        self.height - (LIST_TOP + FOOT) * self.scale
    }

    /// The sidebar entry at `(x, y)`, its place in the list.
    fn entry_at(&self, x: f32, y: f32) -> Option<usize> {
        let s = self.scale;
        if x < NAV_PAD * s
            || x > (SIDEBAR - NAV_END) * s
            || y < LIST_TOP * s
            || y >= LIST_TOP * s + self.list_height()
        {
            return None;
        }
        let y = y - LIST_TOP * s + self.nav_scroll;
        self.nav()
            .iter()
            .position(|n| y >= n.top && y < n.top + n.height)
    }

    /// Whether `(x, y)` is on the search field.
    fn in_search(&self, x: f32, y: f32) -> bool {
        let s = self.scale;
        !self.news
            && x >= NAV_PAD * s
            && x < (SIDEBAR - NAV_END) * s
            && y >= HEADER * s
            && y < (HEADER + SEARCH) * s
    }

    /// Whether `(x, y)` is on the button that empties the search field, shown once it isn't.
    fn on_clear(&self, x: f32, y: f32) -> bool {
        !self.search.is_empty()
            && self.in_search(x, y)
            && x >= (SIDEBAR - NAV_END - 26.0) * self.scale
    }

    /// Gives the search field the keyboard, or takes it back.
    fn focus(&mut self, typing: bool) {
        self.typing = typing;
        if !typing {
            self.search.all_selected = false;
        }
        self.blink(typing);
        self.redraw();
    }

    /// Starts the caret blinking, or hides it: it only shows in the window in front.
    fn blink(&mut self, on: bool) {
        self.search.caret_on = on;
        // No timer for the tests' window, which has no handle.
        if self.hwnd.is_invalid() {
            return;
        }
        if on {
            crate::win::start_timer(self.hwnd, CARET_TIMER, 530);
        } else {
            crate::win::stop_timer(self.hwnd, CARET_TIMER);
        }
    }

    /// Forgets which entry the pointer is on, once the list has changed under it.
    fn unhover_list(&mut self) {
        if matches!(self.hover, Hover::Entry(_)) {
            self.hover = Hover::Nothing;
        }
    }

    /// Looks again for what's typed.
    fn search_again(&mut self) {
        self.unhover_list();
        self.results = matches(&self.search.query);
        self.picked = None;
        self.found = None;
        self.nav_scroll = 0.0;
        self.redraw();
    }

    /// Opens the sidebar's entry `i`.
    fn open_entry(&mut self, i: usize) {
        let Some(entry) = self.nav().get(i).map(|n| n.entry) else {
            return;
        };
        match entry {
            Entry::Page(page) => {
                self.found = None;
                self.show_page(page);
            }
            Entry::Setting(page, control) => self.reveal(page, control),
            // Asks GitHub again, and offers what it has: the button on General shows it.
            Entry::Update => {
                self.found = None;
                self.show_page(0);
                (self.host.update)();
            }
        }
        if self.searching() {
            self.picked = Some(i);
        }
        self.redraw();
    }

    /// Goes to `control`'s row on `page`, scrolls it into view and lights it. A row that's
    /// folded away isn't there to light: the one it hangs under is.
    fn reveal(&mut self, page: usize, control: Control) {
        self.show_page(page);
        let laid = self.layout();
        let before: Vec<Control> = PAGES[page]
            .cards
            .iter()
            .flat_map(|card| card.rows.iter())
            .map(|row| row.control)
            .take_while(|&c| c != control)
            .collect();
        let shown = std::iter::once(control)
            .chain(before.into_iter().rev())
            .find_map(|c| laid.rows.iter().find(|p| p.control == c));
        if let Some(p) = shown {
            self.found = Some(p.control);
            self.scroll = p.row.top() - (self.view_height() - p.row.height()) / 2.0;
            self.clamp_scroll();
        }
    }

    /// The Up or Down arrow: the page, or the thing found, before or after this one.
    fn step(&mut self, down: bool) {
        if !self.searching() {
            let from = listed(self.page);
            let page = if down {
                (from + 1).min(LISTED - 1)
            } else {
                from.saturating_sub(1)
            };
            self.show_page(page);
            return;
        }
        let Some(last) = self.results.len().checked_sub(1) else {
            return;
        };
        let next = match self.picked {
            None => 0,
            Some(i) if down => (i + 1).min(last),
            Some(i) => i.saturating_sub(1),
        };
        self.open_entry(next);
        if let Some(n) = self.nav().get(next) {
            let most = n.top;
            let least = n.top + n.height - self.list_height();
            self.nav_scroll = self.nav_scroll.max(least).min(most);
        }
        self.clamp_scroll();
    }

    /// Return in the search field: the first page, if the search names it, or else the first
    /// setting found.
    fn enter(&mut self) {
        if !self.searching() || self.picked.is_some() {
            return;
        }
        let query = self.search.query.to_lowercase();
        let named = matches!(self.results.first(), Some((Entry::Page(_), name))
            if query.split_whitespace().all(|w| name.to_lowercase().contains(w)));
        self.open_entry(usize::from(!named && self.results.len() > 1));
    }

    /// Esc empties the search field, then leaves it; false if there was nothing to do.
    /// Starts or stops waiting for the keys of a new Spotlight shortcut.
    fn record(&mut self, on: bool) {
        if self.recording != on {
            self.recording = on;
            crate::hotkeys::set_recording(on);
            self.redraw();
        }
    }

    /// A key pressed while the shortcut is being recorded, with the modifiers held: Esc gives
    /// up, Delete removes the shortcut, and a usable chord becomes the shortcut. Anything else
    /// (a modifier alone, a key that would stop typing) is waited out.
    fn record_key(&mut self, key: u16, mods: u8) -> After {
        let chosen = if key == VK_ESCAPE.0 {
            Some(self.values.settings.spotlight_shortcut)
        } else if key == VK_DELETE.0 || key == VK_BACK.0 {
            Some(None)
        } else {
            Chord::new(key, mods).map(Some)
        };
        let Some(chosen) = chosen else {
            return After::Nothing;
        };
        self.record(false);
        if let Some(chord) = chosen {
            crate::hotkeys::recorded(chord.key);
        }
        if chosen == self.values.settings.spotlight_shortcut {
            return After::Nothing;
        }
        self.values.settings.spotlight_shortcut = chosen;
        self.redraw();
        After::Apply(self.values, true)
    }

    fn escape(&mut self) -> bool {
        if self.search.clear() {
            self.search_again();
        } else if self.typing {
            self.focus(false);
        } else {
            return false;
        }
        true
    }

    /// A character typed or pasted while the search field has the keyboard.
    fn typed(&mut self, unit: u16, pasted: Option<String>) {
        if !self.typing {
            return;
        }
        match self.search.char(unit, pasted) {
            Change::Text => self.search_again(),
            Change::Look => self.redraw(),
            Change::None => {}
        }
    }

    fn light_at(&self, x: f32, y: f32) -> Option<Light> {
        let s = self.scale;
        traffic::hit(LIGHTS.0 * s, LIGHTS.1 * s, s, x, y)
    }

    /// What Windows should take `(x, y)` for: an edge that resizes the window, the strip
    /// along the top that drags it, the green light (so Windows 11 offers its snap layouts
    /// there, as for a maximize button), or the inside.
    fn hit_test(&self, x: f32, y: f32, resizable: bool) -> u32 {
        let s = self.scale;
        if resizable && let Some(edge) = traffic::edge_at(x, y, self.width, self.height, s) {
            return edge;
        }
        match self.light_at(x, y) {
            Some(Light::Zoom) => HTMAXBUTTON,
            Some(_) => HTCLIENT,
            None if self.arrow_at(x, y).is_some() => HTCLIENT,
            None if y < HEADER * s => HTCAPTION,
            None => HTCLIENT,
        }
    }

    /// The row whose control is pressed at `(x, y)`, `y` counted from the top of the page.
    /// Only within its own row, so one slider's reach never covers its neighbour's.
    /// A paired slider's name is just above its track, so its reach starts at the knob.
    fn pressed_row(&self, x: f32, y: f32) -> Option<Placed> {
        let knob = (PAIR_TRACK - KNOB.1 / 2.0 - 1.0) * self.scale;
        self.layout().rows.into_iter().find(|p| {
            y >= p.row.top()
                && y < p.row.bottom()
                && (p.control.half().is_none() || y >= p.row.top() + knob)
                && grabs(&p.target, x, y, self.scale)
        })
    }

    /// The extra menu bar item whose checkbox is at `(x, y)` in the page.
    fn extra_check_at(&self, x: f32, y: f32) -> Option<Extra> {
        let s = self.scale;
        self.layout().rows.iter().find_map(|p| {
            let Control::BarExtra(extra) = p.control else {
                return None;
            };
            let left = p.row.left() + INDENT * s - 4.0 * s;
            let hit = (left..=left + (CHECK + 8.0) * s).contains(&x)
                && (p.row.top()..p.row.bottom()).contains(&y);
            (hit && self.enabled(p.control)).then_some(extra)
        })
    }

    /// The button or choice in the page at `(x, y)`.
    fn control_at(&self, x: f32, y: f32) -> Option<Control> {
        let s = self.scale;
        if x < SIDEBAR * s || y < HEADER * s {
            return None;
        }
        let y = y - HEADER * s + self.scroll;
        let laid = self.layout();
        // A hot corner's button stands in the picture.
        if let Some(i) = laid
            .rows
            .iter()
            .find(|p| p.control == Control::Corners && self.enabled(p.control))
            .and_then(|p| option_at(Control::Corners, p.target, x, y))
        {
            return Some(Control::Corner(i));
        }
        laid.rows
            .iter()
            .find(|p| {
                (p.control.is_choice() || p.control.is_button())
                    && (p.target.left()..=p.target.right()).contains(&x)
                    && (p.target.top()..=p.target.bottom()).contains(&y)
                    && self.enabled(p.control)
            })
            .map(|p| p.control)
    }

    /// A slider's value as a fraction of its track, and back.
    fn fraction(&self, control: Control) -> f32 {
        let mut settings = self.values.settings;
        let (value, (low, high), _) = slider(&mut settings, control);
        let fraction = ((*value - low) / (high - low)).clamp(0.0, 1.0);
        match control {
            Control::Magnify if !settings.magnify => 0.0,
            Control::Magnify => MAGNIFY_FROM + (1.0 - MAGNIFY_FROM) * fraction,
            _ => fraction,
        }
    }

    fn set_fraction(&mut self, control: Control, mut fraction: f32) {
        if control == Control::Magnify {
            let on = fraction >= MAGNIFY_FROM / 2.0;
            self.values.settings.magnify = on;
            if !on {
                // Off keeps the size there was, for when it's turned on again, not the
                // small one the knob passed on its way here.
                self.values.settings.magnification = self.magnified_before;
                return;
            }
            fraction = (fraction - MAGNIFY_FROM) / (1.0 - MAGNIFY_FROM);
        }
        let (value, (low, high), steps) = slider(&mut self.values.settings, control);
        let exact = low + (high - low) * fraction.clamp(0.0, 1.0);
        *value = (exact * steps).round() / steps;
    }

    /// What a slider shows at its right.
    fn slider_text(&self, control: Control) -> String {
        let s = &self.values.settings;
        match control {
            Control::RevealDelay if s.reveal_delay <= 0.0 => "None".into(),
            Control::RevealDelay => format!("{:.2} s", s.reveal_delay),
            Control::RevealSpeed => format!("{:.2} s", s.reveal_seconds),
            Control::GenieSpeed => format!("{:.2} s", s.genie_seconds),
            _ => String::new(),
        }
    }

    /// What a pop-up shows; None for a control that isn't one.
    fn chosen(&self, control: Control) -> Option<&'static str> {
        let s = &self.values.settings;
        Some(match control {
            Control::Corner(corner) => s.corners[corner].label(),
            Control::SearchEngine => s.search_engine.label(),
            Control::RecentCount => recent_label(s.recent_count),
            Control::MenuBarIcon
                if crate::custom_icons::has(crate::custom_icons::MENU_BAR_MARK) =>
            {
                "Custom"
            }
            Control::MenuBarIcon => "Default",
            _ => return None,
        })
    }

    fn switched_on(&self, control: Control) -> bool {
        match control {
            Control::Login => self.values.settings.start_at_login,
            // Worded as macOS does: on puts a minimized window into its app's icon.
            Control::Feature(Feature::MinimizedTiles) => {
                !self.values.settings.features.has(Feature::MinimizedTiles)
            }
            Control::Feature(feature) => {
                let features = &self.values.settings.features;
                let status = features.has(Feature::MenuBarStatus);
                features.has(feature)
                    && match feature {
                        // Wi-Fi's icon only shows along with the network's.
                        Feature::WifiMenu => status && features.has(Feature::MenuBarNetwork),
                        _ => status || !STATUS_ITEMS.contains(&feature),
                    }
            }
            _ => false,
        }
    }

    fn flip(&mut self, control: Control) {
        let v = &mut self.values;
        match control {
            Control::Login => v.settings.start_at_login = !v.settings.start_at_login,
            Control::Feature(feature) => {
                let features = &mut v.settings.features;
                if STATUS_ITEMS.contains(&feature) && !features.has(Feature::MenuBarStatus) {
                    // None of them showed; only the one ticked should now.
                    features.set(Feature::MenuBarStatus, true);
                    for item in STATUS_ITEMS {
                        features.set(item, item == feature);
                    }
                } else {
                    features.set(feature, !features.has(feature));
                }
            }
            _ => {}
        }
    }

    /// Which of a picker's choices is at `(x, y)`, leaving out one that can't be had: an
    /// accessory the Buddy picked has no room for.
    fn open_option(&self, control: Control, target: Rect, x: f32, y: f32) -> Option<usize> {
        option_at(control, target, x, y)
            .filter(|&i| control != Control::BuddyWear || self.wearable(i))
    }

    /// Whether choice `i` of the accessory picker suits the Buddy picked; none always does.
    fn wearable(&self, i: usize) -> bool {
        let Some(wear) = i.checked_sub(1).map(|i| crate::buddy::Wear::ALL[i]) else {
            return true;
        };
        usize::from(self.values.settings.buddy)
            .checked_sub(1)
            .is_none_or(|index| wear.fits(index))
    }

    /// Takes a picker's choice `i`.
    fn pick(&mut self, control: Control, i: usize) {
        let settings = &mut self.values.settings;
        match control {
            Control::Appearance => settings.appearance = Appearance::ALL[i],
            Control::LiquidGlass => settings.liquid_glass = LiquidGlass::ALL[i],
            Control::Buddy => settings.buddy = in_cell(i),
            Control::BuddyColour => settings.buddy_colour = crate::buddy::COLOURS[i],
            Control::BuddyWear => {
                settings.buddy_wear = i.checked_sub(1).map(|i| crate::buddy::Wear::ALL[i]);
            }
            Control::Season => settings.season = i as u8,
            Control::SeasonOver => settings.features.set(Feature::SeasonDesktop, i == 1),
            Control::Scene(scene) => scene.set(settings, &mut self.values.dock_hides, i),
            Control::Accent => settings.accent = Accent::ALL[i],
            Control::Highlight => settings.highlight = HIGHLIGHTS[i],
            Control::BarBackground => settings.features.set(Feature::MenuBarBackground, i == 1),
            Control::DownloadsView => settings.downloads_view = crate::stack::View::ALL[i],
            Control::SidebarSize => settings.sidebar = SidebarSize::ALL[i],
            Control::WinKey => settings.win_key = crate::settings::WinTap::ALL[i],
            Control::DockScreen => {
                if let Some(screen) = DockOn::fixed_choices(crate::shell::screens().len()).get(i) {
                    settings.dock_on = *screen;
                }
            }
            Control::BarExtra(extra) => settings.extras[extra as usize] = extra.choices()[1 + i],
            _ => {}
        }
    }

    /// Whether a press at `(x, y)` would do something there: a traffic light, a page in the
    /// sidebar, or a switch, slider, button or choice that's turned on.
    fn clickable_at(&self, x: f32, y: f32) -> bool {
        if self.news {
            return self.light_at(x, y).is_some() || self.news_button_at(x, y).is_some();
        }
        if self.light_at(x, y).is_some() || self.entry_at(x, y).is_some() || self.on_clear(x, y) {
            return true;
        }
        if let Some(back) = self.arrow_at(x, y) {
            return self.can_go(back);
        }
        let s = self.scale;
        if x < SIDEBAR * s || y < HEADER * s {
            return false;
        }
        let y = y - HEADER * s + self.scroll;
        self.pressed_row(x, y).is_some_and(|p| {
            // Around a picker's choices there's nothing to click.
            self.enabled(p.control)
                && (!(p.control.is_picker() || p.control.is_segmented())
                    || self.open_option(p.control, p.target, x, y).is_some())
        })
    }

    /// The pointer went down at `(x, y)` in the window.
    fn press(&mut self, x: f32, y: f32) -> After {
        // Any press ends a recording; one on the button itself only ends it.
        let was_recording = self.recording;
        if was_recording {
            self.record(false);
        }
        if let Some(light) = self.light_at(x, y) {
            if light != Light::Zoom {
                self.pressed = Some(light);
                unsafe { SetCapture(self.hwnd) };
                self.redraw();
            }
            return After::Nothing;
        }
        if self.news {
            return match self.news_button_at(x, y) {
                Some(button) => self.close_news(button),
                None => After::Nothing,
            };
        }
        if self.in_search(x, y) {
            if self.on_clear(x, y) {
                self.search.clear();
                self.search_again();
            }
            self.focus(true);
            return After::Nothing;
        }
        if let Some(i) = self.entry_at(x, y) {
            self.open_entry(i);
            return After::Nothing;
        }
        // A press anywhere else leaves the search field and puts out the row it led to.
        if self.typing {
            self.focus(false);
        }
        if x >= SIDEBAR * self.scale && self.found.take().is_some() {
            self.redraw();
        }
        if let Some(back) = self.arrow_at(x, y) {
            self.go(back);
            return After::Nothing;
        }
        let s = self.scale;
        if x < SIDEBAR * s || y < HEADER * s {
            return After::Nothing;
        }
        let y = y - HEADER * s + self.scroll;
        if let Some(extra) = self.extra_check_at(x, y) {
            let shown = &mut self.values.settings.extras[extra as usize];
            *shown = match *shown {
                Shown::Never => kept(extra),
                now => {
                    let mut all = KEPT.get();
                    all[extra as usize] = now;
                    KEPT.set(all);
                    Shown::Never
                }
            };
            self.redraw();
            return After::Apply(self.values, true);
        }
        let Some(hit) = self.pressed_row(x, y) else {
            return After::Nothing;
        };
        if !self.enabled(hit.control) {
            return After::Nothing;
        }
        // An unticked item's pop-up is dimmed and waits for its box, as in System Settings.
        if let Control::BarExtra(extra) = hit.control {
            if self.values.settings.extras[extra as usize] == Shown::Never
                || extra.choices().len() < 3
            {
                return After::Nothing;
            }
        }
        if hit.control == Control::ClockOptions {
            self.show_page(CLOCK);
            return After::Nothing;
        }
        if let Some(page) = match hit.control {
            Control::OpenShortcuts => Some(SHORTCUTS),
            Control::OpenCorners => Some(CORNERS),
            _ => None,
        } {
            self.show_page(page);
            return After::Nothing;
        }
        if hit.control == Control::SpotlightShortcut {
            self.record(!was_recording);
            return After::Nothing;
        }
        if hit.control == Control::Corners {
            let Some(i) = option_at(hit.control, hit.target, x, y) else {
                return After::Nothing;
            };
            // Its menu opens under the button, on the side of the picture the button is on.
            let button = corner_buttons(hit.target)[i];
            let mut below = POINT {
                x: if i % 2 == 0 {
                    button.left()
                } else {
                    button.right()
                }
                .round() as i32,
                y: (button.bottom() + HEADER * s - self.scroll).round() as i32 + 4,
            };
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut below);
            }
            self.choice_menu = Some((Control::Corner(i), below));
            return After::Nothing;
        }
        if hit.control.is_choice() || hit.control.is_button() {
            let mut below = POINT {
                x: hit.target.right().round() as i32,
                y: (hit.target.bottom() + HEADER * s - self.scroll).round() as i32 + 4,
            };
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut below);
            }
            self.choice_menu = Some((hit.control, below));
            return After::Nothing;
        }
        if hit.control.is_picker() || hit.control.is_segmented() {
            let Some(i) = self.open_option(hit.control, hit.target, x, y) else {
                return After::Nothing;
            };
            let before = self.values;
            self.pick(hit.control, i);
            if self.values == before {
                return After::Nothing;
            }
            // As with a switch, a choice can fold rows away under where the page is scrolled.
            self.clamp_scroll();
            self.redraw();
            return After::Apply(self.values, true);
        }
        if hit.control.is_slider() {
            self.dragging = Some(hit.control);
            self.magnified_before = self.values.settings.magnification;
            unsafe { SetCapture(self.hwnd) };
            return self.drag(x);
        }
        self.flip(hit.control);
        if hit.control == Control::Feature(Feature::UpdateCheck)
            && self.values.settings.has(Feature::UpdateCheck)
        {
            (self.host.look)();
            self.newer = crate::update::available();
        }
        // A switch can fold rows away, and the page grow shorter than where it's scrolled.
        self.clamp_scroll();
        self.redraw();
        After::Apply(self.values, true)
    }

    /// The pointer moved to `(x, y)`: the dragged slider follows it, and what's under it
    /// lights up.
    fn moved(&mut self, x: f32, y: f32) -> After {
        let hover = if self.light_at(x, y).is_some() || (self.pressed.is_some()) {
            Hover::Lights
        } else if self.news {
            self.news_button_at(x, y)
                .map_or(Hover::Nothing, Hover::News)
        } else if let Some(i) = self.entry_at(x, y) {
            Hover::Entry(i)
        } else if let Some(back) = self.arrow_at(x, y) {
            Hover::Arrow(back)
        } else if let Some(control) = self.control_at(x, y) {
            Hover::Control(control)
        } else {
            Hover::Nothing
        };
        if hover != self.hover {
            self.hover = hover;
            self.redraw();
        }
        if !self.tracking {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }
        self.drag(x)
    }

    fn left(&mut self) {
        self.tracking = false;
        if self.hover != Hover::Nothing && self.pressed.is_none() {
            self.hover = Hover::Nothing;
            self.redraw();
        }
    }

    /// The pointer is over the green light, which Windows treats as part of the frame.
    fn over_zoom(&mut self) {
        if self.hover != Hover::Lights {
            self.hover = Hover::Lights;
            self.redraw();
        }
        if !self.frame_tracking {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.frame_tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
        }
    }

    fn left_zoom(&mut self) {
        self.frame_tracking = false;
        if self.pressed == Some(Light::Zoom) {
            self.pressed = None;
        }
        if self.hover == Hover::Lights {
            self.hover = Hover::Nothing;
        }
        self.redraw();
    }

    /// The dragged slider follows the pointer to `x`.
    fn drag(&mut self, x: f32) -> After {
        let Some(control) = self.dragging else {
            return After::Nothing;
        };
        let Some(track) = self
            .layout()
            .rows
            .iter()
            .find(|p| p.control == control)
            .map(|p| p.target)
        else {
            return After::Nothing;
        };
        let inset = KNOB.0 / 2.0 * self.scale;
        let before = self.values;
        self.set_fraction(
            control,
            (x - track.left() - inset) / (track.width() - 2.0 * inset),
        );
        if self.values == before {
            return After::Nothing;
        }
        self.redraw();
        // The dock rebuilds its icons for each size: follow along a few times a second.
        if self.last_live.elapsed().as_millis() < 60 {
            return After::Nothing;
        }
        self.last_live = Instant::now();
        After::Apply(self.values, false)
    }

    /// The mouse was taken from the window mid-press (Alt+Tab, another window grabbing it): a
    /// slider being dragged is let go where it is, as if the button had come up, or it would
    /// follow the pointer when it came back.
    fn capture_lost(&mut self) -> After {
        if self.pressed.take().is_some() {
            self.redraw();
        }
        if self.dragging.take().is_none() {
            return After::Nothing;
        }
        After::Apply(self.values, true)
    }

    fn release(&mut self, x: f32, y: f32) -> After {
        if let Some(light) = self.pressed.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.redraw();
            if self.light_at(x, y) != Some(light) {
                return After::Nothing;
            }
            return match light {
                Light::Close => After::Close,
                Light::Minimize => After::Minimize,
                Light::Zoom => After::Nothing,
            };
        }
        if self.dragging.take().is_none() {
            return After::Nothing;
        }
        unsafe {
            let _ = ReleaseCapture();
        }
        After::Apply(self.values, true)
    }

    fn redraw(&self) {
        // The tests' window has no handle, and none means every window on the desktop.
        if self.hwnd.is_invalid() {
            return;
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Scrolls by `lines` wheel notches (positive is down), within the page, or within the
    /// sidebar's list when the pointer at `x` is over it.
    fn scroll_by(&mut self, lines: f32, x: f32) {
        if self.news {
            return;
        }
        let before = (self.scroll, self.nav_scroll);
        let by = lines * 60.0 * self.scale;
        if (0.0..SIDEBAR * self.scale).contains(&x) {
            self.nav_scroll += by;
            self.unhover_list();
        } else {
            self.scroll += by;
        }
        self.clamp_scroll();
        if (self.scroll, self.nav_scroll) != before {
            self.redraw();
        }
    }

    /// Page Up and Page Down scroll the page by what's in view, Home and End to its ends.
    fn scroll_page(&mut self, key: u16) {
        let before = self.scroll;
        let view = self.view_height();
        match key {
            k if k == VK_PRIOR.0 => self.scroll -= view * 0.9,
            k if k == VK_NEXT.0 => self.scroll += view * 0.9,
            k if k == VK_HOME.0 => self.scroll = 0.0,
            _ => self.scroll = f32::MAX,
        }
        self.clamp_scroll();
        if self.scroll != before {
            self.redraw();
        }
    }

    fn draw(&self) -> Option<Pixmap> {
        let s = self.scale;
        let (width, height) = (self.width.round() as u32, self.height.round() as u32);
        let mut canvas = Pixmap::new(width, height.max(1))?;
        canvas.fill(rgb(content()));

        // The page first, scrolled; the header and sidebar are then drawn over its edges.
        self.draw_page(&mut canvas, HEADER * s - self.scroll);
        let header = Rect::from_xywh(SIDEBAR * s, 0.0, self.width - SIDEBAR * s, HEADER * s)?;
        let (left, right) = self.column();
        canvas.fill_rect(
            header,
            &crate::render::paint(rgb(content())),
            Transform::identity(),
            None,
        );
        self.draw_arrows(&mut canvas);
        let title = left + (ARROWS.0 + 14.0) * s;
        write(
            &mut canvas,
            PAGES[self.page].name,
            15.0 * s,
            true,
            title,
            (ARROWS_TOP + ARROWS.1 / 2.0) * s,
            0.92,
            (right - title).max(1.0) as u32,
        );
        self.draw_scroll_bar(&mut canvas);
        self.draw_sidebar(&mut canvas);
        if self.news {
            self.draw_news(&mut canvas);
        }
        Some(canvas)
    }

    fn draw_lights(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        traffic::draw(
            canvas,
            LIGHTS.0 * s,
            LIGHTS.1 * s,
            s,
            traffic::Look {
                active: self.active,
                hovered: self.hover == Hover::Lights,
                pressed: self.pressed,
                zoom: true,
                minimize: true,
            },
        );
    }

    /// The what's-new card, in the middle of the window.
    fn news_layout(&self) -> Option<News> {
        let s = self.scale;
        let (w, pad) = (NEWS_WIDTH * s, NEWS_PAD * s);
        let room = (w - 2.0 * pad - NEWS_INDENT * s).max(1.0) as u32;
        let points: Vec<Vec<String>> = crate::whats_new::HIGHLIGHTS
            .iter()
            .map(|point| self.broken(point, NEWS_TEXT, room))
            .collect();
        let lines: usize = points.iter().map(Vec::len).sum();
        let text = lines as f32 * NEWS_LINE + points.len() as f32 * NEWS_GAP;
        let h = (NEWS_HEAD + text + NEWS_FOOT + BUTTON.1 + 2.0 * NEWS_PAD) * s;
        let (x, y) = (
            ((self.width - w) / 2.0).round(),
            ((self.height - h) / 2.0).round().max(0.0),
        );
        let (button, between) = ((w - 2.0 * pad - 10.0 * s) / 2.0, 10.0 * s);
        let top = y + h - pad - BUTTON.1 * s;
        Some(News {
            card: Rect::from_xywh(x, y, w, h)?,
            points,
            more: Rect::from_xywh(x + pad, top, button, BUTTON.1 * s)?,
            ok: Rect::from_xywh(x + pad + button + between, top, button, BUTTON.1 * s)?,
        })
    }

    fn news_button_at(&self, x: f32, y: f32) -> Option<NewsButton> {
        let news = self.news_layout()?;
        let within = |area: Rect| {
            (area.left()..=area.right()).contains(&x) && (area.top()..=area.bottom()).contains(&y)
        };
        if within(news.more) {
            Some(NewsButton::ReleaseNotes)
        } else if within(news.ok) {
            Some(NewsButton::Ok)
        } else {
            None
        }
    }

    /// Puts the card away, and does what `button` of it is for.
    fn close_news(&mut self, button: NewsButton) -> After {
        self.news = false;
        self.hover = Hover::Nothing;
        self.redraw();
        match button {
            NewsButton::ReleaseNotes => After::ReleaseNotes,
            NewsButton::Ok => After::Nothing,
        }
    }

    /// A key pressed while the card is up: Return and Esc put it away, and no other reaches
    /// the page under it.
    fn news_key(&mut self, key: u16) {
        if key == VK_RETURN.0 || key == VK_ESCAPE.0 {
            self.close_news(NewsButton::Ok);
        }
    }

    fn draw_news(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let Some(news) = self.news_layout() else {
            return;
        };
        if let Some(all) = Rect::from_xywh(0.0, 0.0, self.width, self.height) {
            let shade = Color::from_rgba8(0, 0, 0, 120);
            canvas.fill_rect(
                all,
                &crate::render::paint(shade),
                Transform::identity(),
                None,
            );
        }
        // The window's own buttons stay as they were: the card doesn't hold the window.
        self.draw_lights(canvas);
        let (x, y, w, h) = (
            news.card.left(),
            news.card.top(),
            news.card.width(),
            news.card.height(),
        );
        crate::render::fill_rounded(canvas, x, y, w, h, CARD_RADIUS * s, rgb(content()));
        ring(canvas, x, y, w, h, CARD_RADIUS * s, 1.0, ink(0.14));

        let (cx, pad) = (x + w / 2.0, NEWS_PAD * s);
        let mut top = y + pad;
        if let Some(icon) = crate::icons::own((56.0 * s).round() as u32) {
            let at = cx - icon.width() as f32 / 2.0;
            crate::render::blit(canvas, &icon, at, top, 1.0);
        }
        top += 76.0 * s;
        let title = concat!("Limani was updated to ", env!("CARGO_PKG_VERSION"));
        let style = text::Style {
            size: 15.0 * s,
            bold: true,
        };
        if let Some((glyphs, used)) = render(title, &style, w as u32) {
            let at = top - glyphs.height() as f32 / 2.0 - lift(style.size);
            crate::render::blit_text(canvas, &glyphs, cx - used as f32 / 2.0, at, 0.92);
        }
        top = y + pad + NEWS_HEAD * s;

        let left = x + pad + NEWS_INDENT * s;
        for point in &news.points {
            let mid = top + NEWS_LINE / 2.0 * s;
            crate::render::circle(canvas, x + pad + 3.0 * s, mid, 2.0 * s, ink(0.6));
            for line in point {
                let mid = top + NEWS_LINE / 2.0 * s;
                let room = (w - 2.0 * pad - NEWS_INDENT * s) as u32;
                write(canvas, line, NEWS_TEXT * s, false, left, mid, 0.85, room);
                top += NEWS_LINE * s;
            }
            top += NEWS_GAP * s;
        }

        let hot = |button| self.hover == Hover::News(button);
        let more = ink(if hot(NewsButton::ReleaseNotes) {
            0.18
        } else {
            0.11
        });
        self.draw_button(canvas, news.more, "What's New", more, false, 1.0);
        let ok = crate::theme::accent_switch(if hot(NewsButton::Ok) { 225 } else { 255 });
        self.draw_button(canvas, news.ok, "OK", ok, true, 1.0);
    }

    /// Back and forward in one capsule, an arrow faded while it has nowhere to go.
    fn draw_arrows(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let (x, y) = (self.column().0, ARROWS_TOP * s);
        let (w, h) = (ARROWS.0 * s, ARROWS.1 * s);
        let Some(capsule) = rounded_rect(x, y, w, h, h / 2.0) else {
            return;
        };
        canvas.fill_shape(&capsule, &crate::render::paint(card_fill()));
        canvas.stroke_shape(
            &capsule,
            &crate::render::paint(ink(0.09)),
            &Stroke::default(),
        );
        for back in [true, false] {
            let cx = x + w * if back { 0.27 } else { 0.73 };
            let can = self.can_go(back);
            if can && self.hover == Hover::Arrow(back) {
                crate::render::circle(canvas, cx, y + h / 2.0, h / 2.0 - 3.0 * s, ink(0.1));
            }
            let (tip, cy) = (if back { -3.0 * s } else { 3.0 * s }, y + h / 2.0);
            let mut arrow = PathBuilder::new();
            arrow.move_to(cx - tip, cy - 5.5 * s);
            arrow.line_to(cx + tip, cy);
            arrow.line_to(cx - tip, cy + 5.5 * s);
            if let Some(arrow) = arrow.finish() {
                let stroke = Stroke {
                    width: 1.8 * s,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                let colour = ink(if can { 0.85 } else { 0.25 });
                canvas.stroke_shape(&arrow, &crate::render::paint(colour), &stroke);
            }
        }
        if let Some(line) = Rect::from_xywh(x + w / 2.0, y + 8.0 * s, 1.0, h - 16.0 * s) {
            let paint = crate::render::paint(ink(0.12));
            canvas.fill_rect(line, &paint, Transform::identity(), None);
        }
    }

    fn draw_sidebar(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let id = Transform::identity();
        if let Some(side) = Rect::from_xywh(0.0, 0.0, SIDEBAR * s, self.height) {
            canvas.fill_rect(side, &crate::render::paint(rgb(content())), id, None);
        }
        let (x, y) = (PANEL_INSET * s, PANEL_INSET * s);
        let (w, h) = ((SIDEBAR - PANEL_INSET) * s, self.height - 2.0 * y);
        let r = PANEL_RADIUS * s;
        let dark = crate::theme::dark();
        let Some(panel) = rounded_rect(x, y, w, h, r) else {
            return;
        };
        // Its shadow and fill are the slowest part of the window to draw, and rarely change.
        let key = (self.height.to_bits(), s.to_bits(), dark, sidebar_bg());
        BACKDROP.with_borrow_mut(|kept| {
            if kept.as_ref().is_none_or(|(of, _)| *of != key) {
                *kept = backdrop(s, self.height).map(|picture| (key, picture));
            }
            if let Some((_, picture)) = kept {
                crate::render::blit(canvas, picture, 0.0, 0.0, 1.0);
            }
        });
        self.draw_shore(canvas);
        canvas.stroke_shape(
            &panel,
            &crate::render::paint(ink(if dark { 0.14 } else { 0.1 })),
            &Stroke::default(),
        );
        // The list is drawn on its own, so what's scrolled past its ends is cut off.
        let (across, down) = (SIDEBAR * s, self.list_height());
        if let Some(mut list) = Pixmap::new(across.round() as u32, down.max(1.0).round() as u32) {
            self.draw_list(&mut list);
            crate::render::blit(canvas, &list, 0.0, LIST_TOP * s, 1.0);
        }
        self.draw_lights(canvas);
        self.draw_search(canvas);
        // Limani and its version at the foot of the sidebar.
        let foot = self.height - 26.0 * s;
        write(
            canvas,
            "Limani",
            11.0 * s,
            false,
            (NAV_PAD + 8.0) * s,
            foot,
            0.55,
            (100.0 * s) as u32,
        );
        let version = concat!("v", env!("CARGO_PKG_VERSION"));
        let style = text::Style {
            size: 11.0 * s,
            bold: false,
        };
        if let Some((_, used)) = render(version, &style, (100.0 * s) as u32) {
            write(
                canvas,
                version,
                11.0 * s,
                false,
                (SIDEBAR - NAV_END - 8.0) * s - used as f32,
                foot,
                0.55,
                (100.0 * s) as u32,
            );
        }
    }

    /// The harbor at the sidebar's foot, the Buddy that's picked on its quay. It gives way
    /// when the list reaches down to it.
    fn draw_shore(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let px = ((2.0 * s).floor() as u32).max(1);
        let bottom = (self.height - SHORE_FOOT * s).round();
        if LIST_TOP * s + self.nav_height() > bottom - SHORE_HIGH * px as f32 {
            return;
        }
        let (width, height) = (
            ((SIDEBAR - PANEL_INSET) * s).round() as u32,
            (SHORE * s).round() as u32,
        );
        let across = width.div_ceil(px) as i32;
        let view = harbour::View {
            dark: crate::theme::dark(),
            ms: 0,
            sky: false,
            boat: across * 24 / 100,
        };
        let Some(mut shore) = harbour::picture(width, height, px, &view) else {
            return;
        };
        let settings = &self.values.settings;
        if let Some(picture) = usize::from(settings.buddy)
            .checked_sub(1)
            .and_then(|index| crate::buddy::picture(index, 0, settings.buddy_look(), px))
        {
            let x = across * 44 / 100 * px as i32;
            let y = height as i32 - 8 * px as i32 - picture.height() as i32;
            crate::render::blit(&mut shore, &picture, x as f32, y as f32, 1.0);
        }
        crate::render::blit(canvas, &shore, PANEL_INSET * s, bottom - height as f32, 1.0);
    }

    /// The sidebar's entries, the one shown filled with the accent.
    fn draw_list(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let searching = self.searching();
        let nav = self.nav();
        let (x, w) = (NAV_PAD * s, NAV_WIDE * s);
        let (_, tile, name_size) = self.sidebar_look();
        let tile = tile * s;
        let tx = x + 6.0 * s;
        for (i, n) in nav.iter().enumerate() {
            let (top, h) = (n.top - self.nav_scroll, n.height);
            let round = CHOSEN_ROUND * s;
            let chosen = if searching {
                self.picked == Some(i)
            } else {
                n.entry == Entry::Page(listed(self.page))
            };
            if chosen {
                let fill = crate::theme::accent(255);
                crate::render::fill_rounded(canvas, x, top, w, h, round, fill);
            } else if self.hover == Hover::Entry(i) {
                crate::render::fill_rounded(canvas, x, top, w, h, round, ink(0.08));
            }
            match n.entry {
                Entry::Page(page) => {
                    let page = &PAGES[page];
                    draw_tile(canvas, page, tx, top + (h - tile) / 2.0, tile);
                    let (name_x, room) = (tx + tile + 8.0 * s, (w - tile - 14.0 * s) as u32);
                    let mid = top + h / 2.0;
                    if chosen {
                        write_white(canvas, page.name, name_size * s, name_x, mid, room);
                    } else {
                        let size = name_size * s;
                        write(canvas, page.name, size, false, name_x, mid, 0.92, room);
                    }
                }
                Entry::Update => {
                    let (mid, size) = (top + h / 2.0, name_size * s);
                    let room = (w - 40.0 * s) as u32;
                    write(canvas, "Update Available", size, false, tx, mid, 0.92, room);
                    // macOS's red badge, with its white figure.
                    let cx = x + w - 16.0 * s;
                    let red = Color::from_rgba8(255, 59, 48, 255);
                    crate::render::circle(canvas, cx, mid, 8.0 * s, red);
                    let style = text::Style {
                        size: 11.0 * s,
                        bold: true,
                    };
                    let most = (16.0 * s) as u32;
                    if let Some((_, used)) = render("1", &style, most) {
                        let at = cx - used as f32 / 2.0;
                        write_white(canvas, "1", style.size, at, mid, most);
                    }
                }
                Entry::Setting(..) => {
                    let name_x = x + FOUND_INDENT * s;
                    let room = (w - (FOUND_INDENT + 4.0) * s) as u32;
                    for (line, words) in n.lines.iter().enumerate() {
                        let mid = top + (5.0 + FOUND_LINE * (line as f32 + 0.5)) * s;
                        if chosen {
                            write_white(canvas, words, FOUND_SIZE * s, name_x, mid, room);
                        } else {
                            let size = FOUND_SIZE * s;
                            write(canvas, words, size, false, name_x, mid, 0.75, room);
                        }
                    }
                }
            }
        }
        if searching && nav.is_empty() {
            let (mid, room) = (16.0 * s, w as u32);
            write(canvas, "No Results", 13.0 * s, false, tx, mid, 0.55, room);
        }
        let (view, total) = (self.list_height(), self.nav_height());
        if total > view + 0.5 {
            let length = (view * view / total).max(24.0 * s);
            let at = (view - length) * (self.nav_scroll / (total - view));
            crate::render::fill_rounded(
                canvas,
                (SIDEBAR - 7.0) * s,
                at,
                4.0 * s,
                length,
                2.0 * s,
                ink(0.27),
            );
        }
    }

    /// The search field: a magnifier, what's typed, and a button that empties it; ringed in
    /// the accent while it has the keyboard.
    fn draw_search(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let (x, y) = (NAV_PAD * s, HEADER * s);
        let (w, h) = (NAV_WIDE * s, SEARCH * s);
        let Some(shape) = rounded_rect(x, y, w, h, h / 2.0) else {
            return;
        };
        canvas.fill_shape(&shape, &crate::render::paint(card_fill()));
        let (ring, width) = if self.typing {
            (crate::theme::accent(170), 2.0 * s)
        } else {
            (ink(0.09), 1.0)
        };
        let ring_stroke = Stroke {
            width,
            ..Stroke::default()
        };
        canvas.stroke_shape(&shape, &crate::render::paint(ring), &ring_stroke);
        let mid = y + h / 2.0;
        let mut glass = PathBuilder::new();
        let (cx, cy) = (x + 12.5 * s, mid - 1.0 * s);
        glass.push_circle(cx, cy, 4.0 * s);
        glass.move_to(cx + 3.0 * s, cy + 3.0 * s);
        glass.line_to(cx + 6.0 * s, cy + 6.0 * s);
        let pen = Stroke {
            width: 1.4 * s,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        if let Some(glass) = glass.finish() {
            canvas.stroke_shape(&glass, &crate::render::paint(ink(0.55)), &pen);
        }
        let room = w - 50.0 * s;
        let style = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        let placeholder = text::render("Search", &style, room as u32);
        let at = Place {
            x: x + 25.0 * s,
            mid,
            room,
            size: 13.0 * s,
            caret_height: 16.0 * s,
            empty_caret: 0.0,
            faint: 0.45,
            scale: s,
        };
        self.search.draw(canvas, placeholder.as_ref(), &at);
        if !self.search.is_empty() {
            let cx = x + w - 13.0 * s;
            crate::render::circle(canvas, cx, mid, 7.0 * s, ink(0.45));
            let mut cross = PathBuilder::new();
            for side in [-1.0, 1.0] {
                cross.move_to(cx - 2.5 * s, mid - side * 2.5 * s);
                cross.line_to(cx + 2.5 * s, mid + side * 2.5 * s);
            }
            if let Some(cross) = cross.finish() {
                canvas.stroke_shape(&cross, &crate::render::paint(rgb(sidebar_bg())), &pen);
            }
        }
    }

    /// Draws the page's cards with the page's top at `top`.
    fn draw_page(&self, canvas: &mut Pixmap, top: f32) {
        let s = self.scale;
        let laid = self.layout();
        let id = Transform::identity();
        for panel in &laid.panels {
            let r = panel.rect;
            if let Some((title, mid)) = panel.title {
                write(
                    canvas,
                    title,
                    13.0 * s,
                    true,
                    r.left() + INDENT * s,
                    top + mid,
                    0.92,
                    (r.width()) as u32,
                );
                for (i, line) in panel.note.iter().enumerate() {
                    write(
                        canvas,
                        line,
                        CAPTION_SIZE * s,
                        false,
                        r.left() + INDENT * s,
                        top + mid + (16.0 + CAPTION_LINE * i as f32) * s,
                        0.55,
                        (r.width() - 2.0 * INDENT * s) as u32,
                    );
                }
            }
            let (x, y) = (r.left(), top + r.top());
            let round = CARD_RADIUS * s;
            let filled = laid.rows.iter().any(|p| {
                matches!(p.control, Control::Update | Control::BuddyPreview)
                    && p.row.top() == r.top()
            });
            if !filled {
                let fill = over_content(card_fill());
                crate::render::fill_rounded(canvas, x, y, r.width(), r.height(), round, fill);
            }
            if let Some(intro) = &panel.intro {
                let (x, mid) = (r.left() + INDENT * s, top + r.top() + ROW / 2.0 * s);
                draw_sign(canvas, intro.sign, x, mid - 10.0 * s, INTRO_ICON * s, 1.0);
                let x = x + (INTRO_ICON + 12.0) * s;
                write(
                    canvas,
                    intro.title,
                    13.0 * s,
                    true,
                    x,
                    mid,
                    0.92,
                    intro.room,
                );
                for (i, line) in intro.lines.iter().enumerate() {
                    let y = mid + (17.0 + CAPTION_LINE * i as f32) * s;
                    write(
                        canvas,
                        line,
                        CAPTION_SIZE * s,
                        false,
                        x,
                        y,
                        0.55,
                        intro.room,
                    );
                }
            }
        }
        for p in &laid.rows {
            let indent = p.indent * s;
            // Half of a paired row lights and names only its own side.
            let (from, across) = match p.control.half() {
                Some(_) => (p.target.left() - 9.0 * s, p.target.width() + 18.0 * s),
                None => (p.row.left(), p.row.width()),
            };
            if p.control == Control::Update {
                self.draw_hero(canvas, p, top);
                continue;
            }
            if self.found == Some(p.control) {
                crate::render::fill_rounded(
                    canvas,
                    from + 3.0 * s,
                    top + p.row.top() + 3.0 * s,
                    across - 6.0 * s,
                    p.row.height() - 6.0 * s,
                    7.0 * s,
                    crate::theme::accent_row(80),
                );
            }
            if p.index > 0 {
                // A hairline between rows, short of the card's edges; a sub row's starts
                // where its name does, and one in a list at the icon.
                let from = if p.sign.is_some() {
                    p.sign_at * s
                } else {
                    indent
                };
                if let Some(line) = Rect::from_xywh(
                    p.row.left() + from,
                    top + p.row.top(),
                    p.row.width() - from - INDENT * s,
                    1.0,
                ) {
                    canvas.fill_rect(line, &crate::render::paint(ink(0.09)), id, None);
                }
            }
            let enabled = self.enabled(p.control);
            let dim = if enabled { 1.0 } else { 0.4 };
            // A button or choice under the pointer lights up.
            let hot = enabled && self.hover == Hover::Control(p.control);
            let x = match p.control.half() {
                Some(_) => p.target.left(),
                None => p.row.left() + indent,
            };
            let mid = top + p.row.top() + ROW / 2.0 * s;
            // Its words say what Limani keeps, so they stay readable with nothing to delete.
            let words = if p.control == Control::DeleteHistory {
                1.0
            } else {
                dim
            };
            // The hot corners' picture needs no name beside it.
            if !p.control.is_wide() {
                write(
                    canvas,
                    p.label,
                    13.0 * s,
                    false,
                    x,
                    mid,
                    0.92 * words,
                    p.room,
                );
            }
            for (i, line) in p.lines.iter().enumerate() {
                write(
                    canvas,
                    line,
                    CAPTION_SIZE * s,
                    false,
                    x,
                    mid + (17.0 + CAPTION_LINE * i as f32) * s,
                    0.55 * words,
                    p.room,
                );
            }
            let target = Rect::from_xywh(
                p.target.left(),
                top + p.target.top(),
                p.target.width(),
                p.target.height(),
            );
            let Some(target) = target else { continue };
            if let Some(sign) = p.sign {
                let (x, side) = (p.row.left() + p.sign_at * s, SIGN * s);
                let mid = mid + block_shift(p.lines.len(), s);
                draw_sign(canvas, sign, x, mid - side / 2.0, side, dim);
            }
            match p.control {
                c if c.half().is_some() => {
                    self.draw_slider(canvas, target, self.fraction(c), dim);
                    self.draw_marks(canvas, c, target, top + p.row.top() + PAIR_MARKS * s);
                }
                c if c.is_slider() => {
                    self.draw_slider(canvas, target, self.fraction(c), dim);
                    write(
                        canvas,
                        &self.slider_text(c),
                        12.0 * s,
                        false,
                        target.right() + 10.0 * s,
                        (target.top() + target.bottom()) / 2.0,
                        0.92 * dim,
                        ((SLIDER_VALUE - 10.0) * s) as u32,
                    );
                }
                Control::Appearance => self.draw_looks(canvas, target),
                Control::LiquidGlass => self.draw_glass_looks(canvas, target, dim),
                Control::Buddy => self.draw_buddies(canvas, target),
                Control::BuddyPreview => self.draw_buddy_preview(canvas, target),
                Control::BuddyColour => {
                    let own = usize::from(self.values.settings.buddy)
                        .checked_sub(1)
                        .and_then(crate::buddy::own_colour)
                        .map_or(ink(0.3), rgb);
                    self.draw_dots(
                        canvas,
                        target,
                        p.row.right() - INDENT * s,
                        &crate::buddy::COLOURS,
                        self.values.settings.buddy_colour,
                        Some(own),
                        dim,
                    );
                }
                Control::BuddyWear => self.draw_wear(canvas, target, dim),
                Control::Season => self.draw_season_choices(canvas, target),
                Control::Scene(scene) => self.draw_scenes(canvas, target, scene, dim),
                Control::Accent => {
                    let all: Vec<_> = Accent::ALL.into_iter().map(Some).collect();
                    self.draw_dots(
                        canvas,
                        target,
                        p.row.right() - INDENT * s,
                        &all,
                        Some(self.values.settings.accent),
                        None,
                        1.0,
                    );
                }
                Control::Highlight => self.draw_dots(
                    canvas,
                    target,
                    p.row.right() - INDENT * s,
                    &HIGHLIGHTS,
                    self.values.settings.highlight,
                    None,
                    1.0,
                ),
                Control::Corners => self.draw_corners(canvas, target, dim),
                Control::DockPreview => self.draw_dock_preview(canvas, target, dim),
                Control::BarBackground => self.draw_bar_background(canvas, target, dim),
                Control::ClockPreview => self.draw_clock_preview(canvas, target, dim),
                Control::BarExtra(extra) => {
                    let on = self.values.settings.extras[extra as usize] != Shown::Never;
                    let side = CHECK * s;
                    let check =
                        Rect::from_xywh(p.row.left() + INDENT * s, mid - side / 2.0, side, side);
                    if let Some(check) = check {
                        self.draw_check(canvas, check, on, dim);
                    }
                    self.draw_segmented(
                        canvas,
                        target,
                        p.control,
                        if on { dim } else { dim * 0.65 },
                    );
                }
                c if c.is_segmented() => self.draw_segmented(canvas, target, c, dim),
                c if c.is_choice() => {
                    let value = self.chosen(c).unwrap_or_default();
                    self.draw_choice(canvas, target, value, hot, dim);
                }
                Control::Uninstall => {
                    let fill = if hot { rgb((255, 105, 95)) } else { rgb(RED) };
                    self.draw_button(canvas, target, "Uninstall…", fill, true, dim)
                }
                Control::Restart => self.draw_button(
                    canvas,
                    target,
                    if RESTARTING.load(std::sync::atomic::Ordering::Relaxed) {
                        "Restarting…"
                    } else {
                        "Restart"
                    },
                    ink(if hot { 0.2 } else { 0.11 }),
                    false,
                    dim,
                ),
                Control::RestoreDefaults => self.draw_button(
                    canvas,
                    target,
                    "Restore…",
                    ink(if hot { 0.2 } else { 0.11 }),
                    false,
                    dim,
                ),
                Control::ExportSettings | Control::ImportSettings | Control::CopyDiagnostics => {
                    let text = match p.control {
                        Control::ExportSettings => "Export…",
                        Control::ImportSettings => "Import…",
                        _ if COPIED.load(std::sync::atomic::Ordering::Relaxed) => "Copied",
                        _ => "Copy",
                    };
                    self.draw_button(
                        canvas,
                        target,
                        text,
                        ink(if hot { 0.2 } else { 0.11 }),
                        false,
                        dim,
                    )
                }
                Control::SpotlightShortcut => {
                    let text = match self.values.settings.spotlight_shortcut {
                        _ if self.recording => "Press the keys…".to_owned(),
                        Some(chord) => chord.text(),
                        None => "Record Shortcut".to_owned(),
                    };
                    let hot = hot || self.recording;
                    self.draw_button(
                        canvas,
                        target,
                        &text,
                        ink(if hot { 0.2 } else { 0.11 }),
                        false,
                        dim,
                    )
                }
                Control::DeleteHistory => self.draw_button(
                    canvas,
                    target,
                    "Delete…",
                    ink(if hot { 0.2 } else { 0.11 }),
                    false,
                    dim,
                ),
                Control::OpenShortcuts | Control::OpenCorners => self.draw_button(
                    canvas,
                    target,
                    if p.control == Control::OpenShortcuts {
                        "Shortcuts…"
                    } else {
                        "Hot Corners…"
                    },
                    ink(if hot { 0.2 } else { 0.11 }),
                    false,
                    dim,
                ),
                Control::ClockOptions => self.draw_button(
                    canvas,
                    target,
                    "Clock Options…",
                    ink(if hot { 0.2 } else { 0.11 }),
                    false,
                    dim,
                ),
                c if p.check => self.draw_check(canvas, target, self.switched_on(c), dim),
                Control::Feature(feature) if chip_width(p.control).is_some() => {
                    self.draw_switch(canvas, target, self.switched_on(p.control), dim);
                    self.draw_chip(canvas, target, feature, dim);
                }
                c => self.draw_switch(canvas, target, self.switched_on(c), dim),
            }
        }
    }

    /// A thin bar at the page's right while there's more of it than fits.
    fn draw_scroll_bar(&self, canvas: &mut Pixmap) {
        let s = self.scale;
        let view = self.view_height();
        let total = self.layout().bottom;
        if total <= view + 0.5 {
            return;
        }
        let length = (view * view / total).max(24.0 * s);
        let at = HEADER * s + (view - length) * (self.scroll / (total - view));
        crate::render::fill_rounded(
            canvas,
            self.width - 8.0 * s,
            at + 2.0 * s,
            4.0 * s,
            length - 4.0 * s,
            2.0 * s,
            ink(0.27),
        );
    }

    /// Small pictures of the screen following Windows, light and dark, each over its name,
    /// the chosen one ringed in the accent.
    fn draw_looks(&self, canvas: &mut Pixmap, area: Rect) {
        let s = self.scale;
        let cell = area.width() / Appearance::ALL.len() as f32;
        for (i, look) in Appearance::ALL.into_iter().enumerate() {
            let cx = area.left() + cell * (i as f32 + 0.5);
            let Some(picture) = look_picture(s, look) else {
                continue;
            };
            let (w, h) = (picture.width() as f32, picture.height() as f32);
            let (x, y) = ((cx - w / 2.0).round(), area.top().round());
            crate::render::blit(canvas, &picture, x, y, 1.0);
            ring(canvas, x, y, w, h, 6.0 * s, 1.0, ink(0.12));
            let chosen = self.values.settings.appearance == look;
            if chosen {
                let out = 3.0 * s;
                let (w, h) = (w + 2.0 * out, h + 2.0 * out);
                let colour = crate::theme::accent_switch(255);
                ring(canvas, x - out, y - out, w, h, 8.5 * s, 2.5 * s, colour);
                // And a badge on its corner, for those who don't tell the ring from the rest.
                let corner = (x + w - 2.0 * out - 5.0 * s, y + h - 2.0 * out - 5.0 * s);
                self.draw_badge(canvas, corner.0, corner.1, 1.0);
            }
            write_centred(
                canvas,
                look.label(),
                11.0 * s,
                chosen,
                cx,
                area.bottom() - PICK_NAME / 2.0 * s,
                area.right() + INDENT * s,
                if chosen { 0.92 } else { 0.55 },
            );
        }
    }

    /// Pictures of glass, Clear and Tinted, each over its name, the chosen one ringed in the
    /// accent. They fade with `dim` while glass is off.
    fn draw_glass_looks(&self, canvas: &mut Pixmap, area: Rect, dim: f32) {
        let s = self.scale;
        let cell = area.width() / LiquidGlass::ALL.len() as f32;
        for (i, glass) in LiquidGlass::ALL.into_iter().enumerate() {
            let cx = area.left() + cell * (i as f32 + 0.5);
            let Some(picture) = glass_picture(s, glass) else {
                continue;
            };
            let (w, h) = (picture.width() as f32, picture.height() as f32);
            let (x, y) = ((cx - w / 2.0).round(), area.top().round());
            crate::render::blit(canvas, &picture, x, y, dim);
            ring(canvas, x, y, w, h, 6.0 * s, 1.0, ink(0.12 * dim));
            let chosen = self.values.settings.liquid_glass == glass;
            if chosen {
                let out = 3.0 * s;
                let (w, h) = (w + 2.0 * out, h + 2.0 * out);
                let mut colour = crate::theme::accent_switch(255);
                colour.apply_opacity(dim);
                ring(canvas, x - out, y - out, w, h, 8.5 * s, 2.5 * s, colour);
                // And a badge on its corner, for those who don't tell the ring from the rest.
                let corner = (x + w - 2.0 * out - 5.0 * s, y + h - 2.0 * out - 5.0 * s);
                self.draw_badge(canvas, corner.0, corner.1, dim);
            }
            write_centred(
                canvas,
                glass.label(),
                11.0 * s,
                chosen,
                cx,
                area.bottom() - PICK_NAME / 2.0 * s,
                area.right() + INDENT * s,
                if chosen { 0.92 } else { 0.62 } * dim,
            );
        }
    }

    /// Pictures of the screen, one for each choice of `scene`, each over its name, the chosen
    /// one ringed in the accent. They fade with `dim` while the choice is out of reach.
    fn draw_scenes(&self, canvas: &mut Pixmap, area: Rect, scene: Scene, dim: f32) {
        let s = self.scale;
        let picked = scene.picked(&self.values.settings, self.values.dock_hides);
        self.draw_pictures(
            canvas,
            area,
            Scene::COUNT,
            picked,
            dim,
            |i| settings_scenes::picture(s, scene, i, crate::theme::dark()),
            |i| scene.label(i),
        );
    }

    /// The menu bar's background: see-through or blurred.
    fn draw_bar_background(&self, canvas: &mut Pixmap, area: Rect, dim: f32) {
        let s = self.scale;
        let picked = usize::from(
            self.values
                .settings
                .features
                .has(Feature::MenuBarBackground),
        );
        self.draw_pictures(
            canvas,
            area,
            2,
            picked,
            dim,
            |i| settings_scenes::bar_background(s, i == 1, crate::theme::dark()),
            |i| ["See-Through", "Blurred"][i],
        );
    }

    /// The screen with the Dock as it is set up, drawn again as the settings change.
    fn draw_dock_preview(&self, canvas: &mut Pixmap, area: Rect, dim: f32) {
        let s = self.scale;
        let settings = &self.values.settings;
        let Some(picture) = settings_scenes::dock_preview(s, settings, crate::theme::dark()) else {
            return;
        };
        let (x, y) = (area.left().round(), area.top().round());
        crate::render::blit(canvas, &picture, x, y, dim);
        ring(
            canvas,
            x,
            y,
            picture.width() as f32,
            picture.height() as f32,
            6.0 * s,
            1.0,
            ink(0.12 * dim),
        );
    }

    /// A small picture left of `feature`'s switch showing what it does, drawn as it is
    /// switched now: the effect when on, without it when off.
    fn draw_chip(&self, canvas: &mut Pixmap, switch: Rect, feature: Feature, dim: f32) {
        if feature == Feature::MusicVisualizer {
            return self.draw_pill(canvas, switch, dim);
        }
        let Some(width) = chip_width(Control::Feature(feature)) else {
            return;
        };
        let on = self.switched_on(Control::Feature(feature));
        let s = self.scale;
        let (w, h) = (width * s, 22.0 * s);
        let (x, y) = (
            switch.left() - CHIP_GAP * s - w,
            switch.top() + switch.height() / 2.0 - h / 2.0,
        );
        let (cx, mid) = (x + w / 2.0, y + h / 2.0);
        crate::render::fill_rounded(canvas, x, y, w, h, h / 2.0, ink(0.10 * dim));
        ring(canvas, x, y, w, h, h / 2.0, 1.0, ink(0.14 * dim));
        let fade = |mut c: Color| {
            c.apply_opacity(dim);
            c
        };
        let fill = |canvas: &mut Pixmap, px: f32, py: f32, pw: f32, ph: f32, r: f32, c: Color| {
            crate::render::fill_rounded(canvas, px, py, pw * s, ph * s, r * s, c);
        };
        match feature {
            Feature::MenuBarBatteryPercent => {
                // A battery, with its percentage beside it when that shows.
                let left = if on { x + 11.0 * s } else { cx - 10.0 * s };
                let body = (18.0 * s, 9.0 * s);
                ring(
                    canvas,
                    left,
                    mid - body.1 / 2.0,
                    body.0,
                    body.1,
                    2.5 * s,
                    1.2 * s,
                    ink(0.7 * dim),
                );
                fill(
                    canvas,
                    left + 2.0 * s,
                    mid - 2.5 * s,
                    11.0,
                    5.0,
                    1.0,
                    ink(0.7 * dim),
                );
                fill(
                    canvas,
                    left + 19.0 * s,
                    mid - 2.0 * s,
                    1.6,
                    4.0,
                    0.8,
                    ink(0.7 * dim),
                );
                if on {
                    write(
                        canvas,
                        "87%",
                        10.5 * s,
                        false,
                        left + 25.0 * s,
                        mid,
                        0.8 * dim,
                        (30.0 * s) as u32,
                    );
                }
            }
            Feature::ShakePointer => {
                // The pointer, and when on, grown and blurred by the shake.
                let arrow = |canvas: &mut Pixmap, ax: f32, k: f32, alpha: f32| {
                    let (x0, y0) = (ax - 4.7 * k * s, mid - 7.5 * k * s);
                    let mut path = PathBuilder::new();
                    for (i, (px, py)) in [
                        (0.0, 0.0),
                        (0.0, 13.0),
                        (3.2, 10.0),
                        (5.6, 15.0),
                        (7.6, 14.0),
                        (5.3, 9.2),
                        (9.4, 9.2),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let (px, py) = (x0 + px * k * s, y0 + py * k * s);
                        if i == 0 {
                            path.move_to(px, py);
                        } else {
                            path.line_to(px, py);
                        }
                    }
                    path.close();
                    if let Some(path) = path.finish() {
                        canvas.fill_shape(&path, &crate::render::paint(ink(alpha * dim)));
                    }
                };
                if on {
                    arrow(canvas, cx - 9.0 * s, 0.9, 0.2);
                    arrow(canvas, cx + 9.0 * s, 0.9, 0.2);
                    arrow(canvas, cx, 1.0, 0.85);
                } else {
                    arrow(canvas, cx, 0.8, 0.7);
                }
            }
            Feature::LaunchBounce | Feature::AttentionBounce => {
                // An icon that hops off the ground when on; the attention one wears a badge.
                let ground = y + h - 4.5 * s;
                let side = 9.0 * s;
                let lift = if on { 5.0 * s } else { 0.0 };
                fill(
                    canvas,
                    cx - 11.0 * s,
                    ground,
                    22.0,
                    1.0,
                    0.5,
                    ink(0.25 * dim),
                );
                if on {
                    fill(
                        canvas,
                        cx - 3.5 * s,
                        ground + 1.5 * s,
                        7.0,
                        1.2,
                        0.6,
                        ink(0.18 * dim),
                    );
                }
                let top = ground - 0.5 * s - side - lift;
                if on {
                    // Short strokes at its sides, where it springs.
                    let stroke = Stroke {
                        width: 1.2 * s,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    let mut ticks = PathBuilder::new();
                    for dir in [-1.0f32, 1.0] {
                        ticks.move_to(cx + dir * 8.5 * s, top + side + 1.0 * s);
                        ticks.line_to(cx + dir * 11.5 * s, top + side + 3.5 * s);
                        ticks.move_to(cx + dir * 8.5 * s, top + side - 2.0 * s);
                        ticks.line_to(cx + dir * 12.0 * s, top + side - 2.0 * s);
                    }
                    if let Some(ticks) = ticks.finish() {
                        canvas.stroke_shape(&ticks, &crate::render::paint(ink(0.4 * dim)), &stroke);
                    }
                }
                crate::render::fill_rounded(
                    canvas,
                    cx - side / 2.0,
                    top,
                    side,
                    side,
                    2.4 * s,
                    fade(crate::theme::accent(255)),
                );
                if feature == Feature::AttentionBounce {
                    crate::render::circle(canvas, cx + side / 2.0, top, 2.9 * s, fade(rgb(RED)));
                }
            }
            Feature::Glass => {
                // Two colours behind a window: seen through it when on, hidden when it's solid.
                let shade = if crate::theme::dark() {
                    rgb((62, 62, 67))
                } else {
                    rgb((238, 238, 242))
                };
                crate::render::circle(
                    canvas,
                    cx - 7.0 * s,
                    mid + 0.5 * s,
                    4.8 * s,
                    fade(crate::theme::accent(255)),
                );
                crate::render::circle(
                    canvas,
                    cx + 7.0 * s,
                    mid - 1.0 * s,
                    4.2 * s,
                    fade(rgb((255, 159, 69))),
                );
                let (pw, ph) = (36.0 * s, 13.0 * s);
                let (px, py) = (cx - pw / 2.0, mid - ph / 2.0);
                if on {
                    crate::render::fill_rounded(
                        canvas,
                        px,
                        py,
                        pw,
                        ph,
                        3.5 * s,
                        fade(Color::from_rgba8(255, 255, 255, 120)),
                    );
                    ring(canvas, px, py, pw, ph, 3.5 * s, 1.0, ink(0.28 * dim));
                } else {
                    crate::render::fill_rounded(canvas, px, py, pw, ph, 3.5 * s, fade(shade));
                    ring(canvas, px, py, pw, ph, 3.5 * s, 1.0, ink(0.2 * dim));
                }
            }
            Feature::WallpaperTint => {
                // A window, grey, or taking a hue from the wallpaper beside it.
                let shade = if crate::theme::dark() {
                    (62, 62, 67)
                } else {
                    (238, 238, 242)
                };
                let wall = (255, 140, 66);
                let mixed = |a: u8, b: u8| (f32::from(a) * 0.62 + f32::from(b) * 0.38) as u8;
                let body = if on {
                    (
                        mixed(shade.0, wall.0),
                        mixed(shade.1, wall.1),
                        mixed(shade.2, wall.2),
                    )
                } else {
                    shade
                };
                crate::render::circle(canvas, x + 12.0 * s, mid, 5.0 * s, fade(rgb(wall)));
                let (pw, ph) = (26.0 * s, 13.0 * s);
                let (px, py) = (x + w - 7.0 * s - pw, mid - ph / 2.0);
                crate::render::fill_rounded(canvas, px, py, pw, ph, 3.5 * s, fade(rgb(body)));
                ring(canvas, px, py, pw, ph, 3.5 * s, 1.0, ink(0.2 * dim));
                fill(
                    canvas,
                    px + 3.0 * s,
                    py + 3.0 * s,
                    9.0,
                    1.6,
                    0.8,
                    ink(0.35 * dim),
                );
            }
            _ => {}
        }
    }

    /// A small Now Playing item beside the visualizer's switch: its bars when they are on,
    /// the play mark when not.
    fn draw_pill(&self, canvas: &mut Pixmap, switch: Rect, dim: f32) {
        let s = self.scale;
        let on = self.switched_on(Control::Feature(Feature::MusicVisualizer));
        let (w, h) = (118.0 * s, 22.0 * s);
        let (x, y) = (
            switch.left() - 18.0 * s - w,
            switch.top() + switch.height() / 2.0 - h / 2.0,
        );
        crate::render::fill_rounded(canvas, x, y, w, h, h / 2.0, ink(0.10 * dim));
        ring(canvas, x, y, w, h, h / 2.0, 1.0, ink(0.14 * dim));
        // Its cover, and two lines for the title and the artist.
        let side = 16.0 * s;
        crate::render::circle(
            canvas,
            x + 3.0 * s + side / 2.0,
            y + h / 2.0,
            side / 2.0,
            crate::theme::accent(255),
        );
        let line = |canvas: &mut Pixmap, at: f32, up: f32, long: f32, alpha: f32| {
            crate::render::fill_rounded(
                canvas,
                at,
                y + h / 2.0 + up * s,
                long * s,
                3.0 * s,
                1.5 * s,
                ink(alpha * dim),
            );
        };
        let at = x + 3.0 * s + side + 7.0 * s;
        line(canvas, at, -4.5, 40.0, 0.7);
        line(canvas, at, 1.5, 28.0, 0.35);
        let mark_x = x + w - 12.0 * s - crate::menubar::EQ_WIDTH * s;
        if on {
            crate::menubar::draw_equalizer(canvas, mark_x, y + h / 2.0, s, &[6, 12, 8, 10]);
        } else {
            let mark = 9.0 * s;
            crate::menubar::draw_play_mark(
                canvas,
                mark_x + (crate::menubar::EQ_WIDTH * s - mark) / 2.0,
                y + h / 2.0,
                mark,
                false,
            );
        }
    }

    /// `count` pictures side by side, the `picked` one ringed and ticked, each under its name.
    #[allow(clippy::too_many_arguments)]
    fn draw_pictures(
        &self,
        canvas: &mut Pixmap,
        area: Rect,
        count: usize,
        picked: usize,
        dim: f32,
        picture: impl Fn(usize) -> Option<Pixmap>,
        label: impl Fn(usize) -> &'static str,
    ) {
        let s = self.scale;
        let cell = area.width() / count as f32;
        for i in 0..count {
            let cx = area.left() + cell * (i as f32 + 0.5);
            let Some(picture) = picture(i) else {
                continue;
            };
            let (w, h) = (picture.width() as f32, picture.height() as f32);
            let (x, y) = ((cx - w / 2.0).round(), area.top().round());
            crate::render::blit(canvas, &picture, x, y, dim);
            ring(canvas, x, y, w, h, 6.0 * s, 1.0, ink(0.12 * dim));
            let chosen = picked == i;
            if chosen {
                let out = 3.0 * s;
                let (w, h) = (w + 2.0 * out, h + 2.0 * out);
                let mut colour = crate::theme::accent_switch(255);
                colour.apply_opacity(dim);
                ring(canvas, x - out, y - out, w, h, 8.5 * s, 2.5 * s, colour);
                // And a badge on its corner, for those who don't tell the ring from the rest.
                let corner = (x + w - 2.0 * out - 5.0 * s, y + h - 2.0 * out - 5.0 * s);
                self.draw_badge(canvas, corner.0, corner.1, dim);
            }
            write_centred(
                canvas,
                label(i),
                11.0 * s,
                chosen,
                cx,
                area.bottom() - PICK_NAME / 2.0 * s,
                area.right() + INDENT * s,
                if chosen { 0.92 } else { 0.62 } * dim,
            );
        }
    }

    /// Off, auto and the four seasons, each a small picture over its name.
    fn draw_season_choices(&self, canvas: &mut Pixmap, area: Rect) {
        let s = self.scale;
        let (width, height) = ((SEASON.0 * s).round(), (SEASON.1 * s).round());
        let picture = |i: usize| {
            let mut picture = Pixmap::new(width as u32, height as u32)?;
            let bytes = crate::seasons::preview(i as u8, width as u32, height as u32, s);
            // The season's pictures are blue first; these are red first.
            for (to, from) in picture
                .data_mut()
                .chunks_exact_mut(4)
                .zip(bytes.chunks_exact(4))
            {
                to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
            }
            Some(picture)
        };
        self.draw_pictures(
            canvas,
            area,
            SEASON_NAMES.len(),
            usize::from(self.values.settings.season),
            1.0,
            picture,
            |i| SEASON_NAMES[i],
        );
    }

    /// The picture at the top of General: the harbor, with Limani's name, its version and the
    /// button that looks for a newer one. `p` is its row, and `top` the page's top.
    fn draw_hero(&self, canvas: &mut Pixmap, p: &Placed, top: f32) {
        let s = self.scale;
        let (x, y) = (p.row.left().round(), (top + p.row.top()).round());
        let (width, height) = (p.row.width().round() as u32, p.row.height().round() as u32);
        let px = ((3.0 * s).floor() as u32).max(1);
        let view = harbour::View {
            dark: crate::theme::dark(),
            ms: 0,
            sky: true,
            boat: width.div_ceil(px) as i32 * 24 / 100,
        };
        let Some(mut hero) = harbour::picture(width, height, px, &view) else {
            return;
        };
        let room = width;
        // Each line in the middle of the picture, as the button is.
        let middle = |used: u32| ((width as f32 - used as f32) / 2.0).round();
        let name = text::Style {
            size: 34.0 * s,
            bold: true,
        };
        if let Some((glyphs, used)) = text::render_serif("Limani", &name, room) {
            over_picture(&mut hero, &glyphs, name.size, middle(used), 36.0 * s);
        }
        let said = crate::update::note().unwrap_or(concat!("Version ", env!("CARGO_PKG_VERSION")));
        let style = text::Style {
            size: 12.5 * s,
            bold: false,
        };
        if let Some((glyphs, used)) = render(said, &style, room) {
            over_picture(&mut hero, &glyphs, style.size, middle(used), 62.0 * s);
        }
        // The button: dark glass over the picture, whatever the theme.
        let at = p.target.left() - x;
        let (top_at, w, h) = (HERO_BUTTON_TOP * s, p.target.width(), p.target.height());
        let dim = if self.enabled(p.control) { 1.0 } else { 0.5 };
        let hot = self.hover == Hover::Control(p.control);
        let glass = Color::from_rgba8(10, 12, 30, if hot { 200 } else { 150 });
        crate::render::fill_rounded(&mut hero, at, top_at, w, h, h / 2.0, glass);
        ring(&mut hero, at, top_at, w, h, h / 2.0, 1.0, white(0.2));
        if let Some((glyphs, used)) = render(crate::update::button(), &style, w as u32) {
            let tx = at + (w - used as f32) / 2.0;
            let ty = top_at + (h - glyphs.height() as f32) / 2.0 - lift(style.size);
            crate::render::blit(&mut hero, &glyphs, tx, ty, dim);
        }
        // A search led here.
        if self.found == Some(p.control) {
            let (w, h, out) = (width as f32, height as f32, 1.5 * s);
            ring(
                &mut hero,
                out,
                out,
                w - 2.0 * out,
                h - 2.0 * out,
                CARD_RADIUS * s - out,
                3.0 * s,
                crate::theme::accent(255),
            );
        }
        round_off(&mut hero, CARD_RADIUS * s, None);
        crate::render::blit(canvas, &hero, x, y, 1.0);
    }

    /// The stage `width` by `height` pixels: the harbor, a Dock on its quay, and the Buddy
    /// that's picked strolling along it under its name.
    fn stage_picture(&self, width: u32, height: u32) -> Option<Pixmap> {
        let s = self.scale;
        let (w, h) = (width as f32, height as f32);
        let px = ((3.0 * s + 0.4).floor() as u32).max(1);
        let moving = animations();
        let ms = if moving { self.stage_ms } else { 0 };
        let view = harbour::View {
            dark: crate::theme::dark(),
            ms,
            sky: true,
            boat: width.div_ceil(px) as i32 * 24 / 100,
        };
        let mut stage = harbour::picture(width, height, px, &view)?;

        // A Dock of glass, with colored tiles for its icons.
        const ICONS: [u32; 10] = [
            0x5a5a62, 0x4284f4, 0xfbbc04, 0x9b6cda, 0x36a878, 0xec5b79, 0xfb8434, 0x3cc0d4,
            0x808ae4, 0xc86cac,
        ];
        let (dock_w, dock_h) = ((440.0 * s).min(w - 24.0 * s), 42.0 * s);
        let (x, y) = ((w - dock_w) / 2.0, h - 10.0 * s - dock_h);
        let round = CARD_RADIUS * s;
        let pane = white(if view.dark { 0.14 } else { 0.34 });
        crate::render::fill_rounded(&mut stage, x, y, dock_w, dock_h, round, pane);
        ring(&mut stage, x, y, dock_w, dock_h, round, 1.0, white(0.3));
        let (side, gap) = (30.0 * s, 7.0 * s);
        let count = (((dock_w - 16.0 * s + gap) / (side + gap)) as usize).min(ICONS.len());
        let row = count as f32 * (side + gap) - gap;
        for (i, &colour) in ICONS.iter().take(count).enumerate() {
            let at = (w - row) / 2.0 + i as f32 * (side + gap);
            let colour =
                Color::from_rgba8((colour >> 16) as u8, (colour >> 8) as u8, colour as u8, 255);
            let top = y + (dock_h - side) / 2.0;
            crate::render::fill_rounded(&mut stage, at, top, side, side, 10.0 * s, colour);
        }

        let settings = &self.values.settings;
        let index = usize::from(settings.buddy).checked_sub(1);
        if let Some(index) = index {
            let floats = crate::buddy::floats(index);
            let reach = (w * 0.26).min(w / 2.0 - 80.0 * s).max(0.0);
            let (away, face, left) = if moving {
                stroll(ms, reach)
            } else {
                (0.0, 0, false)
            };
            let face = if floats { 0 } else { face };
            let lift = if floats {
                (4.0 + 2.0 * (ms as f32 / 400.0).sin().round() * 2.0) * s
            } else {
                0.0
            };
            if let Some(picture) = crate::buddy::picture(index, face, settings.buddy_look(), 1) {
                let big = px as f32;
                let across = picture.width() as f32 * big;
                let from = (w / 2.0 + away - across / 2.0).round();
                let top = (h - 51.0 * s - picture.height() as f32 * big - lift).round();
                // Turned round by drawing it from its right edge leftwards.
                let turn = left && crate::buddy::turns(index, face >= crate::buddy::WALK);
                let (along, from) = if turn {
                    (-big, from + across)
                } else {
                    (big, from)
                };
                stage.draw_pixmap(
                    0,
                    0,
                    picture.as_ref(),
                    &PixmapPaint {
                        quality: FilterQuality::Nearest,
                        ..PixmapPaint::default()
                    },
                    Transform::from_row(along, 0.0, 0.0, big, from, top),
                    None,
                );
            }
        }
        let name = index.map_or_else(
            || "No Buddy".to_owned(),
            |i| buddy_label(crate::buddy::NAMES[i]),
        );
        let style = text::Style {
            size: 17.0 * s,
            bold: true,
        };
        if let Some((glyphs, _)) = render(&name, &style, (200.0 * s) as u32) {
            over_picture(&mut stage, &glyphs, style.size, 18.0 * s, 25.0 * s);
        }
        Some(stage)
    }

    /// The stage as it stands on the page, with nothing clear: what's put on the window when
    /// only the stage has moved.
    fn stage_over_page(&self, width: u32, height: u32) -> Option<Pixmap> {
        let mut stage = self.stage_picture(width, height)?;
        round_off(&mut stage, CARD_RADIUS * self.scale, Some(content()));
        Some(stage)
    }

    fn draw_buddy_preview(&self, canvas: &mut Pixmap, area: Rect) {
        let (width, height) = (area.width().round() as u32, area.height().round() as u32);
        if let Some(mut stage) = self.stage_picture(width, height) {
            round_off(&mut stage, CARD_RADIUS * self.scale, None);
            crate::render::blit(canvas, &stage, area.left(), area.top(), 1.0);
        }
    }

    /// None, and the Buddy wearing each accessory, over its name. One it has no room for shows
    /// the accessory alone, greyed out.
    fn draw_wear(&self, canvas: &mut Pixmap, area: Rect, dim: f32) {
        let s = self.scale;
        let cell = area.width() / WEAR_CHOICES as f32;
        let px = (s.round() as u32).max(1);
        // As in the roster, in the middle of the accent's 66 points, which start 2 above.
        let tall = (crate::buddy::SIDE * px) as f32;
        let picture_top = (area.top() + 31.0 * s - (tall + NAME_UNDER * 2.0 * s) / 2.0).round();
        let settings = &self.values.settings;
        // While it's off the cat stands in, greyed out.
        let index = usize::from(settings.buddy)
            .checked_sub(1)
            .or_else(|| crate::buddy::NAMES.iter().position(|&n| n == "cat"))
            .unwrap_or(0);
        // One it can't wear counts as none.
        let worn = settings.buddy_wear.filter(|wear| wear.fits(index));
        for i in 0..WEAR_CHOICES {
            let wear = i.checked_sub(1).map(|i| crate::buddy::Wear::ALL[i]);
            let cx = area.left() + cell * (i as f32 + 0.5);
            let fits = self.wearable(i);
            let fade = if fits { dim } else { dim * 0.6 };
            let chosen = wear == worn;
            if chosen {
                let mut fill = crate::theme::accent(255);
                fill.apply_opacity(dim);
                let (top, bottom) = chosen_span(picture_top, px, s);
                crate::render::fill_rounded(
                    canvas,
                    cx - cell / 2.0 + 2.0 * s,
                    top,
                    cell - 4.0 * s,
                    bottom - top,
                    CHOSEN_ROUND * s,
                    fill,
                );
            }
            let picture = match wear {
                Some(wear) if !fits => crate::buddy::accessory(wear, px * 2),
                _ => {
                    let look = crate::buddy::Look {
                        wear,
                        ..settings.buddy_look()
                    };
                    crate::buddy::picture(index, 0, look, px)
                }
            };
            if let Some(picture) = picture {
                let left = (cx - picture.width() as f32 / 2.0).round();
                let top = (picture_top + (tall - picture.height() as f32) / 2.0).round();
                crate::render::blit(canvas, &picture, left, top, fade);
            }
            let label = wear.map_or("None", crate::buddy::Wear::label);
            let mid = picture_top + tall + NAME_UNDER * s;
            if chosen {
                write_white_centred(canvas, label, 10.5 * s, true, cx, mid, fade);
            } else {
                let limit = area.right() + INDENT * s;
                write_centred(canvas, label, 10.5 * s, false, cx, mid, limit, 0.55 * fade);
            }
        }
    }

    /// Off, and each character's face, over its name, the chosen one on the accent.
    fn draw_buddies(&self, canvas: &mut Pixmap, area: Rect) {
        let s = self.scale;
        let cell = area.width() / BUDDY_PER_ROW as f32;
        let px = (s.round() as u32).max(1);
        // A picture and the name just under it, together in the middle of the cell.
        let tall = (crate::buddy::SIDE * px) as f32;
        let above = (((BUDDY_STRIDE - 2.0) * s - tall - NAME_UNDER * 2.0 * s) / 2.0).max(0.0);
        for i in 0..BUDDY_CHOICES {
            let (row, column) = (i / BUDDY_PER_ROW, i % BUDDY_PER_ROW);
            let cx = area.left() + cell * (column as f32 + 0.5);
            let top = area.top() + row as f32 * BUDDY_STRIDE * s;
            let value = in_cell(i);
            let chosen = self.values.settings.buddy == value;
            let picture_top = (top + s + above).round();
            if chosen {
                let (from, to) = chosen_span(picture_top, px, s);
                // Never into the rows above and below.
                let (from, to) = (from.max(top + s), to.min(top + (BUDDY_STRIDE - 1.0) * s));
                crate::render::fill_rounded(
                    canvas,
                    cx - cell / 2.0 + 2.0 * s,
                    from,
                    cell - 4.0 * s,
                    to - from,
                    CHOSEN_ROUND * s,
                    crate::theme::accent(255),
                );
            }
            let name = if i == 0 {
                // Off: an empty square with a slash through it.
                let side = tall - 4.0 * px as f32;
                let (x, y) = ((cx - side / 2.0).round(), picture_top + 4.0 * px as f32);
                let line = if chosen { white(0.7) } else { ink(0.25) };
                ring(canvas, x, y, side, side, 8.0 * s, 1.5 * s, line);
                let mut slash = PathBuilder::new();
                slash.move_to(x + side * 0.3, y + side * 0.7);
                slash.line_to(x + side * 0.7, y + side * 0.3);
                if let Some(slash) = slash.finish() {
                    let stroke = Stroke {
                        width: 1.5 * s,
                        ..Stroke::default()
                    };
                    canvas.stroke_path(
                        &slash,
                        &crate::render::paint(line),
                        &stroke,
                        Transform::identity(),
                        None,
                    );
                }
                "Off"
            } else {
                let look = crate::buddy::Look::default();
                let index = usize::from(value.saturating_sub(1));
                if let Some(picture) = crate::buddy::picture(index, 0, look, px) {
                    let left = (cx - picture.width() as f32 / 2.0).round();
                    crate::render::blit(canvas, &picture, left, picture_top, 1.0);
                }
                crate::buddy::NAMES[index]
            };
            let label = buddy_label(name);
            let mid = picture_top + tall + NAME_UNDER * s;
            if chosen {
                write_white_centred(canvas, &label, 11.0 * s, true, cx, mid, 1.0);
            } else {
                let limit = area.right() + INDENT * s;
                write_centred(canvas, &label, 11.0 * s, false, cx, mid, limit, 0.55);
            }
        }
    }

    /// A dot for each accent, the chosen one ringed and named under it. The name stays left
    /// of `limit`.
    /// A row of dots, one for each of `choices`, the one that is `chosen` ringed and named. A
    /// choice of none is the accent's own, drawn as a grey dot with the accent's colour inside;
    /// or, given `own`, that colour inside, named Original.
    fn draw_dots(
        &self,
        canvas: &mut Pixmap,
        area: Rect,
        limit: f32,
        choices: &[Option<Accent>],
        chosen: Option<Accent>,
        own: Option<Color>,
        dim: f32,
    ) {
        let s = self.scale;
        let cell = area.width() / choices.len() as f32;
        let cy = area.top() + DOT * s + 2.0 * s;
        let r = DOT * s;
        for (i, &choice) in choices.iter().enumerate() {
            let cx = area.left() + cell * (i as f32 + 0.5);
            match choice {
                Some(accent) => dot(canvas, cx, cy, r, accent, dim),
                None => {
                    crate::render::circle(canvas, cx, cy, r, ink(0.16 * dim));
                    match own {
                        Some(mut own) => {
                            own.apply_opacity(dim);
                            crate::render::circle(canvas, cx, cy, r * 0.5, own);
                        }
                        None => dot(canvas, cx, cy, r * 0.5, self.values.settings.accent, dim),
                    }
                }
            }
            ring(
                canvas,
                cx - r,
                cy - r,
                2.0 * r,
                2.0 * r,
                r,
                1.0,
                ink(0.12 * dim),
            );
            if choice != chosen {
                continue;
            }
            let r = (DOT + 3.0) * s;
            let mut colour = choice.and_then(Accent::colour).map_or(ink(0.55), rgb);
            colour.apply_opacity(dim);
            ring(canvas, cx - r, cy - r, 2.0 * r, 2.0 * r, r, 2.0 * s, colour);
            write_centred(
                canvas,
                match (choice, own) {
                    (None, Some(_)) => "Original",
                    _ => highlight_label(choice),
                },
                11.0 * s,
                false,
                cx,
                area.bottom() - PICK_NAME / 2.0 * s + 2.0 * s,
                limit,
                0.7 * dim,
            );
        }
    }

    /// The screen with a pop-up in each corner saying what that corner does.
    fn draw_corners(&self, canvas: &mut Pixmap, area: Rect, dim: f32) {
        let s = self.scale;
        if let Some(picture) = settings_scenes::corners(s, crate::theme::dark()) {
            let (x, y) = (area.left().round(), area.top().round());
            crate::render::blit(canvas, &picture, x, y, dim);
            ring(
                canvas,
                x,
                y,
                picture.width() as f32,
                picture.height() as f32,
                6.0 * s,
                1.0,
                ink(0.12 * dim),
            );
        }
        for (i, button) in corner_buttons(area).into_iter().enumerate() {
            let hot = self.hover == Hover::Control(Control::Corner(i));
            let said = self.values.settings.corners[i].label();
            self.draw_corner_button(canvas, button, said, hot, dim);
        }
    }

    /// One corner's pop-up: its words on a solid pill, with the pair of chevrons.
    fn draw_corner_button(
        &self,
        canvas: &mut Pixmap,
        area: Rect,
        words: &str,
        hot: bool,
        dim: f32,
    ) {
        let s = self.scale;
        let (x, y, w, h) = (area.left(), area.top(), area.width(), area.height());
        let mut fill = card_fill();
        fill.apply_opacity(0.97 * dim);
        crate::render::fill_rounded(
            canvas,
            x,
            y,
            w,
            h,
            6.0 * s,
            crate::theme::pick(rgb((58, 58, 63)), Color::WHITE),
        );
        crate::render::fill_rounded(canvas, x, y, w, h, 6.0 * s, fill);
        if hot {
            crate::render::fill_rounded(canvas, x, y, w, h, 6.0 * s, ink(0.10 * dim));
        }
        ring(
            canvas,
            x,
            y,
            w,
            h,
            6.0 * s,
            1.0,
            ink(if hot { 0.28 } else { 0.18 } * dim),
        );
        write(
            canvas,
            words,
            12.0 * s,
            false,
            x + 9.0 * s,
            y + h / 2.0,
            0.92 * dim,
            (w - 30.0 * s) as u32,
        );
        chevrons(canvas, x + w - 11.0 * s, y + h / 2.0, s, dim);
    }

    /// How the clock reads in the menu bar now, on a strip like it, kept up to date.
    fn draw_clock_preview(&self, canvas: &mut Pixmap, area: Rect, dim: f32) {
        let s = self.scale;
        let features = &self.values.settings.features;
        let text = crate::menubar::clock_text(
            features.has(Feature::MenuBarDate),
            crate::menubar::ClockFormat {
                weekday: features.has(Feature::ClockWeekday),
                seconds: features.has(Feature::ClockSeconds),
                hour24: features.has(Feature::Clock24Hour),
            },
        );
        let (x, y, w, h) = (
            area.left().round(),
            area.top().round(),
            area.width(),
            area.height(),
        );
        // The menu bar over the sky: its marks at the left, the clock at the right.
        if let Some(sky) =
            settings_scenes::strip(s, CLOCK_PREVIEW.0, CLOCK_PREVIEW.1, crate::theme::dark())
        {
            crate::render::blit(canvas, &sky, x, y, dim);
        }
        ring(canvas, x, y, w, h, 8.0 * s, 1.0, ink(0.12 * dim));
        let mid = y + h / 2.0;
        let mark = Color::from_rgba8(255, 255, 255, (230.0 * dim) as u8);
        crate::render::circle(canvas, x + 15.0 * s, mid, 3.2 * s, mark);
        for (at, long) in [(26.0, 26.0), (58.0, 20.0)] {
            crate::render::fill_rounded(
                canvas,
                x + at * s,
                mid - 2.0 * s,
                long * s,
                4.0 * s,
                2.0 * s,
                mark,
            );
        }
        write_white_at(canvas, &text, 13.0 * s, x + w - 14.0 * s, mid, dim);
    }

    /// A thin track filled up to a knob wider than it is tall, a dot under it for each tenth.
    fn draw_slider(&self, canvas: &mut Pixmap, area: Rect, fraction: f32, opacity: f32) {
        let s = self.scale;
        let (x, w) = (area.left(), area.width());
        let mid = (area.top() + area.bottom()) / 2.0;
        let (kw, kh, h) = (KNOB.0 * s, KNOB.1 * s, TRACK * s);
        // The knob's middle travels between the track's ends, half a knob in from each.
        let travel = w - kw;
        let at = x + kw / 2.0 + travel * fraction;
        let fade = |mut c: Color| {
            c.apply_opacity(opacity);
            c
        };
        for i in 0..=10 {
            let dot = x + kw / 2.0 + travel * i as f32 / 10.0;
            let c = crate::theme::rgba([255, 255, 255, 82], [0, 0, 0, 66]);
            crate::render::circle(canvas, dot, mid + 8.0 * s, s, fade(c));
        }
        let mut bar = |to: f32, colour: Color| {
            let top = mid - h / 2.0;
            crate::render::fill_rounded(canvas, x, top, to - x, h, h / 2.0, fade(colour));
        };
        bar(
            x + w,
            crate::theme::rgba([255, 255, 255, 51], [0, 0, 0, 16]),
        );
        bar(at, crate::theme::accent_switch(255));
        let (left, top) = (at - kw / 2.0, mid - kh / 2.0);
        let shadow = Color::from_rgba8(0, 0, 0, 40);
        crate::render::fill_rounded(
            canvas,
            left - 0.6 * s,
            top + 0.2 * s,
            kw + 1.2 * s,
            kh + 1.2 * s,
            kh / 2.0 + 0.6 * s,
            fade(shadow),
        );
        let knob = crate::theme::rgba([231, 232, 233, 255], [252, 253, 254, 255]);
        crate::render::fill_rounded(canvas, left, top, kw, kh, kh / 2.0, fade(knob));
        if let Some(rim) = rounded_rect(left + 0.5, top + 0.5, kw - 1.0, kh - 1.0, kh / 2.0) {
            let c = crate::theme::rgba([255, 255, 255, 255], [0, 0, 0, 24]);
            canvas.stroke_shape(&rim, &crate::render::paint(fade(c)), &Stroke::default());
        }
    }

    /// What the ends of a paired slider stand for, under its track at `mid`; Magnification's
    /// track starts at Off, with the smallest size a little along.
    fn draw_marks(&self, canvas: &mut Pixmap, control: Control, track: Rect, mid: f32) {
        let s = self.scale;
        let (size, faint) = (11.0 * s, 0.55);
        let (left, right) = (track.left(), track.right());
        let style = text::Style { size, bold: false };
        let wide =
            |text: &str| render(text, &style, track.width() as u32).map_or(0.0, |(_, w)| w as f32);
        let small = if control == Control::Magnify {
            write(
                canvas,
                "Off",
                size,
                false,
                left,
                mid,
                faint,
                track.width() as u32,
            );
            let inset = KNOB.0 / 2.0 * s;
            left + inset + (track.width() - 2.0 * inset) * MAGNIFY_FROM - wide("Small") / 2.0
        } else {
            left
        };
        write(
            canvas,
            "Small",
            size,
            false,
            small,
            mid,
            faint,
            track.width() as u32,
        );
        let large = right - wide("Large");
        write(
            canvas,
            "Large",
            size,
            false,
            large,
            mid,
            faint,
            track.width() as u32,
        );
    }

    /// A switch in the accent colour when on, grey when off, its white knob at the side it's set to.
    fn draw_switch(&self, canvas: &mut Pixmap, area: Rect, on: bool, opacity: f32) {
        let s = self.scale;
        let mut track = if on {
            crate::theme::accent_switch(255)
        } else {
            ink(0.2)
        };
        track.apply_opacity(opacity);
        crate::render::fill_rounded(
            canvas,
            area.left(),
            area.top(),
            area.width(),
            area.height(),
            area.height() / 2.0,
            track,
        );
        // A knob wider than it is tall, as the sliders'.
        let (w, h) = (KNOB.0 * s, KNOB.1 * s);
        let inset = (area.height() - h) / 2.0;
        let x = if on {
            area.right() - inset - w
        } else {
            area.left() + inset
        };
        let y = area.top() + inset;
        let fade = |mut c: Color| {
            c.apply_opacity(opacity);
            c
        };
        let shadow = fade(Color::from_rgba8(0, 0, 0, 60));
        let (sx, sy) = (x - 0.5 * s, y + 0.5 * s);
        crate::render::fill_rounded(canvas, sx, sy, w + s, h + 0.5 * s, h / 2.0, shadow);
        crate::render::fill_rounded(canvas, x, y, w, h, h / 2.0, fade(Color::WHITE));
    }

    /// A checkbox: ticked on the accent colour, or an empty rounded square.
    fn draw_check(&self, canvas: &mut Pixmap, area: Rect, on: bool, opacity: f32) {
        let s = self.scale;
        let mut fill = if on {
            crate::theme::accent_switch(255)
        } else {
            ink(0.14)
        };
        fill.apply_opacity(opacity);
        let (x, y, side) = (area.left(), area.top(), area.width());
        crate::render::fill_rounded(canvas, x, y, side, side, 4.0 * s, fill);
        if !on {
            ring(canvas, x, y, side, side, 4.0 * s, 1.0, ink(0.14 * opacity));
            return;
        }
        let mut tick = PathBuilder::new();
        tick.move_to(x + side * 0.24, y + side * 0.53);
        tick.line_to(x + side * 0.43, y + side * 0.71);
        tick.line_to(x + side * 0.76, y + side * 0.31);
        let stroke = Stroke {
            width: 1.9 * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        if let Some(tick) = tick.finish() {
            let mut colour = Color::WHITE;
            colour.apply_opacity(opacity);
            canvas.stroke_shape(&tick, &crate::render::paint(colour), &stroke);
        }
    }

    /// A round accent badge with a white tick, centred on `(cx, cy)`.
    fn draw_badge(&self, canvas: &mut Pixmap, cx: f32, cy: f32, opacity: f32) {
        let s = self.scale;
        let r = 7.5 * s;
        let mut fill = crate::theme::accent_switch(255);
        fill.apply_opacity(opacity);
        crate::render::circle(canvas, cx, cy, r, fill);
        let mut tick = PathBuilder::new();
        tick.move_to(cx - 3.6 * s, cy + 0.2 * s);
        tick.line_to(cx - 1.2 * s, cy + 2.6 * s);
        tick.line_to(cx + 3.6 * s, cy - 2.6 * s);
        let stroke = Stroke {
            width: 1.7 * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        if let Some(tick) = tick.finish() {
            let mut colour = Color::WHITE;
            colour.apply_opacity(opacity);
            canvas.stroke_shape(&tick, &crate::render::paint(colour), &stroke);
        }
    }

    /// A push button with `text` centred in it: white on a coloured `fill`, otherwise in ink.
    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &self,
        canvas: &mut Pixmap,
        area: Rect,
        text: &str,
        fill: Color,
        coloured: bool,
        opacity: f32,
    ) {
        let s = self.scale;
        let (x, y, w, h) = (area.left(), area.top(), area.width(), area.height());
        let mut fill = fill;
        fill.apply_opacity(opacity);
        crate::render::fill_rounded(canvas, x, y, w, h, h / 2.0, fill);
        let style = text::Style {
            size: 12.5 * s,
            bold: false,
        };
        if let Some((glyphs, used)) = render(text, &style, w as u32) {
            let (tx, ty) = (
                x + (w - used as f32) / 2.0,
                y + (h - glyphs.height() as f32) / 2.0 - lift(style.size),
            );
            if coloured {
                crate::render::blit(canvas, &glyphs, tx, ty, opacity);
            } else {
                crate::render::blit_text(canvas, &glyphs, tx, ty, opacity);
            }
        }
    }

    /// The size, in points, of a segmented control: every segment as wide as the longest name.
    fn segmented_size(&self, control: Control) -> (f32, f32) {
        let s = self.scale;
        let style = text::Style {
            size: 12.5 * s,
            bold: false,
        };
        let names = segments(control);
        if names.is_empty() {
            return (1.0, SEGMENT_HEIGHT);
        }
        let longest = names
            .iter()
            .filter_map(|name| render(name, &style, (CHOICE.0 * s) as u32))
            .map(|(_, used)| used as f32 / s)
            .fold(0.0, f32::max);
        let each = (longest + 2.0 * SEGMENT_PAD).max(SEGMENT_MIN).ceil();
        (each * names.len() as f32, SEGMENT_HEIGHT)
    }

    /// Which segment of a segmented control is on. An unticked menu bar item holds the one it
    /// would show when ticked again.
    fn segment_on(&self, control: Control) -> usize {
        let s = &self.values.settings;
        match control {
            Control::DownloadsView => crate::stack::View::ALL
                .iter()
                .position(|v| *v == s.downloads_view),
            Control::SidebarSize => SidebarSize::ALL.iter().position(|v| *v == s.sidebar),
            Control::WinKey => crate::settings::WinTap::ALL
                .iter()
                .position(|v| *v == s.win_key),
            Control::DockScreen => DockOn::fixed_choices(crate::shell::screens().len())
                .iter()
                .position(|v| *v == s.dock_on),
            Control::SeasonOver => Some(usize::from(s.has(Feature::SeasonDesktop))),
            Control::BarExtra(extra) => {
                let shown = match s.extras[extra as usize] {
                    Shown::Never => kept(extra),
                    shown => shown,
                };
                extra.choices()[1..].iter().position(|v| *v == shown)
            }
            _ => None,
        }
        .unwrap_or(0)
    }

    /// A row of segments in a track, the one that's on filled with the accent.
    fn draw_segmented(&self, canvas: &mut Pixmap, area: Rect, control: Control, opacity: f32) {
        let s = self.scale;
        let names = segments(control);
        if names.is_empty() {
            return;
        }
        let fade = |mut c: Color| {
            c.apply_opacity(opacity);
            c
        };
        let (x, y, w, h) = (area.left(), area.top(), area.width(), area.height());
        crate::render::fill_rounded(canvas, x, y, w, h, h / 2.0, fade(ink(0.1)));
        let each = w / names.len() as f32;
        let on = self.segment_on(control);
        let style = text::Style {
            size: 12.5 * s,
            bold: false,
        };
        for (i, name) in names.iter().enumerate() {
            let left = x + each * i as f32;
            if i == on {
                let inset = 2.0 * s;
                crate::render::fill_rounded(
                    canvas,
                    left + inset,
                    y + inset,
                    each - 2.0 * inset,
                    h - 2.0 * inset,
                    h / 2.0 - inset,
                    fade(crate::theme::accent_switch(255)),
                );
            }
            if let Some((glyphs, used)) = render(name, &style, each as u32) {
                let tx = left + (each - used as f32) / 2.0;
                let ty = y + (h - glyphs.height() as f32) / 2.0 - lift(style.size);
                if i == on {
                    crate::render::blit(canvas, &glyphs, tx, ty, opacity);
                } else {
                    crate::render::blit_text(canvas, &glyphs, tx, ty, 0.85 * opacity);
                }
            }
        }
    }

    /// A pop-up showing `text` at its right, then the up-and-down chevrons on a disc, as
    /// System Settings draws one: no box, only a wash while the pointer is on it.
    fn draw_choice(&self, canvas: &mut Pixmap, area: Rect, text: &str, hot: bool, opacity: f32) {
        let s = self.scale;
        let (y, h) = (area.top(), area.height());
        let style = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        let room = ((CHOICE.0 - CHOICE_EXTRA) * s) as u32;
        let Some((glyphs, used)) = render(text, &style, room) else {
            return;
        };
        let r = 8.0 * s;
        let (cx, cy) = (area.right() - r, y + h / 2.0);
        let left = cx - r - 6.0 * s - used as f32;
        let fade = |mut c: Color| {
            c.apply_opacity(opacity);
            c
        };
        if hot {
            let (x, w) = (left - 8.0 * s, area.right() - left + 11.0 * s);
            crate::render::fill_rounded(canvas, x, y, w, h, h / 2.0, fade(ink(0.08)));
        }
        let top = cy - glyphs.height() as f32 / 2.0 - lift(style.size);
        crate::render::blit_text(canvas, &glyphs, left, top, 0.92 * opacity);
        crate::render::circle(canvas, cx, cy, r, fade(ink(if hot { 0.18 } else { 0.11 })));
        chevrons(canvas, cx, cy, s, opacity);
    }

    fn paint(&self) {
        let hwnd = self.hwnd;
        let mut ps = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(hwnd, &mut ps) };
        self.paint_to(dc, ps.rcPaint);
        unsafe {
            let _ = EndPaint(hwnd, &ps);
        }
    }

    /// Puts on `dc` what `dirty` asks for.
    fn paint_to(&self, dc: HDC, dirty: RECT) {
        // The stage's timer asks for the stage alone: the rest stays as it is.
        let on_stage = self.stage_place().filter(|&(x, y, width, height)| {
            let header = (HEADER * self.scale).ceil() as i32;
            !self.news
                && dirty.left >= x
                && dirty.right <= x + width as i32
                && dirty.top >= y.max(header)
                && dirty.bottom <= y + height as i32
        });
        let (picture, x, y, from) = match on_stage {
            Some((x, y, width, height)) => {
                // What's under the header stays under it.
                let from = ((HEADER * self.scale).ceil() as i32 - y).max(0) as u32;
                (self.stage_over_page(width, height), x, y, from)
            }
            None => (self.draw(), 0, 0, 0),
        };
        if let Some(mut canvas) = picture {
            // Windows wants blue, green, red; the picture is opaque, so no alpha to undo. It's
            // turned where it is: a copy would be the window's size again.
            let skip = from.min(canvas.height()) as usize * canvas.width() as usize * 4;
            let (width, lines) = (canvas.width(), canvas.height().saturating_sub(from));
            let bits = &mut canvas.data_mut()[skip..];
            for pixel in bits.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(lines as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            unsafe {
                SetDIBitsToDevice(
                    dc,
                    x,
                    y + from as i32,
                    width,
                    lines,
                    0,
                    0,
                    0,
                    lines,
                    bits.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                );
            }
        }
    }
}

/// Writes `text` in ink at `opacity`, its left at `x` and its middle at `mid`.
#[allow(clippy::too_many_arguments)]
/// A pair of chevrons, one up and one down, centred on `(cx, cy)`.
fn chevrons(canvas: &mut Pixmap, cx: f32, cy: f32, s: f32, opacity: f32) {
    let fade = |mut c: Color| {
        c.apply_opacity(opacity);
        c
    };
    let mut path = PathBuilder::new();
    path.move_to(cx - 2.5 * s, cy - 1.5 * s);
    path.line_to(cx, cy - 4.0 * s);
    path.line_to(cx + 2.5 * s, cy - 1.5 * s);
    path.move_to(cx - 2.5 * s, cy + 1.5 * s);
    path.line_to(cx, cy + 4.0 * s);
    path.line_to(cx + 2.5 * s, cy + 1.5 * s);
    if let Some(path) = path.finish() {
        let stroke = Stroke {
            width: 1.3 * s,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_shape(&path, &crate::render::paint(fade(ink(0.85))), &stroke);
    }
}

fn write(
    canvas: &mut Pixmap,
    text: &str,
    size: f32,
    bold: bool,
    x: f32,
    mid: f32,
    opacity: f32,
    max_width: u32,
) {
    let style = text::Style { size, bold };
    if let Some((glyphs, _)) = render(text, &style, max_width.max(1)) {
        let y = mid - glyphs.height() as f32 / 2.0 - lift(size);
        crate::render::blit_text(canvas, &glyphs, x, y, opacity);
    }
}

/// Writes `text` in white with its right end at `right`, for a clock over the sky.
fn write_white_at(canvas: &mut Pixmap, text: &str, size: f32, right: f32, mid: f32, opacity: f32) {
    let style = text::Style { size, bold: false };
    if let Some((glyphs, used)) = render(text, &style, (size * 24.0) as u32) {
        let y = mid - glyphs.height() as f32 / 2.0 - lift(size);
        crate::render::blit(canvas, &glyphs, right - used as f32, y, opacity);
    }
}

/// Writes `text` in white, as `write` does, for the accent of a chosen row.
fn write_white(canvas: &mut Pixmap, text: &str, size: f32, x: f32, mid: f32, max_width: u32) {
    let style = text::Style { size, bold: false };
    if let Some((glyphs, _)) = render(text, &style, max_width.max(1)) {
        let y = mid - glyphs.height() as f32 / 2.0 - lift(size);
        crate::render::blit(canvas, &glyphs, x, y, 1.0);
    }
}

/// Writes `text` in white, centred on `cx` as `write_centred` does.
fn write_white_centred(
    canvas: &mut Pixmap,
    text: &str,
    size: f32,
    bold: bool,
    cx: f32,
    mid: f32,
    opacity: f32,
) {
    let style = text::Style { size, bold };
    if let Some((glyphs, used)) = render(text, &style, (size * 12.0) as u32) {
        let y = mid - glyphs.height() as f32 / 2.0 - lift(size);
        crate::render::blit(canvas, &glyphs, cx - used as f32 / 2.0, y, opacity);
    }
}

/// Writes a drawn text in white with its shadow, its left at `x` and its middle at `mid`.
fn over_picture(canvas: &mut Pixmap, glyphs: &Pixmap, size: f32, x: f32, mid: f32) {
    let y = mid - glyphs.height() as f32 / 2.0 - lift(size);
    let shade = crate::render::tinted(glyphs, (0, 0, 0));
    let off = (size / 14.0).round().max(1.0);
    // A halo all round, and more below, so the words read over a light sky too.
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        crate::render::blit(canvas, &shade, x + dx, y + dy, 0.3);
    }
    crate::render::blit(canvas, &shade, x + off, y + off, 0.45);
    crate::render::blit(canvas, glyphs, x, y, 1.0);
}

/// Whether Windows' animation effects are on.
fn animations() -> bool {
    let mut on = windows::core::BOOL::from(true);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    on.as_bool()
}

/// Rounds `picture`'s corners to radius `round`, letting `under` show outside them, or
/// nothing. Only the corners are gone over.
fn round_off(picture: &mut Pixmap, round: f32, under: Option<(u8, u8, u8)>) {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let round = round.min(w as f32 / 2.0).min(h as f32 / 2.0).max(0.0);
    let side = (round.ceil() as usize).min(w).min(h);
    let under = under.map_or([0; 4], |(r, g, b)| [r, g, b, 255]);
    let data = picture.data_mut();
    for y in 0..side {
        for x in 0..side {
            let off = (round - x as f32 - 0.5).hypot(round - y as f32 - 0.5);
            // How much of the pixel is inside the curve.
            let inside = (round - off + 0.5).clamp(0.0, 1.0);
            if inside >= 1.0 {
                continue;
            }
            for (column, row) in [
                (x, y),
                (w - 1 - x, y),
                (x, h - 1 - y),
                (w - 1 - x, h - 1 - y),
            ] {
                let pixel = &mut data[(row * w + column) * 4..][..4];
                for (c, &other) in pixel.iter_mut().zip(&under) {
                    *c = (f32::from(*c) * inside + f32::from(other) * (1.0 - inside)).round() as u8;
                }
            }
        }
    }
}

/// Where the Buddy is on its stage `ms` into its stroll, which goes `reach` either side of
/// the middle: how far from the middle, its picture, and whether it faces left.
fn stroll(ms: u64, reach: f32) -> (f32, u32, bool) {
    let c = ms % 12_000;
    let step = crate::buddy::WALK + (ms / 125 % 4) as u32;
    let between = |from: f32, to: f32, start: u64, lasts: u64| {
        from + (to - from) * (c - start) as f32 / lasts as f32
    };
    match c {
        0..3000 => (0.0, u32::from(c % 1500 >= 1340), false),
        3000..5500 => (between(0.0, reach, 3000, 2500), step, false),
        // It smiles at the far end.
        5500..6500 => (reach, 2, false),
        6500..10_500 => (between(reach, -reach, 6500, 4000), step, true),
        10_500..11_000 => (-reach, 0, true),
        _ => (between(-reach, 0.0, 11_000, 1000), step, false),
    }
}

/// A rounded tile shaded from one colour to another, under a white sign.
fn draw_back(
    canvas: &mut Pixmap,
    (top, bottom): ((u8, u8, u8), (u8, u8, u8)),
    x: f32,
    y: f32,
    side: f32,
    opacity: f32,
) {
    let Some(tile) = rounded_rect(x, y, side, side, side * 5.5 / 24.0) else {
        return;
    };
    let fade = |colour| {
        let mut colour = rgb(colour);
        colour.apply_opacity(opacity);
        colour
    };
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.shader = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + side),
        vec![
            GradientStop::new(0.0, fade(top)),
            GradientStop::new(1.0, fade(bottom)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or_else(|| tiny_skia::Shader::SolidColor(fade(bottom)));
    canvas.fill_shape(&tile, &paint);
}

/// A menu bar item's icon, its sign drawn on a 24-point grid as the pages' are.
fn draw_sign(canvas: &mut Pixmap, sign: Sign, x: f32, y: f32, side: f32, opacity: f32) {
    const GREY: ((u8, u8, u8), (u8, u8, u8)) = ((161, 161, 166), (110, 110, 115));
    let tile = match sign {
        Sign::Clock | Sign::ControlCenter | Sign::Spotlight | Sign::Language => GREY,
        Sign::Sound => ((255, 107, 138), (224, 36, 79)),
        Sign::Network | Sign::Wifi => ((74, 163, 255), (10, 108, 240)),
        Sign::Battery | Sign::Charge => ((99, 214, 112), (36, 168, 62)),
        Sign::Playing => ((255, 105, 97), (222, 49, 49)),
        Sign::Stats => GREY,
        Sign::Tray => ((125, 122, 255), (75, 71, 214)),
        Sign::Focus => ((125, 122, 255), (75, 71, 214)),
        Sign::Bluetooth => ((74, 163, 255), (10, 108, 240)),
        Sign::Display => ((90, 200, 250), (30, 140, 220)),
        Sign::Mirroring => GREY,
        Sign::Timer => ((255, 159, 69), (240, 100, 10)),
        Sign::Applications => ((125, 122, 255), (75, 71, 214)),
        Sign::Gear => GREY,
        Sign::Folders => ((90, 200, 250), (30, 140, 220)),
        Sign::Documents => ((255, 204, 0), (240, 160, 0)),
        Sign::Calculator => ((99, 99, 102), (58, 58, 60)),
        Sign::Web => ((74, 163, 255), (10, 108, 240)),
        Sign::Start => ((74, 163, 255), (10, 108, 240)),
        Sign::Downloads => ((99, 214, 112), (36, 168, 62)),
        Sign::RecycleBin => GREY,
        Sign::Recent | Sign::Group => ((255, 159, 69), (240, 100, 10)),
        Sign::Indicator => ((90, 200, 250), (30, 140, 220)),
        Sign::Badge => ((125, 122, 255), (75, 71, 214)),
        Sign::CustomIcon => ((255, 107, 138), (224, 36, 79)),
        Sign::Shortcut | Sign::Hide => GREY,
        Sign::Clipboard => ((255, 204, 0), (240, 160, 0)),
        Sign::Numbers => ((74, 163, 255), (10, 108, 240)),
        Sign::Switcher => ((125, 122, 255), (75, 71, 214)),
        Sign::Cycle => ((90, 200, 250), (30, 140, 220)),
        Sign::ForceQuit => ((255, 105, 97), (222, 49, 49)),
        Sign::QuickLook => ((99, 214, 112), (36, 168, 62)),
        Sign::Screenshot => ((99, 99, 102), (58, 58, 60)),
    };
    draw_back(canvas, tile, x, y, side, opacity);

    let k = side / 24.0;
    let (cx, cy) = (x + 12.0 * k, y + 12.0 * k);
    let white = white(opacity);
    let mut dark = rgb(tile.1);
    dark.apply_opacity(opacity);
    let fill = |canvas: &mut Pixmap, px: f32, py: f32, w: f32, h: f32, r: f32, colour: Color| {
        crate::render::fill_rounded(canvas, x + px * k, y + py * k, w * k, h * k, r * k, colour);
    };
    let line = |canvas: &mut Pixmap, points: &[(f32, f32)], width: f32, colour: Color| {
        let mut path = PathBuilder::new();
        for (i, &(px, py)) in points.iter().enumerate() {
            let (px, py) = (x + px * k, y + py * k);
            if i == 0 {
                path.move_to(px, py);
            } else {
                path.line_to(px, py);
            }
        }
        let stroke = Stroke {
            width: width * k,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        if let Some(path) = path.finish() {
            canvas.stroke_shape(&path, &crate::render::paint(colour), &stroke);
        }
    };
    match sign {
        Sign::Clock => {
            crate::render::circle(canvas, cx, cy, 8.0 * k, white);
            line(
                canvas,
                &[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)],
                1.8,
                dark,
            );
        }
        Sign::ControlCenter => crate::glyphs::switches(canvas, cx, cy, k * 1.05, white),
        Sign::Spotlight => crate::glyphs::magnifier(canvas, cx, cy, k * 1.05, white),
        Sign::Sound => {
            crate::glyphs::speaker(canvas, x + 4.5 * k, cy, k, white, 2, false);
        }
        Sign::Network => crate::glyphs::wired(canvas, cx, cy, k * 0.95, white),
        Sign::Charge => crate::glyphs::mouse(canvas, cx, cy, k, white),
        Sign::Wifi => crate::glyphs::wifi(canvas, cx, cy, k, 3, white, white),
        Sign::Battery => {
            if let Some(body) = rounded_rect(x + 3.5 * k, y + 7.5 * k, 15.0 * k, 9.0 * k, 2.5 * k) {
                let stroke = Stroke {
                    width: 1.4 * k,
                    ..Stroke::default()
                };
                canvas.stroke_shape(&body, &crate::render::paint(white), &stroke);
            }
            fill(canvas, 5.5, 9.5, 9.0, 5.0, 1.0, white);
            fill(canvas, 19.5, 10.0, 1.8, 4.0, 0.9, white);
        }
        Sign::Language => {
            fill(canvas, 4.0, 4.5, 16.0, 15.0, 3.5, white);
            line(canvas, &[(8.5, 16.0), (12.0, 8.0), (15.5, 16.0)], 1.8, dark);
            line(canvas, &[(10.0, 13.2), (14.0, 13.2)], 1.6, dark);
        }
        Sign::Playing => {
            for (i, height) in [6.0, 12.0, 9.0, 15.0, 7.0].into_iter().enumerate() {
                let px = 5.0 + 3.0 * i as f32;
                fill(canvas, px, 12.0 - height / 2.0, 2.0, height, 1.0, white);
            }
        }
        Sign::Focus => crate::control::draw_moon(canvas, cx, cy, k * 1.05, white),
        Sign::Bluetooth => crate::control::draw_bluetooth(canvas, cx, cy, k * 0.95, white),
        Sign::Display => crate::glyphs::display(canvas, cx, cy, k, white),
        Sign::Mirroring => crate::control::draw_mirroring(canvas, cx, cy, k * 0.95, white),
        Sign::Timer => crate::glyphs::timer(canvas, cx, cy, k * 1.05, white),
        Sign::Stats => {
            for (px, height) in [(5.5, 6.0), (10.5, 13.0), (15.5, 9.5)] {
                fill(canvas, px, 18.5 - height, 3.0, height, 1.0, white);
            }
        }
        Sign::Tray => {
            for (px, py) in [(5.0, 5.0), (13.0, 5.0), (5.0, 13.0), (13.0, 13.0)] {
                fill(canvas, px, py, 6.0, 6.0, 1.8, white);
            }
        }
        Sign::Applications => {
            for row in 0..3 {
                for column in 0..3 {
                    let (px, py) = (4.8 + 5.0 * column as f32, 4.8 + 5.0 * row as f32);
                    fill(canvas, px, py, 3.6, 3.6, 1.0, white);
                }
            }
        }
        Sign::Start => {
            for (px, py) in [(5.0, 5.0), (12.5, 5.0), (5.0, 12.5), (12.5, 12.5)] {
                fill(canvas, px, py, 6.5, 6.5, 0.8, white);
            }
        }
        Sign::Downloads => {
            line(canvas, &[(12.0, 4.5), (12.0, 14.5)], 1.9, white);
            line(
                canvas,
                &[(7.8, 10.5), (12.0, 14.7), (16.2, 10.5)],
                1.9,
                white,
            );
            line(canvas, &[(6.0, 19.0), (18.0, 19.0)], 1.9, white);
        }
        Sign::RecycleBin => {
            line(canvas, &[(5.5, 7.5), (18.5, 7.5)], 1.8, white);
            line(canvas, &[(9.8, 5.0), (14.2, 5.0)], 1.8, white);
            fill(canvas, 7.0, 9.5, 10.0, 10.0, 2.2, white);
            for px in [10.0, 14.0] {
                line(canvas, &[(px, 12.0), (px, 16.5)], 1.3, dark);
            }
        }
        Sign::Recent => {
            crate::render::circle(canvas, cx, cy, 8.0 * k, white);
            line(
                canvas,
                &[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)],
                1.8,
                dark,
            );
        }
        Sign::Group => {
            fill(canvas, 4.5, 4.5, 15.0, 15.0, 3.6, white);
            for (px, py) in [(7.4, 7.4), (12.6, 7.4), (7.4, 12.6), (12.6, 12.6)] {
                fill(canvas, px, py, 4.0, 4.0, 1.2, dark);
            }
        }
        Sign::Indicator => {
            fill(canvas, 5.5, 4.5, 13.0, 11.5, 3.2, white);
            crate::render::circle(canvas, cx, y + 19.5 * k, 1.9 * k, white);
        }
        Sign::Badge => {
            fill(canvas, 4.5, 6.5, 13.5, 13.0, 3.4, white);
            crate::render::circle(canvas, x + 17.0 * k, y + 7.0 * k, 4.6 * k, white);
            crate::render::circle(canvas, x + 17.0 * k, y + 7.0 * k, 3.3 * k, rgb(RED));
        }
        Sign::CustomIcon => {
            fill(canvas, 4.5, 5.5, 15.0, 13.0, 2.8, white);
            line(
                canvas,
                &[
                    (6.5, 16.5),
                    (10.0, 12.0),
                    (13.0, 15.0),
                    (15.0, 13.0),
                    (17.5, 16.5),
                ],
                1.5,
                dark,
            );
            crate::render::circle(canvas, x + 9.0 * k, y + 9.5 * k, 1.5 * k, dark);
        }
        Sign::Shortcut => {
            fill(canvas, 3.5, 6.5, 17.0, 11.0, 2.6, white);
            for (px, py) in [(6.2, 9.0), (9.8, 9.0), (13.4, 9.0)] {
                fill(canvas, px, py, 2.6, 2.4, 0.7, dark);
            }
            fill(canvas, 7.0, 13.0, 10.0, 2.4, 0.8, dark);
        }
        Sign::Clipboard => {
            fill(canvas, 5.5, 5.0, 13.0, 15.5, 2.4, white);
            fill(canvas, 9.0, 3.2, 6.0, 4.0, 1.4, dark);
            for py in [11.0, 14.0, 17.0] {
                line(canvas, &[(8.5, py), (15.5, py)], 1.3, dark);
            }
        }
        Sign::Numbers => {
            line(canvas, &[(9.2, 8.6), (13.0, 5.8), (13.0, 18.0)], 2.2, white);
            line(canvas, &[(9.5, 18.0), (16.5, 18.0)], 2.2, white);
        }
        Sign::Switcher => {
            fill(canvas, 3.5, 7.5, 11.5, 9.0, 2.2, white);
            fill(canvas, 9.0, 11.0, 11.5, 9.0, 2.2, white);
            fill(canvas, 10.6, 12.6, 8.3, 5.8, 1.2, dark);
        }
        Sign::Cycle => {
            let stroke = Stroke {
                width: 2.0 * k,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            let mut arc = PathBuilder::new();
            crate::render::arc(&mut arc, cx, cy, 6.6 * k, 40.0, 320.0, 28);
            if let Some(arc) = arc.finish() {
                canvas.stroke_shape(&arc, &crate::render::paint(white), &stroke);
            }
            line(
                canvas,
                &[(17.3, 19.3), (17.7, 15.4), (14.0, 16.4)],
                1.9,
                white,
            );
        }
        Sign::ForceQuit => {
            crate::render::circle(canvas, cx, cy, 8.0 * k, white);
            line(canvas, &[(8.8, 8.8), (15.2, 15.2)], 2.0, dark);
            line(canvas, &[(15.2, 8.8), (8.8, 15.2)], 2.0, dark);
        }
        Sign::Hide => {
            fill(canvas, 4.0, 5.5, 16.0, 13.0, 2.8, white);
            line(canvas, &[(8.0, 15.0), (16.0, 15.0)], 2.0, dark);
        }
        Sign::QuickLook => {
            let stroke = Stroke {
                width: 1.7 * k,
                ..Stroke::default()
            };
            let mut eye = PathBuilder::new();
            if let Some(oval) = Rect::from_xywh(x + 3.5 * k, y + 7.0 * k, 17.0 * k, 10.0 * k) {
                eye.push_oval(oval);
            }
            if let Some(eye) = eye.finish() {
                canvas.stroke_shape(&eye, &crate::render::paint(white), &stroke);
            }
            crate::render::circle(canvas, cx, cy, 2.6 * k, white);
        }
        Sign::Screenshot => {
            for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let (ex, ey) = (12.0 + sx * 7.5, 12.0 + sy * 7.5);
                line(
                    canvas,
                    &[(ex - sx * 4.0, ey), (ex, ey), (ex, ey - sy * 4.0)],
                    1.9,
                    white,
                );
            }
            crate::render::circle(canvas, cx, cy, 2.3 * k, white);
        }
        Sign::Gear => gear(canvas, cx, cy + 0.5 * k, k * 0.9, white),
        Sign::Folders => {
            fill(canvas, 3.5, 5.5, 8.0, 5.0, 1.8, white);
            fill(canvas, 3.5, 8.0, 17.0, 11.0, 2.4, white);
        }
        Sign::Documents => {
            fill(canvas, 6.5, 4.0, 11.0, 16.0, 2.0, white);
            for py in [9.0, 12.0, 15.0] {
                line(canvas, &[(9.2, py), (14.8, py)], 1.4, dark);
            }
        }
        Sign::Calculator => {
            fill(canvas, 5.5, 3.5, 13.0, 17.0, 2.6, white);
            fill(canvas, 7.5, 5.8, 9.0, 3.4, 1.0, dark);
            for row in 0..3 {
                for column in 0..3 {
                    let (px, py) = (7.6 + 3.4 * column as f32, 11.0 + 3.0 * row as f32);
                    fill(canvas, px, py, 2.2, 2.0, 0.6, dark);
                }
            }
        }
        Sign::Web => {
            let stroke = Stroke {
                width: 1.5 * k,
                ..Stroke::default()
            };
            let mut globe = PathBuilder::new();
            globe.push_circle(cx, cy, 7.5 * k);
            if let Some(globe) = globe.finish() {
                canvas.stroke_shape(&globe, &crate::render::paint(white), &stroke);
            }
            let mut meridian = PathBuilder::new();
            if let Some(oval) = Rect::from_xywh(cx - 3.2 * k, cy - 7.5 * k, 6.4 * k, 15.0 * k) {
                meridian.push_oval(oval);
            }
            if let Some(meridian) = meridian.finish() {
                canvas.stroke_shape(&meridian, &crate::render::paint(white), &stroke);
            }
            line(canvas, &[(4.5, 12.0), (19.5, 12.0)], 1.5, white);
        }
    }
}

/// A gear: eight teeth round a ring, `k` the size of a point on the 24-point grid.
fn gear(canvas: &mut Pixmap, cx: f32, cy: f32, k: f32, ink: Color) {
    let solid = crate::render::paint(ink);
    let mut teeth = PathBuilder::new();
    for i in 0..8 {
        let a = (i as f32 * 45.0).to_radians();
        let (dx, dy) = (a.cos(), a.sin());
        let (nx, ny) = (-dy, dx);
        let (inner, outer, half) = (4.5 * k, 8.4 * k, 1.5 * k);
        teeth.move_to(cx + dx * inner + nx * half, cy + dy * inner + ny * half);
        teeth.line_to(cx + dx * outer + nx * half, cy + dy * outer + ny * half);
        teeth.line_to(cx + dx * outer - nx * half, cy + dy * outer - ny * half);
        teeth.line_to(cx + dx * inner - nx * half, cy + dy * inner - ny * half);
        teeth.close();
    }
    if let Some(teeth) = teeth.finish() {
        canvas.fill_path(
            &teeth,
            &solid,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let mut ring = PathBuilder::new();
    ring.push_circle(cx, cy, 4.6 * k);
    if let Some(ring) = ring.finish() {
        let pen = Stroke {
            width: 3.0 * k,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(&ring, &solid, &pen, Transform::identity(), None);
    }
}

/// A page's icon: its white sign on a rounded tile shaded from one colour to another, as
/// System Settings draws them.
fn draw_tile(canvas: &mut Pixmap, page: &Page, x: f32, y: f32, side: f32) {
    draw_back(canvas, page.tile, x, y, side, 1.0);

    // The sign, drawn on a 24-point grid.
    let k = side / 24.0;
    let p = |px: f32, py: f32| (x + px * k, y + py * k);
    let fill = |canvas: &mut Pixmap, px: f32, py: f32, w: f32, h: f32, r: f32, alpha: f32| {
        let (fx, fy) = p(px, py);
        crate::render::fill_rounded(canvas, fx, fy, w * k, h * k, r * k, white(alpha));
    };
    let pen = |width: f32| Stroke {
        width: width * k,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let solid = crate::render::paint(Color::WHITE);
    match page.glyph {
        Glyph::Paw => {
            // Four toes over the pad.
            let mut path = PathBuilder::new();
            for (cx, cy, r) in [
                (5.8, 11.2, 2.0),
                (9.6, 7.0, 2.2),
                (14.4, 7.0, 2.2),
                (18.2, 11.2, 2.0),
            ] {
                let (cx, cy) = p(cx, cy);
                path.push_circle(cx, cy, r * k);
            }
            let q = |x: f32, y: f32| p(x, y);
            let (start, a, b, c) = (q(12.0, 11.4), q(15.6, 11.4), q(19.4, 19.6), q(15.2, 19.6));
            path.move_to(start.0, start.1);
            path.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
            let (d, e, f) = (q(13.8, 19.6), q(13.2, 18.6), q(12.0, 18.6));
            path.cubic_to(d.0, d.1, e.0, e.1, f.0, f.1);
            let (g, h, i) = (q(10.8, 18.6), q(10.2, 19.6), q(8.8, 19.6));
            path.cubic_to(g.0, g.1, h.0, h.1, i.0, i.1);
            let (j, l) = (q(4.6, 19.6), q(8.4, 11.4));
            path.cubic_to(j.0, j.1, l.0, l.1, start.0, start.1);
            path.close();
            if let Some(path) = path.finish() {
                canvas.fill_path(
                    &path,
                    &solid,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        Glyph::Dock => {
            // Three icons on a shelf, the middle one magnified under the pointer.
            fill(canvas, 4.5, 11.5, 4.2, 4.2, 1.1, 0.75);
            fill(canvas, 9.0, 7.5, 6.0, 8.2, 1.5, 1.0);
            fill(canvas, 15.3, 11.5, 4.2, 4.2, 1.1, 0.75);
            fill(canvas, 3.5, 17.2, 17.0, 1.8, 0.9, 1.0);
        }
        Glyph::Windows => {
            // A window pouring down into the Dock, as the genie does.
            fill(canvas, 9.5, 3.5, 11.0, 7.0, 1.6, 1.0);
            let mut trail = PathBuilder::new();
            let go = |points: &[(f32, f32)]| {
                let q: Vec<(f32, f32)> = points.iter().map(|&(px, py)| p(px, py)).collect();
                q
            };
            let a = go(&[(10.2, 10.0), (19.8, 10.0)]);
            trail.move_to(a[0].0, a[0].1);
            trail.line_to(a[1].0, a[1].1);
            let c = go(&[(19.8, 14.5), (10.0, 13.5), (9.2, 17.8)]);
            trail.cubic_to(c[0].0, c[0].1, c[1].0, c[1].1, c[2].0, c[2].1);
            let d = go(&[(6.0, 17.8)]);
            trail.line_to(d[0].0, d[0].1);
            let e = go(&[(6.6, 13.5), (10.2, 14.0), (10.2, 10.0)]);
            trail.cubic_to(e[0].0, e[0].1, e[1].0, e[1].1, e[2].0, e[2].1);
            trail.close();
            if let Some(trail) = trail.finish() {
                canvas.fill_path(
                    &trail,
                    &crate::render::paint(white(0.6)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            fill(canvas, 3.5, 18.8, 17.0, 1.8, 0.9, 1.0);
        }
        Glyph::MenuBar => {
            // The bar along the top with a menu dropped open from it.
            fill(canvas, 3.5, 4.5, 17.0, 3.2, 1.4, 1.0);
            fill(canvas, 6.0, 9.0, 9.5, 10.5, 1.6, 0.6);
            for row in [11.0, 14.0, 17.0] {
                fill(canvas, 7.6, row, 6.3, 1.3, 0.6, 1.0);
            }
        }
        Glyph::Search => {
            let mut path = PathBuilder::new();
            let (cx, cy) = p(10.5, 10.5);
            path.push_circle(cx, cy, 4.8 * k);
            let (a, b) = (p(14.2, 14.2), p(18.5, 18.5));
            path.move_to(a.0, a.1);
            path.line_to(b.0, b.1);
            if let Some(path) = path.finish() {
                canvas.stroke_path(&path, &solid, &pen(2.0), Transform::identity(), None);
            }
        }
        Glyph::Keyboard => {
            if let Some(body) =
                rounded_rect(p(3.5, 0.0).0, p(0.0, 6.5).1, 17.0 * k, 11.0 * k, 2.0 * k)
            {
                canvas.stroke_shape(&body, &solid, &pen(1.5));
            }
            for (row, keys) in [(9.0, 5), (12.0, 5)] {
                for i in 0..keys {
                    fill(canvas, 6.0 + i as f32 * 2.6, row, 1.6, 1.6, 0.4, 1.0);
                }
            }
            fill(canvas, 8.0, 14.6, 8.0, 1.5, 0.6, 1.0);
        }
        Glyph::Corners => {
            if let Some(screen) =
                rounded_rect(p(4.0, 0.0).0, p(0.0, 5.0).1, 16.0 * k, 13.0 * k, 2.0 * k)
            {
                canvas.stroke_shape(&screen, &solid, &pen(1.5));
            }
            // The pointer pushed into the top left corner.
            let mut path = PathBuilder::new();
            let points = [(6.0, 7.0), (12.0, 7.0), (6.0, 13.0)];
            let first = p(points[0].0, points[0].1);
            path.move_to(first.0, first.1);
            for &(px, py) in &points[1..] {
                let q = p(px, py);
                path.line_to(q.0, q.1);
            }
            path.close();
            if let Some(path) = path.finish() {
                canvas.fill_path(
                    &path,
                    &solid,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        Glyph::Gear => {
            let (cx, cy) = p(12.0, 12.5);
            gear(canvas, cx, cy, k, Color::WHITE);
        }
        Glyph::Appearance => {
            // A disc, light on one half and dark on the other.
            let (cx, cy) = p(12.0, 12.0);
            let mut ring = PathBuilder::new();
            ring.push_circle(cx, cy, 7.4 * k);
            if let Some(ring) = ring.finish() {
                canvas.stroke_path(&ring, &solid, &pen(1.8), Transform::identity(), None);
            }
            let mut half = PathBuilder::new();
            half.move_to(cx, cy - 7.4 * k);
            for i in 0..=24 {
                let a = (-90.0 + 180.0 * i as f32 / 24.0).to_radians();
                half.line_to(cx + 7.4 * k * a.cos(), cy + 7.4 * k * a.sin());
            }
            half.close();
            if let Some(half) = half.finish() {
                canvas.fill_path(
                    &half,
                    &solid,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || {
        let x = (lparam.0 & 0xFFFF) as u16 as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
        (x, y)
    };
    // Changes go to the dock once this window is no longer borrowed.
    let host = || WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.apply));
    let finish = |after: Option<After>| match after {
        Some(After::Apply(values, done)) => {
            if let Some(apply) = host() {
                apply(&values, done);
            }
        }
        Some(After::Close) => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        Some(After::Minimize) => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        Some(After::FullScreen) => FULL.set(traffic::full_screen(hwnd, FULL.take())),
        Some(After::ReleaseNotes) => crate::shell::open_path(crate::whats_new::page()),
        _ => {}
    };
    match message {
        // The whole window is Limani's to draw: no title bar or frame from Windows. Not
        // while minimized: it would have an inside of 160 by 28 pixels, and its picture,
        // as the genie and previews show it, would be that corner alone, blown up.
        WM_NCCALCSIZE if !unsafe { IsIconic(hwnd) }.as_bool() => {
            unsafe { traffic::fit_maximized(hwnd, wparam, lparam) };
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let scale = crate::shell::primary_scale();
            let info = lparam.0 as *mut MINMAXINFO;
            unsafe {
                (*info).ptMinTrackSize = POINT {
                    x: (MIN_SIZE.0 * scale) as i32,
                    y: (MIN_SIZE.1 * scale) as i32,
                };
            }
            LRESULT(0)
        }
        // The green light: Windows offers its snap layouts while the pointer rests on it; a
        // click goes full screen, so Windows mustn't maximize the window itself.
        WM_NCMOUSEMOVE => {
            if wparam.0 as u32 == HTMAXBUTTON {
                WINDOW.with_borrow_mut(|w| {
                    if let Some(w) = w.as_mut() {
                        w.over_zoom();
                    }
                });
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCMOUSELEAVE => {
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.left_zoom();
                }
            });
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam.0 as u32 == HTMAXBUTTON => {
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.pressed = Some(Light::Zoom);
                    w.redraw();
                }
            });
            LRESULT(0)
        }
        WM_NCLBUTTONUP if wparam.0 as u32 == HTMAXBUTTON => {
            let pressed = WINDOW.with_borrow_mut(|w| {
                let w = w.as_mut()?;
                w.redraw();
                w.pressed.take()
            });
            if pressed == Some(Light::Zoom) {
                finish(Some(After::FullScreen));
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut at = POINT {
                x: (lparam.0 & 0xFFFF) as u16 as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut at);
            }
            // Maximized or full screen, the edges don't resize it.
            let resizable = !unsafe { IsZoomed(hwnd) }.as_bool() && FULL.get().is_none();
            let hit = WINDOW.with(|w| {
                w.try_borrow().ok().and_then(|w| {
                    w.as_ref()
                        .map(|w| w.hit_test(at.x as f32, at.y as f32, resizable))
                })
            });
            LRESULT(hit.unwrap_or(HTCLIENT) as isize)
        }
        // A hand over anything a click does something on. The green light counts as frame
        // for Windows' snap layouts, but it's a button all the same.
        WM_SETCURSOR
            if crate::win::over_inside(lparam) || (lparam.0 & 0xFFFF) as u32 == HTMAXBUTTON =>
        {
            let (x, y) = crate::win::cursor_in(hwnd);
            let (x, y) = (x as f32, y as f32);
            let pointer = WINDOW.with(|w| {
                w.try_borrow().ok().and_then(|w| {
                    w.as_ref().map(|w| {
                        if w.clickable_at(x, y) {
                            IDC_HAND
                        } else if w.in_search(x, y) {
                            IDC_IBEAM
                        } else {
                            IDC_ARROW
                        }
                    })
                })
            });
            crate::win::show_pointer(pointer.unwrap_or(IDC_ARROW))
        }
        // Keeps Windows from drawing its own title bar as the window comes and goes from the
        // front.
        WM_NCACTIVATE => unsafe { DefWindowProcW(hwnd, message, wparam, LPARAM(-1)) },
        WM_PAINT => {
            // Nothing is drawn into a minimized window, so it keeps the picture it had.
            let minimized = unsafe { IsIconic(hwnd) }.as_bool();
            WINDOW.with_borrow(|w| match w.as_ref().filter(|_| !minimized) {
                Some(w) => w.paint(),
                None => unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    BeginPaint(hwnd, &mut ps);
                    let _ = EndPaint(hwnd, &ps);
                },
            });
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            let after = WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.press(x, y)));
            finish(after);
            // A choice's menu runs its own message loop, so it opens with nothing borrowed.
            let pending = WINDOW.with_borrow_mut(|w| w.as_mut().and_then(|w| w.choice_menu.take()));
            let change = match pending {
                Some((Control::Corner(corner), below)) => choose(
                    hwnd,
                    below,
                    // The left ones open to the right of their button's edge, the right ones
                    // to the left, so the menu stays under the picture.
                    if corner % 2 == 0 {
                        crate::menu::Align::Left
                    } else {
                        crate::menu::Align::Right
                    },
                    &Action::ALL,
                    Action::label,
                    |s| s.corners[corner],
                    |s, v| s.corners[corner] = v,
                    Some(Action::Nothing),
                ),
                Some((Control::SearchEngine, below)) => choose(
                    hwnd,
                    below,
                    crate::menu::Align::Right,
                    &crate::settings::SearchEngine::ALL,
                    crate::settings::SearchEngine::label,
                    |s| s.search_engine,
                    |s, v| s.search_engine = v,
                    None,
                ),
                Some((Control::RecentCount, below)) => choose(
                    hwnd,
                    below,
                    crate::menu::Align::Right,
                    &RECENT_COUNTS,
                    recent_label,
                    |s| s.recent_count,
                    |s, v| s.recent_count = v,
                    None,
                ),
                Some((Control::MenuBarIcon, below)) => {
                    choose_mark(hwnd, below);
                    None
                }
                Some((Control::Uninstall, _)) => {
                    crate::setup::start_uninstall();
                    None
                }
                Some((Control::DeleteHistory, _)) => {
                    // Shows its own window and loop, so nothing may be borrowed.
                    let side = (64.0 * crate::shell::primary_scale()).round();
                    let icon = Pixmap::new(side as u32, side as u32).map(|mut picture| {
                        let (half, k) = (side / 2.0, side / 16.0);
                        crate::glyphs::magnifier(
                            &mut picture,
                            half,
                            half,
                            k,
                            crate::theme::ink(235),
                        );
                        picture
                    });
                    let yes = crate::alert::ask(crate::alert::Alert {
                        title: "Delete your search history?".to_owned(),
                        message: Box::new(|_| {
                            "Spotlight and Apps forget what you open most.".to_owned()
                        }),
                        confirm: "Delete",
                        cancel: Some("Cancel"),
                        other: None,
                        countdown: None,
                        icon,
                    });
                    if yes {
                        crate::search::delete_history();
                    }
                    redraw();
                    None
                }
                Some((Control::RestoreDefaults, _)) => {
                    // Shows its own window and loop, so nothing may be borrowed.
                    let yes = crate::alert::ask(crate::alert::Alert {
                        title: "Restore the default settings?".to_owned(),
                        message: Box::new(|_| {
                            "Limani goes back to how it was when you first opened it. The apps in your Dock stay.".to_owned()
                        }),
                        confirm: "Restore",
                        cancel: Some("Cancel"),
                        other: None,
                        countdown: None,
                        icon: None,
                    });
                    if yes {
                        WINDOW.with_borrow_mut(|w| {
                            if let Some(w) = w.as_mut() {
                                w.values.settings = Settings::default();
                                w.clamp_scroll();
                                w.redraw();
                            }
                        });
                        // The menu bar's own icon comes back too.
                        let key = crate::custom_icons::MENU_BAR_MARK;
                        if crate::custom_icons::has(key) {
                            crate::custom_icons::clear(key);
                            let mark = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.mark));
                            if let Some(mark) = mark {
                                mark();
                            }
                        }
                        let values = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values));
                        values.map(|v| (v, true))
                    } else {
                        redraw();
                        None
                    }
                }
                Some((Control::ExportSettings, _)) => {
                    export_settings(hwnd);
                    redraw();
                    None
                }
                Some((Control::ImportSettings, _)) => {
                    let taken = import_settings(hwnd);
                    redraw();
                    taken.and_then(adopt_settings)
                }
                Some((Control::CopyDiagnostics, _)) => {
                    let settings = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.settings));
                    if let Some(settings) = settings {
                        let said = crate::diagnostics::report(settings);
                        let copied = crate::clipboard::set_text(hwnd, &said);
                        COPIED.store(copied, std::sync::atomic::Ordering::Relaxed);
                    }
                    redraw();
                    None
                }
                Some((Control::Restart, _)) => {
                    let restart = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.restart));
                    if let Some(restart) = restart {
                        RESTARTING.store(true, std::sync::atomic::Ordering::Relaxed);
                        redraw();
                        restart();
                    }
                    None
                }
                Some((Control::Update, _)) => {
                    let update = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.update));
                    if let Some(update) = update {
                        update();
                    }
                    redraw();
                    None
                }
                _ => None,
            };
            if let Some((values, done)) = change {
                finish(Some(After::Apply(values, done)));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            let after = WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.moved(x, y)));
            finish(after);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.left();
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let notches = -((wparam.0 >> 16) as u16 as i16 as f32) / 120.0;
            let (x, _) = crate::win::cursor_in(hwnd);
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.scroll_by(notches, x as f32);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            let after = WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.release(x, y)));
            finish(after);
            LRESULT(0)
        }
        // Letting go of the mouse sends this too, from inside the window's own handling of the
        // release, which has already ended the drag: that one is borrowed and left alone.
        WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => {
            let after = WINDOW.with(|w| {
                w.try_borrow_mut()
                    .ok()
                    .and_then(|mut w| w.as_mut().map(Window::capture_lost))
            });
            finish(after);
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN
            if WINDOW.with_borrow(|w| w.as_ref().is_some_and(|w| w.recording)) =>
        {
            let down = |key: VIRTUAL_KEY| (unsafe { GetKeyState(key.0 as i32) } < 0);
            let mut mods = 0;
            for (key, bit) in [
                (VK_CONTROL, Chord::CTRL),
                (VK_MENU, Chord::ALT),
                (VK_SHIFT, Chord::SHIFT),
            ] {
                if down(key) {
                    mods |= bit;
                }
            }
            // A held Alt let go would open the window's menu, as a lone tap of it does.
            if mods & Chord::ALT != 0 {
                crate::hotkeys::mask_alt();
            }
            let after = WINDOW.with_borrow_mut(|w| {
                w.as_mut().map(|w| {
                    if message == WM_SYSKEYDOWN {
                        w.swallowing = Some(wparam.0 as u16);
                    }
                    w.record_key(wparam.0 as u16, mods)
                })
            });
            finish(after);
            LRESULT(0)
        }
        WM_SYSCHAR | WM_SYSKEYUP
            if WINDOW.with_borrow(|w| {
                w.as_ref().is_some_and(|w| {
                    w.swallowing
                        .is_some_and(|key| message == WM_SYSCHAR || key == wparam.0 as u16)
                })
            }) =>
        {
            if message == WM_SYSKEYUP {
                WINDOW.with_borrow_mut(|w| w.as_mut().map(|w| w.swallowing = None));
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
            let key = wparam.0 as u16;
            let with = |act: &dyn Fn(&mut Window)| {
                WINDOW.with_borrow_mut(|w| w.as_mut().map(act));
            };
            let news = WINDOW.with_borrow(|w| w.as_ref().is_some_and(|w| w.news));
            // Ctrl+W and Ctrl+M are the window's, card or not.
            if news && !(ctrl && (key == u16::from(b'W') || key == u16::from(b'M'))) {
                with(&|w| w.news_key(key));
            } else if key == VK_ESCAPE.0 {
                let used = WINDOW.with_borrow_mut(|w| w.as_mut().is_some_and(Window::escape));
                if !used && FULL.get().is_some() {
                    finish(Some(After::FullScreen));
                }
            } else if ctrl && key == u16::from(b'W') {
                finish(Some(After::Close));
            } else if ctrl && key == u16::from(b'M') {
                finish(Some(After::Minimize));
            } else if ctrl && key == u16::from(b'F') {
                with(&|w| {
                    w.search.select_all();
                    w.focus(true);
                });
            } else if key == VK_RETURN.0 {
                with(&Window::enter);
            } else if key == VK_UP.0 || key == VK_DOWN.0 {
                with(&|w| w.step(key == VK_DOWN.0));
            } else if [VK_PRIOR.0, VK_NEXT.0, VK_HOME.0, VK_END.0].contains(&key) {
                with(&|w| w.scroll_page(key));
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let unit = wparam.0 as u16;
            // The clipboard is read with nothing borrowed.
            let pasted = (unit == crate::field::PASTE)
                .then(|| crate::field::clipboard_text(hwnd))
                .flatten();
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.typed(unit, pasted);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CLOCK_TIMER => {
            WINDOW.with_borrow_mut(|w| {
                // Also without seconds: the minute still turns.
                if let Some(w) = w.as_mut()
                    && w.page == CLOCK
                {
                    w.redraw();
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == STAGE_TIMER => {
            WINDOW.with_borrow_mut(|w| {
                let Some(w) = w.as_mut().filter(|w| !w.news) else {
                    return;
                };
                let Some((x, y, width, height)) = w.stage_place() else {
                    return;
                };
                w.tick_stage();
                let area = RECT {
                    left: x,
                    top: y.max((HEADER * w.scale).ceil() as i32),
                    right: x + width as i32,
                    bottom: y + height as i32,
                };
                if area.bottom > area.top {
                    unsafe {
                        let _ = InvalidateRect(Some(w.hwnd), Some(&area), false);
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CARET_TIMER => {
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.search.caret_on = !w.search.caret_on;
                    w.redraw();
                }
            });
            LRESULT(0)
        }
        // Windows says the wallpaper changed (SPI_SETDESKWALLPAPER): the pictures take the new one.
        WM_SETTINGCHANGE if wparam.0 == 0x0014 => {
            settings_scenes::forget();
            WINDOW.with_borrow_mut(|w| {
                if let Some(w) = w.as_mut() {
                    w.redraw();
                }
            });
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_DESTROY => {
            crate::hotkeys::set_recording(false);
            FULL.set(None);
            WINDOW.with_borrow_mut(|w| *w = None);
            TEXTS.with_borrow_mut(HashMap::clear);
            BACKDROP.with_borrow_mut(|kept| *kept = None);
            settings_scenes::forget();
            COPIED.store(false, std::sync::atomic::Ordering::Relaxed);
            crate::running::own_window_changed();
            crate::update::forget_result();
            crate::win::trim_working_set();
            LRESULT(0)
        }
        // The dock shows this window under Limani's icon, and a click there minimizes it
        // while it's in front, so the dock needs to hear when it comes and goes.
        WM_ACTIVATE | WM_SIZE | WM_SHOWWINDOW => {
            // Resized, by an edge, snapped, maximized or full screen: lay the page out again.
            const SIZE_MINIMIZED: usize = 1;
            // However it was minimized, the Dock pours it into its icon.
            if message == WM_SIZE && wparam.0 == SIZE_MINIMIZED {
                crate::running::own_minimized(hwnd);
            }
            if message == WM_SIZE && wparam.0 != SIZE_MINIMIZED {
                let (width, height) = (
                    (lparam.0 & 0xFFFF) as f32,
                    ((lparam.0 >> 16) & 0xFFFF) as f32,
                );
                WINDOW.with(|w| {
                    if let Ok(mut w) = w.try_borrow_mut()
                        && let Some(w) = w.as_mut()
                        && width > 0.0
                        && height > 0.0
                    {
                        w.width = width;
                        w.height = height;
                        w.clamp_scroll();
                        w.redraw();
                    }
                });
            }
            if message == WM_ACTIVATE {
                let active = (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE;
                // The wallpaper may have changed, or the window moved to another screen.
                if active {
                    retint(true);
                    // For Alt+Tab's order: the Dock isn't told of Limani's own windows.
                    crate::running::note_front(hwnd);
                }
                WINDOW.with(|w| {
                    if let Ok(mut w) = w.try_borrow_mut()
                        && let Some(w) = w.as_mut()
                        && w.active != active
                    {
                        w.active = active;
                        w.stir();
                        if w.typing {
                            w.blink(active);
                        }
                        if !active {
                            w.record(false);
                        }
                        w.redraw();
                    }
                });
            }
            crate::running::own_window_changed();
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The setting slider `control` moves, its range, and how many steps a unit it snaps to:
/// whole pixels, twentieths of a second, hundredths of magnification.
fn slider(settings: &mut Settings, control: Control) -> (&mut f32, (f32, f32), f32) {
    match control {
        Control::Size => (&mut settings.icon_size, SIZE_RANGE, 1.0),
        Control::RevealDelay => (&mut settings.reveal_delay, DELAY_RANGE, 20.0),
        Control::RevealSpeed => (&mut settings.reveal_seconds, SLIDE_RANGE, 20.0),
        Control::GenieSpeed => (&mut settings.genie_seconds, GENIE_RANGE, 20.0),
        _ => (&mut settings.magnification, MAGNIFY_RANGE, 100.0),
    }
}

/// Limani's own icon, the size alerts draw their picture at.
fn limani_icon() -> Option<Pixmap> {
    let side = (64.0 * crate::shell::primary_scale()).round();
    crate::icons::own(side as u32)
}

/// What came of a settings file: it said something that wasn't what was asked, so the person
/// is told. Shows its own window and loop, so nothing may be borrowed.
pub fn tell(title: &str, message: &'static str) {
    crate::alert::ask(crate::alert::Alert {
        title: title.to_owned(),
        message: Box::new(move |_| message.to_owned()),
        confirm: "OK",
        cancel: None,
        other: None,
        countdown: None,
        icon: limani_icon(),
    });
}

/// The largest settings file that's taken: the real one is a few kilobytes.
const MOST_SETTINGS_BYTES: u64 = 256 * 1024;

/// Asks where to save the settings and writes them there.
fn export_settings(hwnd: HWND) {
    let Some(path) = crate::picker::save_settings(hwnd) else {
        return;
    };
    let settings = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.settings));
    let saved = settings
        .is_some_and(|s| crate::files::write(std::path::Path::new(&path), &s.to_text()).is_ok());
    if !saved {
        tell(
            "Couldn't save the settings",
            "The file couldn't be written there. Pick another folder.",
        );
    }
}

/// Asks for a settings file and, once the person has agreed, gives the settings in it.
fn import_settings(hwnd: HWND) -> Option<Settings> {
    let path = std::path::PathBuf::from(crate::picker::open_settings(hwnd)?);
    // A file too big to be a settings file isn't read at all: a video would freeze Limani.
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MOST_SETTINGS_BYTES);
    let found = match small.then(|| crate::files::read(&path)) {
        Some(crate::files::Read::Text(text)) => Settings::from_file(&text),
        _ => None,
    };
    let Some(settings) = found else {
        tell(
            "That isn't a settings file",
            "It holds none of Limani's settings, or couldn't be read.",
        );
        return None;
    };
    let name = path.file_name()?.to_string_lossy().into_owned();
    let yes = crate::alert::ask(crate::alert::Alert {
        title: "Import these settings?".to_owned(),
        message: Box::new(move |_| {
            format!("Your settings are replaced by the ones in {name}. The apps in your Dock stay.")
        }),
        confirm: "Import",
        cancel: Some("Cancel"),
        other: None,
        countdown: None,
        icon: limani_icon(),
    });
    yes.then_some(settings)
}

/// Takes `settings` as the ones in the window, and gives the values to apply.
fn adopt_settings(settings: Settings) -> Option<(Values, bool)> {
    WINDOW.with_borrow_mut(|w| {
        let w = w.as_mut()?;
        w.values.settings = settings;
        w.clamp_scroll();
        w.redraw();
        Some((w.values, true))
    })
}

/// Shows the choices `all` in a menu below `below`, the one `get` finds in the settings
/// ticked, with a line after `line_after`; returns the values to apply if one was chosen.
fn choose<T: Copy + PartialEq>(
    hwnd: HWND,
    below: POINT,
    align: crate::menu::Align,
    all: &[T],
    label: fn(T) -> &'static str,
    get: impl Fn(&Settings) -> T,
    set: impl Fn(&mut Settings, T),
    line_after: Option<T>,
) -> Option<(Values, bool)> {
    let settings = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.values.settings))?;
    let current = get(&settings);
    let mut menu = crate::menu::Menu::new();
    for (i, &choice) in all.iter().enumerate() {
        menu.add(i + 1, label(choice)).checked(choice == current);
        if Some(choice) == line_after {
            menu.separator();
        }
    }
    let chosen = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point: below,
            align,
            edge: crate::menu::Edge::Top,
        },
    );
    let choice = *all.get(chosen.checked_sub(1)?)?;
    WINDOW.with_borrow_mut(|w| {
        let w = w.as_mut()?;
        set(&mut w.values.settings, choice);
        // A choice can fold rows away, and the page grow shorter than where it's scrolled.
        w.clamp_scroll();
        w.redraw();
        Some((w.values, true))
    })
}

/// The menu for the picture at the menu bar's far left: Limani's own, or one from a file.
fn choose_mark(hwnd: HWND, below: POINT) {
    let key = crate::custom_icons::MENU_BAR_MARK;
    let custom = crate::custom_icons::has(key);
    let mut menu = crate::menu::Menu::new();
    menu.add(1, "Default").checked(!custom);
    menu.add(2, "Choose Picture…").checked(custom);
    let anchor = crate::menu::Anchor {
        point: below,
        align: crate::menu::Align::Right,
        edge: crate::menu::Edge::Top,
    };
    // The menu and the file picker run their own loops, so nothing may be borrowed.
    let changed = match crate::menu::show(hwnd, &menu, anchor) {
        1 => {
            crate::custom_icons::clear(key);
            custom
        }
        2 => crate::shell::pick_icon(hwnd).is_some_and(|picture| {
            let set = crate::custom_icons::set(key, picture.as_ref());
            if !set {
                tell(
                    "That picture couldn't be used",
                    "The menu bar keeps the icon it had. Try a PNG or ICO file.",
                );
            }
            set
        }),
        _ => false,
    };
    if changed {
        let mark = WINDOW.with_borrow(|w| w.as_ref().map(|w| w.host.mark));
        if let Some(mark) = mark {
            mark();
        }
        redraw();
    }
}

/// Limani's own icon, built into the exe, at the size of system metric `size`. Shared: Windows
/// keeps one copy, however often Settings opens.
fn app_icon(
    size: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> windows::Win32::UI::WindowsAndMessaging::HICON {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW,
    };
    let side = unsafe { GetSystemMetrics(size) };
    // Id 1 in limani.rc.
    let id = windows::core::PCWSTR(1 as *const u16);
    let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
        return HICON::default();
    };
    unsafe {
        LoadImageW(
            Some(instance.into()),
            id,
            IMAGE_ICON,
            side,
            side,
            LR_DEFAULTCOLOR | LR_SHARED,
        )
    }
    .map(|handle| HICON(handle.0))
    .unwrap_or_default()
}

fn register_class() {
    crate::win::register(WNDCLASSEXW {
        hIcon: app_icon(SM_CXICON),
        hIconSm: app_icon(SM_CXSMICON),
        ..crate::win::class(w!("LimaniSettings"), settings_proc)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, HBITMAP, HGDIOBJ,
        SelectObject,
    };

    fn window() -> Window {
        Window {
            hwnd: HWND::default(),
            scale: 1.0,
            width: WIDTH,
            height: HEIGHT,
            host: Host {
                read: || unreachable!(),
                apply: |_, _| {},
                update: || {},
                look: || {},
                restart: || {},
                mark: || {},
            },
            values: Values {
                settings: Settings::default(),
                dock_hides: false,
            },
            page: 0,
            history: vec![0],
            at: 0,
            search: Field::default(),
            typing: false,
            results: Vec::new(),
            picked: None,
            found: None,
            nav_scroll: 0.0,
            wrapped: RefCell::default(),
            dragging: None,
            magnified_before: Settings::default().magnification,
            last_live: Instant::now(),
            scroll: 0.0,
            choice_menu: None,
            recording: false,
            swallowing: None,
            active: true,
            hover: Hover::Nothing,
            pressed: None,
            tracking: false,
            frame_tracking: false,
            news: false,
            newer: false,
            stage_ms: 0,
            stage_at: Instant::now(),
        }
    }

    #[test]
    fn a_newer_version_heads_the_sidebar_only_while_checking_is_on() {
        let mut w = window();
        w.newer = true;
        // Off, as it is to begin with: nothing above the pages.
        assert_eq!(w.nav()[0].entry, Entry::Page(0));
        w.values.settings.features.set(Feature::UpdateCheck, true);
        let nav = w.nav();
        assert_eq!(nav.len(), LISTED + 1);
        assert_eq!(nav[0].entry, Entry::Update);
        assert_eq!(nav[1].entry, Entry::Page(0));
        assert!(nav[1].top >= nav[0].height + GROUP_GAP - 0.5);
        // Opening it goes to General, where the button shows the check.
        w.page = 1;
        w.history = vec![1];
        w.open_entry(0);
        assert_eq!(w.page, 0);
    }

    #[test]
    fn the_news_card_fits_the_smallest_window_and_holds_it_until_closed() {
        let mut w = window();
        (w.width, w.height) = MIN_SIZE;
        w.news = true;
        let news = w.news_layout().unwrap();
        assert!(news.card.top() >= 0.0 && news.card.bottom() <= w.height);
        assert!(news.more.right() <= news.ok.left());
        // Nothing under it answers, and no key but Return and Esc puts it away.
        let page = (SIDEBAR + 40.0, HEADER + 40.0);
        w.press(NAV_PAD + 20.0, LIST_TOP + NAV_ROW * 2.5);
        w.press(page.0, page.1);
        w.news_key(VK_DOWN.0);
        assert!(w.news && w.page == 0 && !w.clickable_at(page.0, page.1));
        let (x, y) = (news.ok.left() + 5.0, news.ok.top() + 5.0);
        assert!(w.clickable_at(x, y));
        w.press(x, y);
        assert!(!w.news);
    }

    fn all_rows() -> impl Iterator<Item = &'static Row> {
        PAGES
            .iter()
            .flat_map(|page| page.cards.iter())
            .flat_map(|card| card.rows.iter())
    }

    fn page(name: &str) -> usize {
        PAGES.iter().position(|p| p.name == name).unwrap()
    }

    fn type_in(w: &mut Window, query: &str) {
        w.typing = true;
        for unit in query.encode_utf16() {
            w.typed(unit, None);
        }
    }

    #[test]
    fn a_search_finds_pages_and_settings_by_every_word() {
        let names = |query| -> Vec<&str> { matches(query).into_iter().map(|m| m.1).collect() };
        assert_eq!(
            names("GENIE"),
            [
                "Desktop & Dock",
                "Minimized window animation",
                "Genie duration"
            ]
        );
        assert_eq!(names("spotlight")[0], "Spotlight");
        // A page the search names comes before settings elsewhere that only mention it.
        assert_eq!(names("dock")[0], "Desktop & Dock");
        // The page's name narrows a search, but doesn't list everything on the page.
        assert_eq!(names("menu bar clock24"), Vec::<&str>::new());
        assert!(names("dock magnification").contains(&"Magnification"));
        assert_eq!(names("hot corners")[0], "Hot Corners");
        // An explanation finds its setting too.
        assert!(names("passwords").contains(&"Clipboard history"));
        assert!(matches("   ").is_empty() && matches("qqqq").is_empty());
    }

    #[test]
    fn a_found_setting_is_shown_scrolled_to_and_lit() {
        let mut w = window();
        type_in(&mut w, "recent apps");
        assert!(w.searching());
        w.enter();
        assert_eq!(w.page, page("Desktop & Dock"));
        assert_eq!(w.found, Some(Control::Feature(Feature::RecentApps)));
        let row = w
            .layout()
            .rows
            .into_iter()
            .find(|p| Some(p.control) == w.found)
            .unwrap();
        assert!(row.row.top() >= w.scroll && row.row.bottom() <= w.scroll + w.view_height());
        // Naming a page opens the page itself.
        w.search.clear();
        type_in(&mut w, "spotlight");
        w.enter();
        assert_eq!((w.page, w.found), (page("Spotlight"), None));
        // Esc empties the field first, then leaves it.
        assert!(w.escape());
        assert!(!w.searching() && w.typing && w.found.is_none());
        assert!(w.escape() && !w.typing);
        assert!(!w.escape());
    }

    #[test]
    fn a_folded_setting_lights_the_one_it_hangs_under() {
        let mut w = window();
        w.flip(Control::Feature(Feature::MenuBarDate));
        w.reveal(page("Clock"), Control::Feature(Feature::ClockWeekday));
        assert_eq!(w.found, Some(Control::Feature(Feature::MenuBarDate)));
    }

    #[test]
    fn the_arrow_keys_walk_the_results_and_typing_needs_the_field() {
        let mut w = window();
        w.typed(u16::from(b'a'), None);
        assert!(w.search.is_empty());
        type_in(&mut w, "genie");
        w.step(true);
        w.step(true);
        assert_eq!(w.picked, Some(1));
        assert_eq!(w.found, Some(Control::Scene(Scene::Minimize)));
        w.step(true);
        w.step(true);
        assert_eq!(w.picked, Some(2));
        // Genie's duration is folded away here, so the row it hangs under lights.
        assert_eq!(w.found, Some(Control::Scene(Scene::Minimize)));
        // A long list keeps the one picked in view.
        w.height = MIN_SIZE.1;
        w.search.clear();
        type_in(&mut w, "the");
        for _ in 0..w.results.len() {
            w.step(true);
            let n = &w.nav()[w.picked.unwrap()];
            assert!(n.top >= w.nav_scroll - 0.5);
            assert!(n.top + n.height <= w.nav_scroll + w.list_height() + 0.5);
        }
        assert!(w.nav_scroll > 0.0);
    }

    #[test]
    fn what_the_sidebar_lights_follows_what_is_shown() {
        let mut w = window();
        type_in(&mut w, "genie");
        w.step(true);
        w.step(true);
        w.go(true);
        assert_eq!(w.picked, None);
        w.hover = Hover::Entry(1);
        w.typed(u16::from(b' '), None);
        assert_eq!(w.hover, Hover::Nothing);
        // Coming back to the window keeps a selection, to type over.
        w.search.select_all();
        w.blink(false);
        w.blink(true);
        assert!(w.search.all_selected);
        // The wheel scrolls the list only with the pointer over it.
        w.height = MIN_SIZE.1;
        w.page = page("Desktop & Dock");
        w.scroll_by(1.0, -20.0);
        assert!(w.scroll > 0.0 && w.nav_scroll == 0.0);
    }

    #[test]
    fn a_slider_dragged_when_the_mouse_is_taken_away_is_let_go() {
        let mut w = window();
        w.dragging = Some(Control::Size);
        w.set_fraction(Control::Size, 0.5);
        let at = w.values;
        assert!(matches!(w.capture_lost(), After::Apply(v, true) if v == at));
        assert!(w.dragging.is_none());
        // Nothing was held: nothing to let go.
        assert!(matches!(w.capture_lost(), After::Nothing));
    }

    #[test]
    fn sliders_cover_their_whole_range() {
        let mut w = window();
        w.set_fraction(Control::Size, 0.0);
        assert_eq!(w.values.settings.icon_size, SIZE_RANGE.0);
        w.set_fraction(Control::Size, 2.0);
        assert_eq!(w.values.settings.icon_size, SIZE_RANGE.1);
        for at in [MAGNIFY_FROM, 0.6, 1.0] {
            w.set_fraction(Control::Magnify, at);
            assert!(w.values.settings.magnify);
            assert!((w.fraction(Control::Magnify) - at).abs() < 0.01);
        }
    }

    #[test]
    fn magnification_turns_off_at_its_start_and_keeps_its_size() {
        let mut w = window();
        w.page = page("Desktop & Dock");
        let track = |w: &Window| {
            let rows = w.layout().rows;
            let of = |c| rows.iter().find(|p| p.control == c).unwrap().target;
            (of(Control::Size), of(Control::Magnify))
        };
        let (size, magnify) = track(&w);
        let y = HEADER + (magnify.top() + magnify.bottom()) / 2.0;
        let before = w.values.settings;
        // Pressed at its start, it goes off and the icons' size stays.
        w.press(magnify.left() + 1.0, y);
        assert!(!w.values.settings.magnify && w.fraction(Control::Magnify) == 0.0);
        assert_eq!(w.values.settings.magnification, before.magnification);
        assert_eq!(w.values.settings.icon_size, before.icon_size);
        w.dragging = None;
        // Dragged there through the small sizes, it keeps the size it had.
        w.press(magnify.right() - 1.0, y);
        assert_eq!(w.values.settings.magnification, MAGNIFY_RANGE.1);
        w.dragging = None;
        w.press(magnify.right() - 1.0, y);
        w.drag(magnify.left() + magnify.width() * MAGNIFY_FROM);
        w.drag(magnify.left());
        assert!(!w.values.settings.magnify);
        assert_eq!(w.values.settings.magnification, MAGNIFY_RANGE.1);
        w.dragging = None;
        // The left half is Size's alone, up to where Magnification's track starts.
        let magnification = w.values.settings.magnification;
        w.press(size.right(), y);
        assert_eq!(w.dragging, Some(Control::Size));
        assert_eq!(w.values.settings.magnification, magnification);
        assert!(!w.values.settings.magnify);
    }

    #[test]
    fn a_click_on_a_paired_slider_name_moves_nothing() {
        let mut w = window();
        w.page = page("Desktop & Dock");
        for scale in [1.0, 1.5] {
            w.scale = scale;
            w.width = WIDTH * scale;
            w.height = HEIGHT * scale;
            let before = w.values;
            for p in w.layout().rows {
                if p.control.half().is_none() {
                    continue;
                }
                // The name's lines, from its top to under its descenders.
                for down in [11.0, 18.0, 25.0] {
                    let x = p.target.left() + 2.0 * scale;
                    let y = HEADER * scale + p.row.top() + down * scale;
                    assert!(!w.clickable_at(x, y));
                    w.press(x, y);
                    assert!(w.dragging.is_none() && w.values == before);
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_picture_of_the_screen_picks_it() {
        let mut w = window();
        for (name, scene) in [
            ("Desktop & Dock", Scene::DockSide),
            ("Desktop & Dock", Scene::Minimize),
            ("Windows & Animations", Scene::Previews),
            ("Desktop & Dock", Scene::DockHiding),
            ("Menu Bar", Scene::BarHiding),
            ("Desktop & Dock", Scene::DockScreen),
        ] {
            w.page = page(name);
            for scale in [1.0, 1.5] {
                w.scale = scale;
                w.width = WIDTH * scale;
                w.height = HEIGHT * scale;
                // The pictures of screens are out of reach on a PC with only one.
                if !w.enabled(Control::Scene(scene)) {
                    continue;
                }
                for i in (0..Scene::COUNT).rev() {
                    let control = Control::Scene(scene);
                    let row = w.layout().rows.into_iter().find(|p| p.control == control);
                    let target = row.unwrap().target;
                    let cell = target.width() / Scene::COUNT as f32;
                    let x = target.left() + cell * (i as f32 + 0.5);
                    let y = HEADER * scale + (target.top() + target.bottom()) / 2.0;
                    assert!(w.clickable_at(x, y));
                    w.press(x, y);
                    assert_eq!(scene.picked(&w.values.settings, w.values.dock_hides), i);
                    // Picking what's already chosen changes nothing.
                    assert!(matches!(w.press(x, y), After::Nothing));
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_segment_picks_it() {
        let mut w = window();
        for (name, control) in [
            ("Desktop & Dock", Control::DownloadsView),
            ("Appearance", Control::SidebarSize),
            ("Shortcuts & Switcher", Control::WinKey),
            ("Desktop & Dock", Control::DockScreen),
            ("Appearance", Control::SeasonOver),
        ] {
            w.page = page(name);
            // The Dock's screens are out of reach on a PC with only one.
            w.values.settings.dock_on = DockOn::Main;
            // Show over waits for a season that shows while the PC is in use.
            w.values.settings.season = 1;
            w.values.settings.features.set(Feature::SeasonIdle, false);
            if !w.enabled(control) {
                continue;
            }
            for scale in [1.0, 1.5] {
                w.scale = scale;
                w.width = WIDTH * scale;
                w.height = HEIGHT * scale;
                let count = segments(control).len();
                assert!(count >= 2);
                for i in (0..count).rev() {
                    let row = w.layout().rows.into_iter().find(|p| p.control == control);
                    let target = row.unwrap().target;
                    let cell = target.width() / count as f32;
                    let x = target.left() + cell * (i as f32 + 0.5);
                    let y = HEADER * scale + (target.top() + target.bottom()) / 2.0 - w.scroll;
                    assert!(w.clickable_at(x, y));
                    w.press(x, y);
                    assert_eq!(w.segment_on(control), i);
                    // Picking what's already on changes nothing.
                    assert!(matches!(w.press(x, y), After::Nothing));
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_picture_or_a_dot_picks_it() {
        let mut w = window();
        for scale in [1.0, 1.5] {
            w.scale = scale;
            w.width = WIDTH * scale;
            w.height = HEIGHT * scale;
            for (control, count) in [
                (Control::Appearance, Appearance::ALL.len()),
                (Control::LiquidGlass, LiquidGlass::ALL.len()),
                (Control::Buddy, BUDDY_CHOICES),
                (Control::Season, SEASON_NAMES.len()),
                (Control::Accent, Accent::ALL.len()),
                (Control::Highlight, HIGHLIGHTS.len()),
            ] {
                w.page = page(match control {
                    Control::Buddy => "Buddy",
                    _ => "Appearance",
                });
                // Glass pictures are dim where this PC has no Transparency effects.
                if !w.enabled(control) {
                    continue;
                }
                for i in (0..count).rev() {
                    let row = w.layout().rows.into_iter().find(|p| p.control == control);
                    let target = row.unwrap().target;
                    let (x, y) = if control == Control::Buddy {
                        let cell = target.width() / BUDDY_PER_ROW as f32;
                        let stride = target.height() / BUDDY_ROWS as f32;
                        (
                            target.left() + cell * ((i % BUDDY_PER_ROW) as f32 + 0.5),
                            HEADER * scale
                                + target.top()
                                + stride * ((i / BUDDY_PER_ROW) as f32 + 0.3),
                        )
                    } else {
                        let cell = target.width() / count as f32;
                        (
                            target.left() + cell * (i as f32 + 0.5),
                            HEADER * scale + (target.top() + target.bottom()) / 2.0,
                        )
                    };
                    assert!(w.clickable_at(x, y));
                    w.press(x, y);
                    match control {
                        Control::Appearance => {
                            assert_eq!(w.values.settings.appearance, Appearance::ALL[i])
                        }
                        Control::LiquidGlass => {
                            assert_eq!(w.values.settings.liquid_glass, LiquidGlass::ALL[i])
                        }
                        Control::Buddy => {
                            assert_eq!(w.values.settings.buddy, in_cell(i))
                        }
                        Control::Season => {
                            assert_eq!(usize::from(w.values.settings.season), i)
                        }
                        Control::Highlight => {
                            assert_eq!(w.values.settings.highlight, HIGHLIGHTS[i])
                        }
                        _ => assert_eq!(w.values.settings.accent, Accent::ALL[i]),
                    }
                    // Picking what's already chosen changes nothing.
                    assert!(matches!(w.press(x, y), After::Nothing));
                    assert!(w.choice_menu.is_none());
                }
            }
        }
    }

    #[test]
    fn a_buddys_colour_and_accessory_are_picked_on_its_page() {
        let mut w = window();
        w.page = page("Buddy");
        (w.width, w.height) = (WIDTH, 1000.0);
        let middle = |w: &Window, control: Control, i: usize, count: usize| {
            let row = w.layout().rows.into_iter().find(|p| p.control == control);
            let target = row.unwrap().target;
            (
                target.left() + target.width() / count as f32 * (i as f32 + 0.5),
                HEADER + target.top() + DOT,
            )
        };
        // With the Buddy off, neither answers.
        let (x, y) = middle(&w, Control::BuddyColour, 1, crate::buddy::COLOURS.len());
        assert!(!w.clickable_at(x, y));
        let place = |name| crate::buddy::NAMES.iter().position(|&n| n == name).unwrap();
        w.values.settings.buddy = place("cat") as u8 + 1;
        for i in (0..crate::buddy::COLOURS.len()).rev() {
            let (x, y) = middle(&w, Control::BuddyColour, i, crate::buddy::COLOURS.len());
            w.press(x, y);
            assert_eq!(w.values.settings.buddy_colour, crate::buddy::COLOURS[i]);
        }
        for i in (0..WEAR_CHOICES).rev() {
            let (x, y) = middle(&w, Control::BuddyWear, i, WEAR_CHOICES);
            w.press(x, y);
            let wear = i.checked_sub(1).map(|i| crate::buddy::Wear::ALL[i]);
            assert_eq!(w.values.settings.buddy_wear, wear);
        }
        // One with its own hat takes no crown, and keeps what was picked.
        w.values.settings.buddy = place("wizard") as u8 + 1;
        w.values.settings.buddy_wear = Some(crate::buddy::Wear::Bow);
        let (x, y) = middle(&w, Control::BuddyWear, 1, WEAR_CHOICES);
        assert!(!w.clickable_at(x, y));
        w.press(x, y);
        assert_eq!(w.values.settings.buddy_wear, Some(crate::buddy::Wear::Bow));
        assert!(w.draw().is_some());
    }

    #[test]
    fn each_hot_corner_is_chosen_from_its_own_button_in_the_picture() {
        let mut w = window();
        w.page = page("Hot Corners");
        for scale in [1.0, 1.5] {
            w.scale = scale;
            w.width = WIDTH * scale;
            w.height = HEIGHT * scale;
            let row = w
                .layout()
                .rows
                .into_iter()
                .find(|p| p.control == Control::Corners);
            let target = row.unwrap().target;
            let buttons = corner_buttons(target);
            for (i, button) in buttons.iter().enumerate() {
                // Each is inside the picture, and none touches another.
                assert!(button.left() >= target.left() && button.right() <= target.right());
                assert!(button.top() >= target.top() && button.bottom() <= target.bottom());
                for other in &buttons[i + 1..] {
                    assert!(
                        button.right() <= other.left()
                            || other.right() <= button.left()
                            || button.bottom() <= other.top()
                            || other.bottom() <= button.top()
                    );
                }
                let (x, y) = (
                    (button.left() + button.right()) / 2.0,
                    HEADER * scale + (button.top() + button.bottom()) / 2.0,
                );
                assert!(w.clickable_at(x, y));
                assert_eq!(w.control_at(x, y), Some(Control::Corner(i)));
                w.press(x, y);
                assert!(matches!(w.choice_menu.take(), Some((Control::Corner(c), _)) if c == i));
            }
            // The rest of the picture is only a picture.
            let (x, y) = (
                (target.left() + target.right()) / 2.0,
                HEADER * scale + (target.top() + target.bottom()) / 2.0,
            );
            assert!(!w.clickable_at(x, y));
            assert_eq!(w.control_at(x, y), None);
            w.press(x, y);
            assert!(w.choice_menu.is_none());
        }
    }

    #[test]
    fn the_menu_bar_background_is_picked_from_two_pictures_and_the_dock_preview_is_only_a_picture()
    {
        let mut w = window();
        w.page = page("Menu Bar");
        let rows = w.layout().rows;
        let target = rows
            .iter()
            .find(|p| p.control == Control::BarBackground)
            .unwrap()
            .target;
        for (i, want) in [(1, true), (0, false)] {
            let cell = target.width() / 2.0;
            let (x, y) = (
                target.left() + cell * (i as f32 + 0.5),
                HEADER + (target.top() + target.bottom()) / 2.0,
            );
            assert!(w.clickable_at(x, y));
            w.press(x, y);
            assert_eq!(
                w.values.settings.features.has(Feature::MenuBarBackground),
                want
            );
        }
        w.page = page("Desktop & Dock");
        let rows = w.layout().rows;
        let target = rows
            .iter()
            .find(|p| p.control == Control::DockPreview)
            .unwrap()
            .target;
        let (x, y) = (
            (target.left() + target.right()) / 2.0,
            HEADER + (target.top() + target.bottom()) / 2.0,
        );
        assert!(!w.clickable_at(x, y));
        assert_eq!(w.control_at(x, y), None);
        w.press(x, y);
        assert!(w.choice_menu.is_none());
    }

    #[test]
    fn the_clock_page_shows_how_the_clock_reads_and_every_picture_draws() {
        let mut w = window();
        w.page = CLOCK;
        let rows = w.layout().rows;
        let preview = rows.iter().find(|p| p.control == Control::ClockPreview);
        assert!(preview.is_some());
        // Nothing in the preview can be clicked.
        let target = preview.unwrap().target;
        let (x, y) = (
            (target.left() + target.right()) / 2.0,
            HEADER + (target.top() + target.bottom()) / 2.0,
        );
        assert!(!w.clickable_at(x, y));
        for page in [CLOCK, CORNERS, page("Appearance")] {
            w.page = page;
            assert!(w.draw().is_some());
        }
        let text = |w: &Window| {
            let f = &w.values.settings.features;
            crate::menubar::clock_text(
                f.has(Feature::MenuBarDate),
                crate::menubar::ClockFormat {
                    weekday: f.has(Feature::ClockWeekday),
                    seconds: f.has(Feature::ClockSeconds),
                    hour24: f.has(Feature::Clock24Hour),
                },
            )
        };
        let with_date = text(&w);
        w.values.settings.features.set(Feature::MenuBarDate, false);
        assert!(text(&w).len() < with_date.len());
    }

    #[test]
    fn switches_flip_and_fold_away_what_hangs_on_them() {
        let mut w = window();
        w.flip(Control::Login);
        assert!(!w.values.settings.start_at_login);
        w.flip(Control::Feature(Feature::ShowMenuBar));
        assert!(!w.values.settings.features.has(Feature::ShowMenuBar));
        assert!(!w.enabled(Control::Feature(Feature::MenuBarTray)));
        assert!(!w.enabled(Control::Feature(Feature::MenuBarBattery)));
    }

    #[test]
    fn a_hidden_status_icon_folds_away_what_it_opens() {
        let mut w = window();
        assert!(w.enabled(Control::Feature(Feature::WifiMenu)));
        w.flip(Control::Feature(Feature::MenuBarNetwork));
        assert!(!w.enabled(Control::Feature(Feature::WifiMenu)));
        assert!(w.enabled(Control::Feature(Feature::MenuBarBattery)));
    }

    #[test]
    fn a_row_that_lacks_something_says_so_and_one_that_waits_folds_away() {
        let every = Control::Feature(Feature::MenuBarAllScreens);
        let glass = Control::Feature(Feature::Glass);
        assert!(lacks(Control::DockScreen, 1, true, true).is_some());
        assert!(lacks(Control::DockScreen, 2, true, true).is_none());
        assert!(lacks(Control::Scene(Scene::DockScreen), 1, true, true).is_some());
        assert!(lacks(Control::Scene(Scene::DockScreen), 2, true, true).is_none());
        // With the menu bar off its rows are dimmed and say nothing more.
        assert!(lacks(every, 1, true, true).is_some());
        assert!(lacks(every, 1, true, false).is_none());
        assert!(lacks(glass, 2, false, true).is_some());
        assert!(lacks(glass, 1, true, true).is_none());
        // Peek hangs under the previews: gone with them, back with them.
        let peek = Control::Feature(Feature::PeekPreviews);
        let mut w = window();
        w.page = page("Windows & Animations");
        w.values.settings.features.set(Feature::ShowPreviews, true);
        assert!(w.layout().rows.iter().any(|p| p.control == peek));
        w.values.settings.features.set(Feature::ShowPreviews, false);
        assert!(!w.layout().rows.iter().any(|p| p.control == peek));
    }

    #[test]
    fn an_extra_item_is_ticked_by_its_box_and_its_pop_up_waits_while_it_is_not() {
        let mut w = window();
        w.page = MENU_BAR;
        let focus = Control::BarExtra(Extra::Focus);
        let row = w.layout().rows.into_iter().find(|p| p.control == focus);
        let row = row.unwrap();
        let y = HEADER + (row.row.top() + row.row.bottom()) / 2.0 - w.scroll;
        let boxed = row.row.left() + (INDENT + CHECK / 2.0) * w.scale;
        let shown = |w: &Window| w.values.settings.extras[Extra::Focus as usize];
        assert_eq!(shown(&w), Shown::WhenActive);
        w.press(boxed, y);
        assert_eq!(shown(&w), Shown::Never);
        // Unticked, its segments do nothing.
        let (first, last) = (row.target.left() + 2.0, row.target.right() - 2.0);
        w.press(last, y);
        assert_eq!(shown(&w), Shown::Never);
        w.press(boxed, y);
        assert_eq!(shown(&w), Shown::WhenActive);
        // Ticked, each segment is one click.
        w.press(last, y);
        assert_eq!(shown(&w), Shown::Always);
        w.press(first, y);
        assert_eq!(shown(&w), Shown::WhenActive);
        w.press(last, y);
        // Ticked again, it shows what it showed when it was unticked.
        w.press(boxed, y);
        assert_eq!(shown(&w), Shown::Never);
        assert_eq!(w.segment_on(focus), 1);
        w.press(boxed, y);
        assert_eq!(shown(&w), Shown::Always);
    }

    #[test]
    fn a_checkbox_shows_and_sets_what_is_in_the_bar() {
        let mut w = window();
        let sound = Control::Feature(Feature::MenuBarVolume);
        let network = Control::Feature(Feature::MenuBarNetwork);
        let battery = Control::Feature(Feature::MenuBarBattery);
        // Turned off as a group, from the settings file, none shows and each can be ticked.
        w.values
            .settings
            .features
            .set(Feature::MenuBarStatus, false);
        for item in [sound, network, battery] {
            assert!(!w.switched_on(item) && w.enabled(item));
        }
        w.flip(network);
        assert!(w.switched_on(network) && !w.switched_on(sound) && !w.switched_on(battery));
        w.flip(sound);
        assert!(w.switched_on(network) && w.switched_on(sound));
        w.flip(sound);
        assert!(!w.switched_on(sound) && w.switched_on(network));
        // Wi-Fi's box is ticked only while its icon can show.
        let wifi = Control::Feature(Feature::WifiMenu);
        assert!(w.switched_on(wifi));
        w.flip(network);
        assert!(!w.switched_on(wifi) && !w.enabled(wifi));
        w.flip(network);
        assert!(w.switched_on(wifi));
        // A click on the box does it.
        w.page = MENU_BAR;
        let row = w.layout().rows.into_iter().find(|p| p.control == battery);
        let target = row.unwrap().target;
        let y = HEADER + (target.top() + target.bottom()) / 2.0;
        w.press(target.left() + 2.0, y);
        assert!(w.switched_on(battery));
    }

    #[test]
    fn clock_options_is_a_page_under_menu_bar() {
        let mut w = window();
        w.show_page(MENU_BAR);
        let row = w.layout().rows.into_iter();
        let target = row
            .filter(|p| p.control == Control::ClockOptions)
            .map(|p| p.target)
            .next()
            .unwrap();
        let y = HEADER + (target.top() + target.bottom()) / 2.0;
        w.press(target.left() + 2.0, y);
        assert_eq!((w.page, PAGES[w.page].name), (CLOCK, "Clock"));
        assert_eq!(PAGES[MENU_BAR].name, "Menu Bar");
        assert!(w.choice_menu.is_none() && w.nav().len() == LISTED);
        // The sidebar's keys start from Menu Bar, and the back arrow returns to it.
        w.step(true);
        assert_eq!(w.page, MENU_BAR + 1);
        w.go(true);
        w.go(true);
        assert_eq!(w.page, MENU_BAR);
        w.page = LISTED - 1;
        w.step(true);
        assert_eq!(w.page, LISTED - 1);
        // A search finds what's there, listed under Menu Bar, by the page's name too.
        let found: Vec<&str> = matches("clock").into_iter().map(|m| m.1).collect();
        assert!(found.contains(&"Show the date") && found.contains(&"Show seconds"));
        type_in(&mut w, "show seconds");
        assert_eq!(w.results[0].0, Entry::Page(MENU_BAR));
        w.enter();
        assert_eq!(w.page, CLOCK);
        assert_eq!(w.found, Some(Control::Feature(Feature::ClockSeconds)));
    }

    #[test]
    fn a_text_is_drawn_once_and_kept_while_the_window_is_open() {
        let style = text::Style {
            size: 14.0,
            bold: false,
        };
        let first = render("Space between icons", &style, 300).unwrap();
        let again = render("Space between icons", &style, 300).unwrap();
        assert!(Rc::ptr_eq(&first.0, &again.0));
        let wider = render("Space between icons", &style, 400).unwrap();
        assert!(!Rc::ptr_eq(&first.0, &wider.0));
        for i in 0..MOST_TEXTS + 5 {
            let _ = render(&format!("text {i}"), &style, 100);
        }
        assert!(TEXTS.with_borrow(|texts| texts.len()) <= MOST_TEXTS);
    }

    #[test]
    fn every_feature_has_a_switch() {
        for info in &crate::settings::FEATURES {
            // The first two are one pop-up, Minimized window animation, and the previews'
            // two are another, Show window previews on hover.
            // MenuBarStatus has none either: the checkboxes of `STATUS_ITEMS` stand for it,
            // and SeasonDesktop is picked by name, in the segments of Show over.
            if matches!(
                info.feature,
                Feature::MinimizeAnimation
                    | Feature::Genie
                    | Feature::ShowPreviews
                    | Feature::PreviewSingle
                    | Feature::MenuBarStatus
                    | Feature::MenuBarBackground
                    | Feature::SeasonDesktop
            ) {
                continue;
            }
            let control = Control::Feature(info.feature);
            assert!(
                all_rows().any(|row| row.control == control),
                "{} has no switch in the settings window",
                info.key
            );
        }
    }

    #[test]
    fn every_row_fits_on_its_page() {
        let mut w = window();
        for page in 0..PAGES.len() {
            w.page = page;
            let laid = w.layout();
            for p in &laid.rows {
                assert!(p.row.bottom() <= laid.bottom);
                assert!(p.target.right() <= (WIDTH - GUTTER) * w.scale);
                // The Buddy's stage fills its card from edge to edge.
                assert!(p.target.left() >= SIDEBAR + GUTTER);
            }
        }
    }

    #[test]
    fn captions_wrap_to_fit_the_narrowest_window() {
        let mut w = window();
        w.width = MIN_SIZE.0;
        for info in &crate::settings::FEATURES {
            w.values.settings.features.set(info.feature, true);
        }
        let style = text::Style {
            size: CAPTION_SIZE,
            bold: false,
        };
        for page in 0..PAGES.len() {
            w.page = page;
            for placed in w.layout().rows {
                for line in &placed.lines {
                    let (_, used) = text::render(line, &style, 4 * placed.room).unwrap();
                    assert!(used <= placed.room, "{}: {line}", placed.label);
                }
                // No word goes missing. What this PC lacks, such as a second screen or
                // Windows' transparency, is said in place of the row's explanation.
                let caption = all_rows()
                    .find(|row| row.control == placed.control)
                    .and_then(|row| row.caption);
                let said = w.lacks(placed.control).or(caption);
                assert_eq!(placed.lines.join(" "), said.unwrap_or_default());
            }
        }
    }

    #[test]
    fn a_row_with_a_picture_beside_its_switch_keeps_its_name_clear_of_it() {
        let mut w = window();
        w.width = MIN_SIZE.0;
        for info in &crate::settings::FEATURES {
            w.values.settings.features.set(info.feature, true);
        }
        let style = text::Style {
            size: 13.0,
            bold: false,
        };
        let mut seen = 0;
        for page in 0..PAGES.len() {
            w.page = page;
            for p in w.layout().rows {
                let Some(chip) = chip_width(p.control) else {
                    continue;
                };
                seen += 1;
                let (_, used) = text::render(p.label, &style, 4 * p.room).unwrap();
                let name_right = p.row.left() + p.indent * w.scale + used as f32;
                let chip_left = p.target.left() - (chip + CHIP_GAP) * w.scale;
                assert!(name_right <= chip_left, "{}", p.label);
            }
        }
        assert_eq!(seen, 7);
    }

    #[test]
    fn the_small_pictures_beside_switches_draw_on_and_off() {
        let mut w = window();
        for on in [false, true] {
            for info in &crate::settings::FEATURES {
                w.values.settings.features.set(info.feature, on);
            }
            for page in 0..PAGES.len() {
                w.page = page;
                assert!(w.draw().is_some());
            }
        }
    }

    #[test]
    fn no_name_is_cut_short_beside_its_pictures_or_segments_in_the_narrowest_window() {
        let mut w = window();
        w.width = MIN_SIZE.0;
        for info in &crate::settings::FEATURES {
            w.values.settings.features.set(info.feature, true);
        }
        let style = text::Style {
            size: 13.0,
            bold: false,
        };
        let mut stacked = 0;
        for page in 0..PAGES.len() {
            w.page = page;
            for p in w.layout().rows {
                if !(p.control.is_picker() || p.control.is_segmented()) || p.control.is_wide() {
                    continue;
                }
                let (_, used) = text::render(p.label, &style, 4 * p.room).unwrap();
                assert!(
                    used <= p.room,
                    "{} is cut short: {used} in {}",
                    p.label,
                    p.room
                );
                if stacks(p.control, w.column().1 - w.column().0, w.scale) {
                    stacked += 1;
                    // Under its name, in the card.
                    assert!(
                        p.target.top() >= p.row.top() + (ROW - 6.0) * w.scale,
                        "{}",
                        p.label
                    );
                    assert!(p.target.bottom() <= p.row.bottom(), "{}", p.label);
                    assert!(p.target.left() >= w.column().0, "{}", p.label);
                    assert!(p.target.right() <= w.column().1, "{}", p.label);
                }
            }
        }
        assert!(stacked >= 7);
        // With room they stay beside their names.
        w.width = WIDTH;
        w.page = PAGES
            .iter()
            .position(|p| p.name == "Desktop & Dock")
            .unwrap();
        let rows = w.layout().rows;
        let side = rows
            .iter()
            .find(|p| p.control == Control::Scene(Scene::DockSide))
            .unwrap();
        assert!(side.target.top() < side.row.top() + ROW * w.scale);
    }

    #[test]
    fn a_row_that_waits_on_a_switch_folds_away_with_it() {
        let mut w = window();
        let has =
            |w: &Window, control: Control| w.layout().rows.iter().any(|p| p.control == control);
        let spotlight = PAGES.iter().position(|p| p.name == "Spotlight").unwrap();
        let appearance = PAGES.iter().position(|p| p.name == "Appearance").unwrap();
        w.page = spotlight;
        w.values.settings.features.set(Feature::SpotlightWeb, true);
        assert!(has(&w, Control::SearchEngine));
        w.values.settings.features.set(Feature::SpotlightWeb, false);
        assert!(!has(&w, Control::SearchEngine));
        if crate::glass::transparent() {
            w.page = appearance;
            w.values.settings.features.set(Feature::Glass, true);
            assert!(has(&w, Control::LiquidGlass));
            w.values.settings.features.set(Feature::Glass, false);
            assert!(!has(&w, Control::LiquidGlass));
        }
    }

    #[test]
    fn the_timer_has_its_box_and_no_choice_and_restore_defaults_says_why_it_waits() {
        let mut w = window();
        assert!(segments(Control::BarExtra(Extra::Timer)).is_empty());
        assert!(!segments(Control::BarExtra(Extra::Focus)).is_empty());
        w.page = PAGES.iter().position(|p| p.name == "Menu Bar").unwrap();
        for p in w.layout().rows {
            assert!(p.target.width() >= 1.0, "{}", p.label);
        }
        // Nothing changed: it waits, and says so; change one thing and it is ready.
        assert!(w.lacks(Control::RestoreDefaults).is_some());
        assert!(!w.enabled(Control::RestoreDefaults));
        w.values.settings.features.set(
            Feature::Badges,
            !w.values.settings.features.has(Feature::Badges),
        );
        assert!(w.lacks(Control::RestoreDefaults).is_none());
        assert!(w.enabled(Control::RestoreDefaults));
    }

    #[test]
    fn page_keys_scroll_the_page_by_what_is_in_view() {
        let mut w = window();
        w.height = MIN_SIZE.1;
        w.page = PAGES
            .iter()
            .position(|p| p.name == "Desktop & Dock")
            .unwrap();
        let most = (w.layout().bottom - w.view_height()).max(0.0);
        assert!(most > 0.0);
        w.scroll_page(VK_NEXT.0);
        assert!(w.scroll > 0.0 && w.scroll <= w.view_height());
        w.scroll_page(VK_END.0);
        assert_eq!(w.scroll, most);
        w.scroll_page(VK_PRIOR.0);
        assert!(w.scroll < most);
        w.scroll_page(VK_HOME.0);
        assert_eq!(w.scroll, 0.0);
    }

    #[test]
    fn the_arrows_go_back_and_forward_through_the_pages_shown() {
        let mut w = window();
        assert!(!w.can_go(true) && !w.can_go(false));
        w.show_page(2);
        w.show_page(4);
        w.go(true);
        assert_eq!(w.page, 2);
        w.go(false);
        assert_eq!(w.page, 4);
        w.go(true);
        w.show_page(1);
        assert!(!w.can_go(false));
        w.go(true);
        assert_eq!(w.page, 2);
        // They are buttons, not part of the strip that drags the window.
        let (x, y) = (w.column().0 + 5.0, ARROWS_TOP + 5.0);
        assert_eq!(w.arrow_at(x, y), Some(true));
        assert_eq!(w.arrow_at(x + ARROWS.0 / 2.0, y), Some(false));
        assert_eq!(
            w.hit_test(x, y, true),
            windows::Win32::UI::WindowsAndMessaging::HTCLIENT
        );
    }

    #[test]
    fn a_press_only_reaches_the_row_it_is_in() {
        let mut w = window();
        for page in 0..PAGES.len() {
            w.page = page;
            for p in w.layout().rows {
                let x = p.target.left() + 1.0;
                for y in [p.row.top(), p.row.bottom() - 0.5] {
                    let hit = w.pressed_row(x, y);
                    assert!(hit.is_none_or(|h| h.control == p.control), "{}", p.label);
                }
                let mid = (p.target.top() + p.target.bottom()) / 2.0;
                assert!(
                    w.pressed_row(x, mid)
                        .is_some_and(|h| h.control == p.control)
                );
                // Left of a pop-up's value is just the page.
                if p.control.is_choice() {
                    assert!(p.target.width() < CHOICE.0);
                    assert!(w.pressed_row(p.target.left() - 20.0, mid).is_none());
                }
            }
        }
    }

    #[test]
    fn pages_lights_and_the_title_strip_are_where_they_are_drawn() {
        use windows::Win32::UI::WindowsAndMessaging::{HTBOTTOMRIGHT, HTLEFT};
        let w = window();
        let (x, y) = (LIGHTS.0 + 6.0, LIGHTS.1 + 6.0);
        assert_eq!(w.light_at(x, y), Some(Light::Close));
        assert_eq!(w.hit_test(x, y, true), HTCLIENT);
        assert_eq!(w.hit_test(x + 40.0, y, true), HTMAXBUTTON);
        assert_eq!(w.hit_test(400.0, 20.0, true), HTCAPTION);
        assert_eq!(w.hit_test(400.0, 80.0, true), HTCLIENT);
        assert_eq!(w.hit_test(1.0, 300.0, true), HTLEFT);
        assert_eq!(w.hit_test(1.0, 300.0, false), HTCLIENT);
        assert_eq!(w.hit_test(WIDTH - 1.0, HEIGHT - 1.0, true), HTBOTTOMRIGHT);
        assert!(w.in_search(60.0, HEADER + 1.0));
        assert_eq!(w.hit_test(60.0, HEADER + 1.0, true), HTCLIENT);
        assert_eq!(w.entry_at(60.0, LIST_TOP + 1.0), Some(0));
        // The gap between two groups is nobody's.
        assert_eq!(w.entry_at(60.0, LIST_TOP + NAV_ROW + 1.0), Some(1));
        assert_eq!(w.entry_at(60.0, LIST_TOP + 2.0 * NAV_ROW + 1.0), Some(2));
        assert_eq!(w.entry_at(60.0, LIST_TOP + 3.0 * NAV_ROW + 1.0), None);
        assert_eq!(
            w.entry_at(60.0, LIST_TOP + 3.0 * NAV_ROW + GROUP_GAP + 1.0),
            Some(3)
        );
        // Every page is in view in the smallest window.
        assert!(w.nav_height() <= MIN_SIZE.1 - LIST_TOP - FOOT);
    }

    /// Renders the pages with pictures of the screen over this PC's own wallpaper, to
    /// `wallpaper-<n>.png`. Never for the docs: they hold nobody's wallpaper.
    #[test]
    #[ignore]
    fn preview_over_my_wallpaper() {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        settings_scenes::show_real_wallpaper(true);
        let mut w = window();
        w.scale = 1.5;
        w.width = WIDTH * 1.5;
        w.height = HEIGHT * 1.5;
        for (dark, look) in [(true, "dark"), (false, "light")] {
            crate::theme::set_dark(dark);
            for (n, name) in ["Desktop & Dock", "Windows & Animations", "Menu Bar"]
                .into_iter()
                .enumerate()
            {
                w.page = page(name);
                w.draw()
                    .unwrap()
                    .save_png(format!("wallpaper-{n}-{look}.png"))
                    .unwrap();
            }
        }
        crate::theme::set_dark(true);
        settings_scenes::show_real_wallpaper(false);
    }

    /// Renders the pages with rows of pictures at the narrowest window, to
    /// `settings-narrow-<n>.png`.
    #[test]
    #[ignore]
    fn preview_narrow() {
        let mut w = window();
        w.scale = 1.5;
        w.search.caret_on = false;
        w.width = MIN_SIZE.0 * 1.5;
        w.height = 2.0 * MIN_SIZE.1 * 1.5;
        crate::theme::set_dark(false);
        for page in [1, 2, 3, 4, 5, 6] {
            w.page = page;
            w.draw()
                .unwrap()
                .save_png(format!("settings-narrow-{page}.png"))
                .unwrap();
        }
        crate::theme::set_dark(true);
    }

    /// Renders every page to `settings-<n>.png`, to look at without opening the window.
    #[test]
    #[ignore]
    fn preview_pages() {
        let mut w = window();
        w.scale = 1.5;
        w.search.caret_on = false;
        w.width = WIDTH * 1.5;
        w.height = HEIGHT * 1.5;
        for (dark, look) in [(true, "dark"), (false, "light")] {
            crate::theme::set_dark(dark);
            for page in 0..PAGES.len() {
                w.page = page;
                w.hover = if page == 1 {
                    Hover::Lights
                } else {
                    Hover::Entry(3)
                };
                w.draw()
                    .unwrap()
                    .save_png(format!("settings-{page}-{look}.png"))
                    .unwrap();
                // The page's end, too, when it's longer than the window.
                w.scroll = 100_000.0;
                w.clamp_scroll();
                w.draw()
                    .unwrap()
                    .save_png(format!("settings-{page}-{look}-end.png"))
                    .unwrap();
                w.scroll = 0.0;
            }
            for query in ["dock", "qqqq"] {
                type_in(&mut w, query);
                w.step(true);
                w.step(true);
                w.draw()
                    .unwrap()
                    .save_png(format!("settings-search-{query}-{look}.png"))
                    .unwrap();
                w.escape();
                w.focus(false);
            }
        }
        crate::theme::set_dark(true);
    }

    /// A picture the size of the window to paint into, without a window.
    struct Screen {
        dc: HDC,
        bitmap: HBITMAP,
        bits: *const u8,
        len: usize,
    }

    impl Screen {
        fn new(w: &Window) -> Screen {
            let (width, height) = (w.width as i32, w.height as i32);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = unsafe { CreateCompatibleDC(None) };
            let mut bits = std::ptr::null_mut();
            let bitmap =
                unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
                    .unwrap();
            unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };
            Screen {
                dc,
                bitmap,
                bits: bits.cast(),
                len: (width * height * 4) as usize,
            }
        }

        fn shown(&self) -> Vec<u8> {
            unsafe {
                let _ = GdiFlush();
                std::slice::from_raw_parts(self.bits, self.len).to_vec()
            }
        }
    }

    impl Drop for Screen {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteDC(self.dc);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
        }
    }

    #[test]
    fn the_stage_drawn_alone_lands_where_the_whole_window_would_put_it() {
        let mut w = window();
        w.page = BUDDY_PAGE;
        w.values.settings.buddy = 6;
        // Small enough that the page scrolls, and the stage goes under the header.
        (w.width, w.height) = MIN_SIZE;
        let screen = Screen::new(&w);
        let whole = RECT {
            left: 0,
            top: 0,
            right: w.width as i32,
            bottom: w.height as i32,
        };
        for scroll in [0.0, 60.0] {
            w.scroll = scroll;
            w.stage_ms = 0;
            w.paint_to(screen.dc, whole);
            let before = screen.shown();
            w.stage_ms = 4200;
            let (x, y, width, height) = w.stage_place().unwrap();
            let stage = RECT {
                left: x,
                top: y.max(HEADER as i32),
                right: x + width as i32,
                bottom: y + height as i32,
            };
            w.paint_to(screen.dc, stage);
            let alone = screen.shown();
            w.paint_to(screen.dc, whole);
            let all = screen.shown();
            // To within a rounding at the corners.
            let off = alone.iter().zip(&all).filter(|(a, b)| a.abs_diff(**b) > 2);
            assert_eq!(off.count(), 0, "scrolled {scroll}");
            if animations() {
                assert!(before != alone, "nothing moved");
            }
        }
    }

    #[test]
    fn the_picker_shows_every_buddy_once() {
        let mut shown: Vec<u8> = (0..BUDDY_CHOICES).map(in_cell).collect();
        shown.sort_unstable();
        assert!(shown.into_iter().eq(0..BUDDY_CHOICES as u8));
    }

    #[test]
    fn the_buddys_stroll_goes_out_and_back() {
        assert_eq!(stroll(0, 100.0), (0.0, 0, false));
        assert_eq!(stroll(5500, 100.0), (100.0, 2, false));
        let (away, face, left) = stroll(8500, 100.0);
        assert!(away.abs() < 1.0 && left && face >= crate::buddy::WALK);
        assert_eq!(stroll(10_500, 100.0), (-100.0, 0, true));
        assert_eq!(stroll(12_000, 100.0), stroll(0, 100.0));
    }
}
