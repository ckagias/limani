//! Apps, as on macOS Tahoe, where it took Launchpad's place: a panel in the middle of the
//! screen with a search field, category tags along the top and every installed app below it
//! A to Z, scrolling up and down, with the ones used most first. The ⋯ button switches
//! between a grid and a list. It opens from its icon in the Dock, or a tap of the Windows key.
//! Typing searches, the arrows
//! and Return pick an app, Tab steps through the categories, and Esc or a click anywhere else
//! puts it away. Right-clicking an app offers what else can be done with it.
//!
//! The apps and their icons are gathered on a background thread and kept, so it opens at once
//! the next time; it draws whatever is ready and fills in the rest as it arrives. Windows
//! doesn't sort apps into categories, so they're told from the apps' names.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tiny_skia::{
    Color, GradientStop, IntRect, LineCap, LinearGradient, Paint, PathBuilder, Pixmap, PixmapPaint,
    Point, SpreadMode, Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, IDC_ARROW, IDC_HAND,
    IDC_IBEAM, PostMessageW, SW_HIDE, SWP_SHOWWINDOW, SetForegroundWindow, ShowWindow, WA_INACTIVE,
    WM_ACTIVATE, WM_APP, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, w};

use crate::field::{Change, Field, Place};
use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

const OPEN_MS: f32 = 130.0;
const CLOSE_MS: f32 = 110.0;
const FRAME_TIMER: usize = 1;
const FRAME_MS: u32 = 15;
const CARET_TIMER: usize = 2;
/// Asks for the front again while Windows holds it back, as after a tap of the Windows key.
const FOCUS_TIMER: usize = 3;
const FOCUS_TRIES: u32 = 12;
/// From the gathering thread: more apps or icons are ready.
const WM_GATHERED: u32 = WM_APP + 1;

/// Room around the panel for its shadow.
const MARGIN: f32 = 28.0;
const PANEL_W: f32 = 1000.0;
const PANEL_H: f32 = 700.0;
const RADIUS: f32 = 26.0;
/// The search row, then the category tags under it.
const FIELD_H: f32 = 58.0;
const TAGS_H: f32 = 46.0;
/// Space either side of the apps, and under them.
const SIDE: f32 = 18.0;
const BOTTOM: f32 = 12.0;
const GRID_CELL_W: f32 = 116.0;
const GRID_CELL_H: f32 = 112.0;
const GRID_ICON: f32 = 64.0;
const LIST_ROW: f32 = 44.0;
const LIST_ICON: f32 = 30.0;
/// The most apps in the row of the ones used most.
const SUGGESTED: usize = 7;

/// The categories Apps sorts apps into, in the order their tags are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Category {
    Productivity,
    Creativity,
    Social,
    Entertainment,
    Games,
    Reading,
    Developer,
    Utilities,
    Other,
}

impl Category {
    const ALL: [Category; 9] = [
        Category::Productivity,
        Category::Creativity,
        Category::Social,
        Category::Entertainment,
        Category::Games,
        Category::Reading,
        Category::Developer,
        Category::Utilities,
        Category::Other,
    ];

    fn name(self) -> &'static str {
        match self {
            Category::Productivity => "Productivity & Finance",
            Category::Creativity => "Creativity",
            Category::Social => "Social",
            Category::Entertainment => "Entertainment",
            Category::Games => "Games",
            Category::Reading => "Information & Reading",
            Category::Developer => "Developer Tools",
            Category::Utilities => "Utilities",
            Category::Other => "Other",
        }
    }

    /// Words in app names that tell each category, checked in this order. A phrase matches
    /// anywhere; a single word only as a whole word.
    fn words(self) -> &'static [&'static str] {
        match self {
            Category::Games => &[
                "steam",
                "epic games",
                "battle.net",
                "riot client",
                "valorant",
                "league of legends",
                "call of duty",
                "xbox",
                "minecraft",
                "ea app",
                "ubisoft",
                "gog galaxy",
                "rockstar",
                "fortnite",
                "solitaire",
                "overwatch",
                "roblox",
                "game",
                "games",
                "playnite",
                "heroic",
            ],
            Category::Developer => &[
                "visual studio",
                "code",
                "git",
                "github",
                "terminal",
                "powershell",
                "python",
                "node.js",
                "docker",
                "wsl",
                "ubuntu",
                "android studio",
                "intellij",
                "pycharm",
                "rider",
                "webstorm",
                "clion",
                "command prompt",
                "sql",
                "postman",
                "unity",
                "unreal",
                "antigravity",
                "cursor",
                "windsurf",
                "zed",
                "sublime",
                "notepad++",
                "developer",
                "debug",
                "rust",
                "java",
                "jdk",
                "putty",
                "winscp",
                "wireshark",
            ],
            Category::Social => &[
                "discord",
                "whatsapp",
                "telegram",
                "signal",
                "slack",
                "teams",
                "zoom",
                "skype",
                "messenger",
                "instagram",
                "facebook",
                "twitter",
                "x",
                "phone link",
                "reddit",
                "linkedin",
                "threads",
                "mail",
                "outlook",
                "thunderbird",
            ],
            Category::Entertainment => &[
                "spotify",
                "netflix",
                "vlc",
                "media player",
                "music",
                "movies",
                "tv",
                "prime video",
                "disney",
                "youtube",
                "twitch",
                "itunes",
                "apple tv",
                "plex",
                "stremio",
                "mpv",
                "foobar2000",
                "winamp",
                "podcasts",
                "crunchyroll",
            ],
            Category::Creativity => &[
                "photoshop",
                "illustrator",
                "premiere",
                "after effects",
                "lightroom",
                "indesign",
                "blender",
                "figma",
                "gimp",
                "paint",
                "paint.net",
                "obs",
                "obs studio",
                "davinci",
                "audacity",
                "krita",
                "inkscape",
                "camera",
                "clipchamp",
                "photos",
                "capcut",
                "canva",
                "affinity",
                "fl studio",
                "ableton",
                "handbrake",
                "shotcut",
                "kdenlive",
                "sound recorder",
                "photo",
            ],
            Category::Productivity => &[
                "word",
                "excel",
                "powerpoint",
                "onenote",
                "office",
                "microsoft 365",
                "notion",
                "obsidian",
                "acrobat",
                "pdf",
                "calendar",
                "todo",
                "to do",
                "notepad",
                "onedrive",
                "dropbox",
                "google drive",
                "evernote",
                "sticky notes",
                "libreoffice",
                "access",
                "publisher",
                "project",
                "visio",
                "trello",
                "money",
                "finance",
                "bank",
                "wallet",
                "tradingview",
            ],
            Category::Reading => &[
                "edge",
                "chrome",
                "brave",
                "firefox",
                "opera",
                "vivaldi",
                "browser",
                "news",
                "weather",
                "maps",
                "kindle",
                "reader",
                "copilot",
                "chatgpt",
                "claude",
                "perplexity",
                "gemini",
                "wikipedia",
                "books",
                "dictionary",
                "translate",
                "tips",
                "get help",
            ],
            Category::Utilities => &[
                "settings",
                "control panel",
                "task manager",
                "calculator",
                "clock",
                "alarms",
                "file explorer",
                "explorer",
                "7-zip",
                "winrar",
                "everything",
                "powertoys",
                "nvidia",
                "geforce",
                "amd",
                "radeon",
                "intel",
                "logitech",
                "razer",
                "corsair",
                "steelseries",
                "device manager",
                "disk",
                "defragment",
                "registry",
                "system",
                "recovery",
                "character map",
                "remote desktop",
                "snipping tool",
                "windows tools",
                "security",
                "backup",
                "update",
                "installer",
                "driver",
                "cleanup",
                "magnifier",
                "narrator",
                "on-screen keyboard",
                "quick assist",
                "print",
                "scan",
                "vpn",
                "bluetooth",
                "limani",
                "keyboard",
                "mouse",
                "monitor",
                "uninstall",
                "manager",
                "tool",
                "tools",
                "utility",
                "utilities",
                "cpu-z",
                "hwmonitor",
                "afterburner",
                "msi",
                "asus",
                "armoury",
                "icue",
                "ccleaner",
                "malwarebytes",
                "defender",
                "antivirus",
                "terminal",
                "command",
            ],
            Category::Other => &[],
        }
    }
}

/// The category an app's name suggests, or Other.
fn category_of(name: &str) -> Category {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '.' || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let spaced = format!(" {} ", words.join(" "));
    for category in [
        Category::Games,
        Category::Developer,
        Category::Social,
        Category::Entertainment,
        Category::Creativity,
        Category::Productivity,
        Category::Reading,
        Category::Utilities,
    ] {
        let found = category.words().iter().any(|word| {
            if word.contains(' ') {
                spaced.contains(&format!(" {word} "))
            } else {
                words.contains(word)
            }
        });
        if found {
            return category;
        }
    }
    Category::Other
}

/// An app as Apps lists it.
#[derive(Clone)]
struct Listed {
    name: String,
    /// A `shell:AppsFolder\<id>` name, to start it and to find its icon.
    target: String,
    category: Category,
    icon: Option<Arc<Pixmap>>,
}

/// What the gathering thread has found, kept between openings.
struct Catalog {
    apps: Vec<Listed>,
    /// The size the icons were loaded at.
    icon_size: u32,
    gathered: Option<Instant>,
    gathering: bool,
}

fn catalog() -> &'static Arc<Mutex<Catalog>> {
    static CATALOG: OnceLock<Arc<Mutex<Catalog>>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        Arc::new(Mutex::new(Catalog {
            apps: Vec::new(),
            icon_size: 0,
            gathered: None,
            gathering: false,
        }))
    })
}

/// The Apps window open now, told as icons arrive; 0 while Apps is closed. Each opening makes
/// a new window, so the gathering thread looks here each time rather than keeping the one
/// that started it.
static LISTENER: AtomicIsize = AtomicIsize::new(0);

/// Makes `hwnd` the window told as icons arrive, or with `on` false stops telling it.
fn listen(hwnd: HWND, on: bool) {
    let raw = hwnd.0 as isize;
    if on {
        LISTENER.store(raw, Ordering::Relaxed);
    } else {
        let _ = LISTENER.compare_exchange(raw, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
}

/// The icon size Apps draws at on this screen.
fn icon_size() -> u32 {
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    (GRID_ICON * scale).round() as u32
}

/// Gathers the apps and their icons in the background before Apps first opens, so it shows
/// them straight away.
pub fn preload() {
    gather(icon_size());
}

/// Lists the apps again on a background thread if it's been a while, then loads their icons
/// `icon_size` big, posting `WM_GATHERED` to the open Apps window as they come.
fn gather(icon_size: u32) {
    let shared = catalog().clone();
    {
        let mut c = shared.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = c.icon_size == icon_size
            && c.gathered
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60));
        if fresh || c.gathering {
            return;
        }
        c.gathering = true;
    }
    let tell = || {
        let raw = LISTENER.load(Ordering::Relaxed);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as _)), WM_GATHERED, WPARAM(0), LPARAM(0));
            }
        }
    };
    std::thread::spawn(move || {
        // Some icons come from shell extensions that only work in a single-threaded apartment.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let found = crate::search_sources::apps();
        let mut kept: HashMap<String, Arc<Pixmap>> = {
            let c = shared.lock().unwrap_or_else(|e| e.into_inner());
            if c.icon_size == icon_size {
                c.apps
                    .iter()
                    .filter_map(|a| Some((a.target.clone(), a.icon.clone()?)))
                    .collect()
            } else {
                HashMap::new()
            }
        };
        let mut apps: Vec<Listed> = Vec::new();
        for entry in found {
            if apps.iter().any(|a| a.target == entry.target) {
                continue;
            }
            apps.push(Listed {
                icon: kept.remove(&entry.target),
                category: category_of(&entry.name),
                name: entry.name,
                target: entry.target,
            });
        }
        sort_by_name(&mut apps);
        {
            let mut c = shared.lock().unwrap_or_else(|e| e.into_inner());
            c.apps = apps.clone();
            c.icon_size = icon_size;
        }
        tell();
        // In list order, so the top of the list fills in first.
        let mut missing: Vec<usize> = (0..apps.len())
            .filter(|&i| apps[i].icon.is_none())
            .collect();
        let mut since_told = 0;
        let mut store = |i: usize, icon: Pixmap, apps: &mut Vec<Listed>| {
            let icon = Arc::new(icon);
            {
                let mut c = shared.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(app) = c.apps.get_mut(i).filter(|a| a.target == apps[i].target) {
                    app.icon = Some(icon.clone());
                }
            }
            apps[i].icon = Some(icon);
            since_told += 1;
            if since_told == 12 {
                since_told = 0;
                tell();
            }
        };
        // In a helper process, so the memory the shell keeps for big icons goes with it.
        let names: Vec<String> = missing.iter().map(|&i| apps[i].target.clone()).collect();
        if let Some(mut loader) = crate::icon_helper::spawn(icon_size, &names) {
            let mut answered = vec![false; missing.len()];
            while let Some((k, icon)) = loader.next() {
                let Some(&i) = missing.get(k) else { break };
                answered[k] = true;
                if let Some(icon) = icon {
                    store(i, icon, &mut apps);
                }
            }
            // Anything it didn't get to (it stopped early) is loaded here after all.
            missing = missing
                .into_iter()
                .zip(answered)
                .filter_map(|(i, done)| (!done).then_some(i))
                .collect();
        }
        for i in missing {
            let item: Option<IShellItem> =
                unsafe { SHCreateItemFromParsingName(&HSTRING::from(&apps[i].target), None).ok() };
            if let Some(icon) = item.and_then(|item| crate::icons::load(&item, icon_size)) {
                store(i, icon, &mut apps);
            }
        }
        {
            let mut c = shared.lock().unwrap_or_else(|e| e.into_inner());
            c.gathered = Some(Instant::now());
            c.gathering = false;
        }
        tell();
    });
}

/// A to Z, ignoring case.
fn sort_by_name(apps: &mut [Listed]) {
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
}

/// How well `name` matches what was typed: a match at the start comes first, then one at the
/// start of a word, one anywhere, and last what else Spotlight would find: initials, words in
/// any order or a letter left out. None if it doesn't match.
fn rank(name: &str, query: &str) -> Option<u8> {
    let name = crate::search::fold(name);
    let query = crate::search::fold(query.trim());
    if query.is_empty() || name.starts_with(&query) {
        return Some(0);
    }
    let word_start = name
        .match_indices(&query)
        .any(|(i, _)| name[..i].ends_with(|c: char| !c.is_alphanumeric()));
    if word_start {
        return Some(1);
    }
    if name.contains(&query) {
        return Some(2);
    }
    crate::search::finds(&name, &query).then_some(3)
}

/// Which of `apps` to show for `query` in `category` (None for all), best first and A to Z
/// within each rank.
fn filter(apps: &[Listed], query: &str, category: Option<Category>) -> Vec<usize> {
    let mut shown: Vec<(u8, usize)> = apps
        .iter()
        .enumerate()
        .filter(|(_, a)| category.is_none_or(|c| a.category == c))
        .filter_map(|(i, a)| Some((rank(&a.name, query)?, i)))
        .collect();
    shown.sort();
    shown.into_iter().map(|(_, i)| i).collect()
}

/// The apps opened most (from here or Spotlight), most first: indexes into `apps`.
fn most_used(apps: &[Listed], uses: &HashMap<String, u32>) -> Vec<usize> {
    let mut used: Vec<(u32, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, a)| Some((*uses.get(&a.target).filter(|&&n| n > 0)?, i)))
        .collect();
    used.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    used.into_iter().take(SUGGESTED).map(|(_, i)| i).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Grid,
    List,
}

/// One app's place in the scrolling part, which starts at (0, 0).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    app: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Places the apps in the scrolling part, `width` wide: the ones used most in a row of their
/// own above the rest in the grid. Returns the places, the height they take, and where the
/// line under the ones used most goes.
fn lay_out(
    view: View,
    width: f32,
    s: f32,
    suggested: &[usize],
    shown: &[usize],
) -> (Vec<Cell>, f32, Option<f32>) {
    let mut cells = Vec::new();
    match view {
        View::Grid => {
            let columns = ((width / (GRID_CELL_W * s)).floor() as usize).max(1);
            let cell_w = width / columns as f32;
            let cell_h = GRID_CELL_H * s;
            let mut top = 4.0 * s;
            let mut divider = None;
            let mut place = |list: &[usize], top: f32| -> f32 {
                for (i, &app) in list.iter().enumerate() {
                    cells.push(Cell {
                        app,
                        x: (i % columns) as f32 * cell_w,
                        y: top + (i / columns) as f32 * cell_h,
                        w: cell_w,
                        h: cell_h,
                    });
                }
                top + list.len().div_ceil(columns) as f32 * cell_h
            };
            if !suggested.is_empty() {
                let row = &suggested[..suggested.len().min(columns)];
                top = place(row, top);
                divider = Some(top + 6.0 * s);
                top += 14.0 * s;
            }
            let bottom = place(shown, top);
            (cells, bottom, divider)
        }
        View::List => {
            let row = LIST_ROW * s;
            for (i, &app) in shown.iter().enumerate() {
                cells.push(Cell {
                    app,
                    x: 0.0,
                    y: 4.0 * s + i as f32 * row,
                    w: width,
                    h: row,
                });
            }
            (cells, 8.0 * s + shown.len() as f32 * row, None)
        }
    }
}

/// The cell an arrow key moves to from `at`: the next or previous one, or the nearest one in
/// the row above or below.
fn step(cells: &[Cell], at: usize, key: u16) -> usize {
    let here = cells[at];
    let centre = |c: &Cell| c.x + c.w / 2.0;
    let row_of = |y: f32, below: bool| {
        cells
            .iter()
            .map(|c| c.y)
            .filter(|&cy| if below { cy > y + 0.5 } else { cy < y - 0.5 })
            .fold(None, |best: Option<f32>, cy| {
                Some(match best {
                    None => cy,
                    Some(b) if below => b.min(cy),
                    Some(b) => b.max(cy),
                })
            })
    };
    match key {
        k if k == VK_RIGHT.0 => (at + 1).min(cells.len() - 1),
        k if k == VK_LEFT.0 => at.saturating_sub(1),
        k if k == VK_DOWN.0 || k == VK_UP.0 => {
            let Some(row) = row_of(here.y, k == VK_DOWN.0) else {
                return at;
            };
            cells
                .iter()
                .enumerate()
                .filter(|(_, c)| (c.y - row).abs() < 0.5)
                .min_by(|a, b| {
                    (centre(a.1) - centre(&here))
                        .abs()
                        .total_cmp(&(centre(b.1) - centre(&here)).abs())
                })
                .map_or(at, |(i, _)| i)
        }
        _ => at,
    }
}

/// What a press of the mouse button landed on.
#[derive(Clone, Copy, PartialEq)]
enum Press {
    Cell(usize),
    Tag(usize),
    More,
    /// Inside the panel, on nothing that does anything.
    Panel,
    /// Outside the panel, in the room for its shadow: letting go there puts Apps away.
    Outside,
}

struct Pad {
    hwnd: HWND,
    scale: f32,
    /// The window's top-left corner on screen, and its size, shadow included.
    origin: POINT,
    size: (u32, u32),
    surface: Option<Surface>,
    apps: Vec<Listed>,
    uses: HashMap<String, u32>,
    field: Field,
    category: Option<Category>,
    view: View,
    /// The categories that have apps, for their tags.
    categories: Vec<Category>,
    cells: Vec<Cell>,
    content_h: f32,
    divider: Option<f32>,
    scroll: f32,
    tags_scroll: f32,
    /// Marked by the pointer, the arrow keys or searching: an index into `cells`.
    selected: Option<usize>,
    /// The pointer marked `selected`: it lets go when the pointer moves off it.
    pointed: bool,
    /// Windows will say when the pointer leaves the window.
    tracking: bool,
    press: Option<Press>,
    last_mouse: (i32, i32),
    opened: Instant,
    /// Going away: when it started and the opacity it started from.
    closing: Option<(Instant, f32)>,
    /// A menu is open: losing the front to it doesn't put Apps away.
    menu_open: bool,
    /// Tries left at taking the front.
    focus_tries: u32,
    /// Rendered names by words, size, room and whether they were for the dark look.
    labels: HashMap<(String, u32, u32, bool), text::Rendered>,
    /// The window in front before Apps opened, given the front back when nothing was started.
    previous: Option<HWND>,
    glass: crate::glass::Glass,
    /// What was on the screen where Apps opened, which its edge bends.
    behind: Option<crate::lens::Picture>,
}

thread_local! {
    static PAD: RefCell<Option<Pad>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Pad) -> R) -> Option<R> {
    PAD.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Whether Apps is showing (and not on its way out).
pub fn active() -> bool {
    PAD.with(|p| {
        p.try_borrow()
            .is_ok_and(|p| p.as_ref().is_some_and(|p| p.closing.is_none()))
    })
}

/// Opens Apps, or puts it away if it's open, as its Dock icon does.
pub fn toggle() {
    if active() {
        close(None);
    } else {
        open();
    }
}

/// Opens Apps searching for `query`, as Ctrl+1 in Spotlight does, giving the front back to
/// `previous` when it's put away without opening anything.
pub fn open_with(query: &str, previous: Option<HWND>) {
    open();
    with(|p| {
        if previous.is_some() {
            p.previous = previous;
        }
        p.field = Field::with(query);
        p.refilter();
    });
}

fn view_path() -> Option<std::path::PathBuf> {
    Some(crate::settings::path()?.with_file_name("apps.txt"))
}

/// Grid or List, as last chosen.
fn saved_view() -> View {
    let text = match view_path().map(|p| crate::files::read(&p)) {
        Some(crate::files::Read::Text(text)) => Some(text),
        _ => None,
    };
    if text.is_some_and(|t| t.trim() == "view=list") {
        View::List
    } else {
        View::Grid
    }
}

fn save_view(view: View) {
    if let Some(path) = view_path() {
        let text = if view == View::List {
            "view=list\n"
        } else {
            "view=grid\n"
        };
        let _ = crate::files::write(&path, text);
    }
}

fn open() {
    // Still fading out from last time: start again from here.
    if let Some(hwnd) = PAD.with_borrow_mut(|p| p.take().map(|p| p.hwnd)) {
        unsafe {
            listen(hwnd, false);
            let _ = DestroyWindow(hwnd);
        }
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let work = crate::shell::primary_screen().work;
    let (ww, wh) = (
        (work.right - work.left) as f32,
        (work.bottom - work.top) as f32,
    );
    let m = (MARGIN * scale).round();
    let pw = (PANEL_W * scale).min(ww * 0.86).round();
    let ph = (PANEL_H * scale).min(wh * 0.84).round();
    let size = ((pw + 2.0 * m) as u32, (ph + 2.0 * m) as u32);
    // Centred, a little above the middle, as Spotlight sits.
    let origin = POINT {
        x: work.left + ((ww - size.0 as f32) / 2.0).round() as i32,
        y: work.top + ((wh - size.1 as f32) * 0.42).round().max(0.0) as i32,
    };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniApps"),
            w!("Apps"),
            WS_POPUP,
            origin.x,
            origin.y,
            size.0 as i32,
            size.1 as i32,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    };
    let Ok(hwnd) = hwnd else { return };
    let front = unsafe { GetForegroundWindow() };
    let apps = catalog()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .apps
        .clone();
    let uses = crate::search::index()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .uses
        .clone();
    let mut pad = Pad {
        hwnd,
        scale,
        origin,
        size,
        surface: Surface::new(size.0, size.1),
        apps,
        uses,
        field: Field::default(),
        category: None,
        view: saved_view(),
        categories: Vec::new(),
        cells: Vec::new(),
        content_h: 0.0,
        divider: None,
        scroll: 0.0,
        tags_scroll: 0.0,
        selected: None,
        pointed: false,
        tracking: false,
        press: None,
        last_mouse: (-1, -1),
        opened: Instant::now(),
        closing: None,
        menu_open: false,
        focus_tries: 0,
        labels: HashMap::new(),
        previous: (!front.is_invalid() && front != hwnd).then_some(front),
        glass: crate::glass::Glass::new(crate::glass::PANEL),
        behind: None,
    };
    // Before the panel shows.
    if crate::lens::on() {
        let panel = windows::Win32::Foundation::RECT {
            left: origin.x + m as i32,
            top: origin.y + m as i32,
            right: origin.x + (m + pw) as i32,
            bottom: origin.y + (m + ph) as i32,
        };
        let flat = crate::lens::over_app(panel);
        pad.glass.set_flat(flat);
        pad.behind = if flat {
            None
        } else {
            crate::lens::behind(crate::lens::widened(panel), crate::lens::PANEL)
        };
    }
    pad.refilter();
    PAD.with_borrow_mut(|p| *p = Some(pad));
    listen(hwnd, true);
    gather(icon_size());
    crate::win::raise(hwnd, SWP_SHOWWINDOW);
    with(|p| p.glass.restack(hwnd));
    crate::win::start_timer(hwnd, FRAME_TIMER, FRAME_MS);
    crate::win::start_timer(hwnd, CARET_TIMER, 530);
    // Typing goes to the search field.
    crate::running::activate(hwnd);
    if unsafe { GetForegroundWindow() } != hwnd {
        with(|p| p.focus_tries = FOCUS_TRIES);
        crate::win::start_timer(hwnd, FOCUS_TIMER, 40);
    }
}

/// Fades Apps out, starting the app `target` names if given.
fn close(target: Option<String>) {
    let started = with(|p| {
        if p.closing.is_some() {
            return false;
        }
        p.closing = Some((Instant::now(), p.opacity()));
        p.press = None;
        crate::win::start_timer(p.hwnd, FRAME_TIMER, FRAME_MS);
        true
    });
    if started != Some(true) {
        return;
    }
    match target {
        Some(target) => {
            crate::search::used(&target);
            launch(&target);
        }
        None => {
            if let Some(window) = with(|p| p.previous.take()).flatten() {
                unsafe {
                    let _ = SetForegroundWindow(window);
                }
            }
        }
    }
}

fn launch(target: &str) {
    crate::apps::App {
        name: String::new(),
        aumid: None,
        exe: None,
        exe_names: Vec::new(),
        target: crate::apps::Target::Parsing(target.to_owned()),
        kind: crate::apps::Kind::App,
        members: Vec::new(),
    }
    .launch();
}

/// Takes the window away once it has faded out.
fn finish() {
    let Some(pad) = PAD.with_borrow_mut(|p| p.take()) else {
        return;
    };
    unsafe {
        let _ = ShowWindow(pad.hwnd, SW_HIDE);
        listen(pad.hwnd, false);
        let _ = DestroyWindow(pad.hwnd);
    }
}

/// Fast at first and gentle at the end.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

const MENU_GRID: usize = 1;
const MENU_LIST: usize = 2;

impl Pad {
    fn px(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    fn margin(&self) -> f32 {
        self.px(MARGIN)
    }

    /// The panel's width and height.
    fn panel(&self) -> (f32, f32) {
        let m = self.margin();
        (self.size.0 as f32 - 2.0 * m, self.size.1 as f32 - 2.0 * m)
    }

    /// The scrolling part, in the window's pixels: left, top, width, height.
    fn content(&self) -> [f32; 4] {
        let m = self.margin();
        let (pw, ph) = self.panel();
        let top = m + self.px(FIELD_H) + self.px(TAGS_H);
        [
            m + self.px(SIDE),
            top,
            pw - 2.0 * self.px(SIDE),
            (m + ph - self.px(BOTTOM) - top).max(1.0),
        ]
    }

    fn max_scroll(&self) -> f32 {
        (self.content_h - self.content()[3]).max(0.0)
    }

    fn opacity(&self) -> f32 {
        match self.closing {
            Some((at, from)) => from * (1.0 - at.elapsed().as_secs_f32() * 1000.0 / CLOSE_MS),
            None => ease(self.opened.elapsed().as_secs_f32() * 1000.0 / OPEN_MS),
        }
        .clamp(0.0, 1.0)
    }

    /// One frame of fading in or out. Returns true when there's nothing left to do.
    fn step(&mut self) -> bool {
        let fading = self.closing.is_some()
            || self.opened.elapsed().as_secs_f32() * 1000.0 < OPEN_MS + FRAME_MS as f32;
        // The last frame too, in case the timer came late: the panel and its glass together.
        let opacity = self.opacity();
        if let Some(surface) = &self.surface {
            surface.fade(self.hwnd, self.origin, (opacity * 255.0) as u8);
        }
        self.glass.fade(opacity);
        !fading
    }

    /// Lists the apps again for the search, category and view, from the top.
    fn refilter(&mut self) {
        let mut present: Vec<Category> = Category::ALL
            .into_iter()
            .filter(|&c| self.apps.iter().any(|a| a.category == c))
            .collect();
        if present.is_empty() {
            present.push(Category::Other);
        }
        self.categories = present;
        if self.category.is_some_and(|c| !self.categories.contains(&c)) {
            self.category = None;
        }
        self.relayout();
        self.scroll = 0.0;
        self.selected = self.searched();
        self.pointed = false;
        self.draw();
    }

    /// What's marked when neither the pointer nor the keys marked anything: the best match
    /// while searching, so Return starts it.
    fn searched(&self) -> Option<usize> {
        (!self.field.is_empty() && !self.cells.is_empty()).then_some(0)
    }

    /// The pointer moved off the app it marked, or out of the window: the app lets go, and
    /// so does a press it was dragged away from.
    fn unpoint(&mut self, left: bool) {
        let mut changed = false;
        if self.pointed {
            self.pointed = false;
            self.selected = self.searched();
            changed = true;
        }
        if left && self.press.take().is_some() {
            changed = true;
        }
        if changed {
            self.draw();
        }
    }

    fn relayout(&mut self) {
        let shown = filter(&self.apps, &self.field.query, self.category);
        // The ones used most only head the whole list, as it opens.
        let suggested = if self.field.is_empty() && self.category.is_none() {
            most_used(&self.apps, &self.uses)
        } else {
            Vec::new()
        };
        let width = self.content()[2];
        let (cells, height, divider) = lay_out(self.view, width, self.scale, &suggested, &shown);
        self.cells = cells;
        self.content_h = height;
        self.divider = divider;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// The apps arrived, or more of their icons did.
    fn take_catalog(&mut self) {
        let apps = catalog()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .apps
            .clone();
        let had = self.apps.len();
        let marked = self
            .selected
            .and_then(|i| self.cells.get(i))
            .map(|c| self.apps[c.app].target.clone());
        self.apps = apps;
        if had != self.apps.len() {
            let scroll = self.scroll;
            self.refilter();
            self.scroll = scroll.clamp(0.0, self.max_scroll());
            self.selected = marked
                .and_then(|t| self.cells.iter().position(|c| self.apps[c.app].target == t))
                .or(self.selected);
        }
        self.draw();
    }

    /// Scrolls so the marked app is in view.
    fn reveal(&mut self) {
        let Some(cell) = self.selected.and_then(|i| self.cells.get(i)).copied() else {
            return;
        };
        let view = self.content()[3];
        let pad = self.px(6.0);
        if cell.y - pad < self.scroll {
            self.scroll = (cell.y - pad).max(0.0);
        } else if cell.y + cell.h + pad > self.scroll + view {
            self.scroll = (cell.y + cell.h + pad - view).min(self.max_scroll());
        }
    }

    fn move_selection(&mut self, key: u16) {
        if self.cells.is_empty() {
            return;
        }
        self.selected = Some(match self.selected {
            None => 0,
            Some(at) => step(&self.cells, at, key),
        });
        self.pointed = false;
        self.reveal();
        self.draw();
    }

    /// Steps to the next category's tag (All, then each one), or back with `back`.
    fn next_category(&mut self, back: bool) {
        let mut all: Vec<Option<Category>> = vec![None];
        all.extend(self.categories.iter().map(|&c| Some(c)));
        let at = all.iter().position(|&c| c == self.category).unwrap_or(0);
        let n = all.len();
        self.category = all[if back { (at + n - 1) % n } else { (at + 1) % n }];
        self.refilter();
    }

    /// The tags along the top: what each one picks, its left edge before scrolling, and its
    /// width.
    fn tags(&mut self) -> Vec<(Option<Category>, f32, f32, Pixmap)> {
        let size = 13.0 * self.scale;
        let mut tags = Vec::new();
        let mut x = 0.0;
        let names: Vec<(Option<Category>, &'static str)> = std::iter::once((None, "All"))
            .chain(self.categories.iter().map(|&c| (Some(c), c.name())))
            .collect();
        for (category, name) in names {
            let Some((glyphs, used)) = self.text(name, size, 400) else {
                continue;
            };
            let w = used as f32 + self.px(28.0);
            tags.push((category, x, w, glyphs));
            x += w + self.px(8.0);
        }
        tags
    }

    fn tags_width(&mut self) -> f32 {
        self.tags().last().map_or(0.0, |&(_, x, w, _)| x + w)
    }

    /// What's under a point in the window.
    fn hit(&mut self, x: i32, y: i32) -> Press {
        let (fx, fy) = (x as f32, y as f32);
        let m = self.margin();
        let (pw, ph) = self.panel();
        if fx < m || fy < m || fx > m + pw || fy > m + ph {
            return Press::Outside;
        }
        let (mx, my) = self.more_button();
        if (fx - mx).abs() <= self.px(17.0) && (fy - my).abs() <= self.px(17.0) {
            return Press::More;
        }
        let tags_top = m + self.px(FIELD_H);
        if fy >= tags_top && fy < tags_top + self.px(TAGS_H) {
            let left = m + self.px(SIDE) - self.tags_scroll;
            let found = self
                .tags()
                .iter()
                .position(|&(_, tx, tw, _)| fx >= left + tx && fx <= left + tx + tw);
            return found.map_or(Press::Panel, Press::Tag);
        }
        let [cx, cy, cw, ch] = self.content();
        if fx >= cx && fx <= cx + cw && fy >= cy && fy <= cy + ch {
            let (lx, ly) = (fx - cx, fy - cy + self.scroll);
            if let Some(i) = self
                .cells
                .iter()
                .position(|c| lx >= c.x && lx < c.x + c.w && ly >= c.y && ly < c.y + c.h)
            {
                return Press::Cell(i);
            }
        }
        Press::Panel
    }

    /// The middle of the ⋯ button, at the right of the search row.
    fn more_button(&self) -> (f32, f32) {
        let m = self.margin();
        let (pw, _) = self.panel();
        (m + pw - self.px(36.0), m + self.px(FIELD_H) / 2.0)
    }

    fn text(&mut self, text: &str, size: f32, max: u32) -> Option<(Pixmap, u32)> {
        self.labels
            .entry((text.to_owned(), size.to_bits(), max, crate::theme::dark()))
            .or_insert_with(|| text::render(text, &text::Style { size, bold: false }, max))
            .clone()
    }

    fn draw(&mut self) {
        let Some(mut canvas) = self.render() else {
            return;
        };
        let m = self.margin();
        let (pw, ph) = self.panel();
        let bar = crate::glass::Bar {
            left: m,
            top: m,
            width: pw,
            height: ph,
            radius: self.px(RADIUS),
        };
        if let Some(behind) = &self.behind {
            let style = crate::lens::PANEL;
            crate::lens::paint(&mut canvas, behind, self.origin, &bar, style, self.scale);
        }
        if let Some(surface) = &self.surface {
            let opacity = self.opacity();
            surface.present_faded(self.hwnd, &canvas, self.origin, (opacity * 255.0) as u8);
            self.glass
                .sync_panel(self.hwnd, self.origin, self.size, bar);
            self.glass.fade(opacity);
        }
    }

    /// The panel without glass: a soft shadow, a dark gradient and a fine light edge.
    fn draw_panel(&self, canvas: &mut Pixmap, panel: &tiny_skia::Path) {
        let s = self.scale;
        let m = self.margin();
        let (pw, ph) = self.panel();
        let id = Transform::identity();
        let radius = self.px(RADIUS);
        crate::render::shadow(
            canvas,
            m,
            m,
            pw,
            ph,
            radius,
            crate::render::Shadow {
                steps: 12,
                spread: 2.0 * s,
                drop: 8.0 * s,
                alpha: 7,
            },
        );
        let glass = LinearGradient::new(
            Point::from_xy(0.0, m),
            Point::from_xy(0.0, m + ph),
            vec![
                GradientStop::new(
                    0.0,
                    crate::theme::rgba([46, 46, 52, 246], [255, 255, 255, 246]),
                ),
                GradientStop::new(
                    1.0,
                    crate::theme::rgba([30, 30, 35, 246], [242, 242, 244, 246]),
                ),
            ],
            SpreadMode::Pad,
            id,
        );
        if let Some(shader) = glass {
            canvas.fill_shape(
                panel,
                &Paint {
                    shader,
                    ..Paint::default()
                },
            );
        }
        crate::render::edge(canvas, panel, 46);
    }

    /// The whole window, shadow and all.
    fn render(&mut self) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(self.size.0, self.size.1)?;
        let m = self.margin();
        let (pw, ph) = self.panel();
        let id = Transform::identity();
        let mut paint = Paint::default();
        let radius = self.px(RADIUS);

        // A soft shadow, then the panel: dark glass with a fine light edge. Over real glass,
        // which draws all of that, the panel is only kept clickable.
        let panel = rounded_rect(m + 0.5, m + 0.5, pw - 1.0, ph - 1.0, radius)?;
        if self.glass.shows() {
            paint.set_color(Color::from_rgba8(0, 0, 0, 1));
            canvas.fill_shape(&panel, &paint);
        } else {
            self.draw_panel(&mut canvas, &panel);
        }

        self.draw_field(&mut canvas);
        self.draw_tags(&mut canvas);
        if let Some(rule) =
            tiny_skia::Rect::from_xywh(m, m + self.px(FIELD_H) + self.px(TAGS_H), pw, 1.0)
        {
            paint.set_color(crate::theme::ink(22));
            canvas.fill_rect(rule, &paint, id, None);
        }
        self.draw_apps(&mut canvas);
        Some(canvas)
    }

    /// The search row: the glass, what's typed (or "Search Apps"), and the ⋯ button.
    fn draw_field(&mut self, canvas: &mut Pixmap) {
        let s = self.scale;
        let m = self.margin();
        let mut paint = Paint::default();
        let mid = m + self.px(FIELD_H) / 2.0;
        let glass_x = m + self.px(24.0);
        let mut glass = PathBuilder::new();
        glass.push_circle(glass_x + 7.0 * s, mid - 1.5 * s, 7.0 * s);
        glass.move_to(glass_x + 12.0 * s, mid + 3.5 * s);
        glass.line_to(glass_x + 17.0 * s, mid + 8.5 * s);
        if let Some(glass) = glass.finish() {
            paint.set_color(crate::theme::ink(150));
            let stroke = Stroke {
                width: 2.0 * s,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            canvas.stroke_shape(&glass, &paint, &stroke);
        }
        let (pw, _) = self.panel();
        let text_x = m + self.px(56.0);
        let room = (pw - self.px(56.0) - self.px(80.0)).max(10.0) as u32;
        let glyphs = self.text("Search Apps", 20.0 * s, room);
        // The caret goes before the placeholder while empty.
        let place = Place {
            x: text_x,
            mid,
            room: room as f32,
            size: 20.0 * s,
            caret_height: 22.0 * s,
            empty_caret: -4.0 * s,
            faint: 0.4,
            scale: s,
        };
        self.field.draw(canvas, glyphs.as_ref(), &place);
        // ⋯ in a faint circle.
        let (bx, by) = self.more_button();
        let mut circle = PathBuilder::new();
        circle.push_circle(bx, by, 15.0 * s);
        if let Some(circle) = circle.finish() {
            let lit = self.press == Some(Press::More) || self.menu_open;
            paint.set_color(crate::theme::ink(if lit { 50 } else { 24 }));
            canvas.fill_shape(&circle, &paint);
        }
        for dx in [-6.0, 0.0, 6.0] {
            let mut dot = PathBuilder::new();
            dot.push_circle(bx + dx * s, by, 1.7 * s);
            if let Some(dot) = dot.finish() {
                paint.set_color(crate::theme::ink(210));
                canvas.fill_shape(&dot, &paint);
            }
        }
    }

    /// The category tags: pills, the chosen one filled with the accent.
    fn draw_tags(&mut self, canvas: &mut Pixmap) {
        let m = self.margin();
        let (pw, _) = self.panel();
        let strip_w = (pw - 2.0 * self.px(SIDE)).max(1.0);
        let strip_h = self.px(TAGS_H);
        let Some(mut strip) = Pixmap::new(strip_w as u32, strip_h as u32) else {
            return;
        };
        let id = Transform::identity();
        let mut paint = Paint::default();
        let h = self.px(28.0);
        let top = ((strip_h - h) / 2.0 - self.px(2.0)).round();
        let chosen = self.category;
        let pressed = match self.press {
            Some(Press::Tag(i)) => Some(i),
            _ => None,
        };
        for (i, (category, x, w, glyphs)) in self.tags().into_iter().enumerate() {
            let x = x - self.tags_scroll;
            if x + w < 0.0 || x > strip_w {
                continue;
            }
            if let Some(pill) = rounded_rect(x, top, w, h, h / 2.0) {
                let colour = if category == chosen {
                    crate::theme::accent_row(255)
                } else if pressed == Some(i) {
                    crate::theme::ink(50)
                } else {
                    crate::theme::ink(22)
                };
                paint.set_color(colour);
                strip.fill_shape(&pill, &paint);
            }
            let used = (w - self.px(28.0)).max(1.0) as u32;
            if let Some(part) =
                IntRect::from_xywh(0, 0, used, glyphs.height()).and_then(|r| glyphs.clone_rect(r))
            {
                let chosen = category == chosen;
                crate::render::blit_text_on(
                    &mut strip,
                    &part,
                    (x + self.px(14.0)).floor(),
                    top + (h - glyphs.height() as f32) / 2.0,
                    if chosen { 1.0 } else { 0.85 },
                    chosen,
                );
            }
        }
        // Tags past either edge fade out, so the row looks like it scrolls.
        let total = self.tags_width();
        let fade = self.px(40.0);
        let panel = crate::theme::rgba([44, 44, 50, 255], [255, 255, 255, 255]);
        let clear = crate::theme::rgba([44, 44, 50, 0], [255, 255, 255, 0]);
        let edges = [
            (
                total - self.tags_scroll > strip_w + 1.0,
                strip_w - fade,
                clear,
                panel,
            ),
            (self.tags_scroll > 1.0, 0.0, panel, clear),
        ];
        for (show, x, from, to) in edges {
            if !show {
                continue;
            }
            let shader = LinearGradient::new(
                Point::from_xy(x, 0.0),
                Point::from_xy(x + fade, 0.0),
                vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
                SpreadMode::Pad,
                id,
            );
            if let (Some(shader), Some(rect)) =
                (shader, tiny_skia::Rect::from_xywh(x, 0.0, fade, strip_h))
            {
                let paint = Paint {
                    shader,
                    blend_mode: tiny_skia::BlendMode::SourceAtop,
                    ..Paint::default()
                };
                strip.fill_rect(rect, &paint, id, None);
            }
        }
        canvas.draw_pixmap(
            (m + self.px(SIDE)) as i32,
            (m + self.px(FIELD_H)) as i32,
            strip.as_ref(),
            &PixmapPaint::default(),
            id,
            None,
        );
    }

    /// The apps, in a grid or a list, scrolled, with a thin bar showing where.
    fn draw_apps(&mut self, canvas: &mut Pixmap) {
        let s = self.scale;
        let [cx, cy, cw, ch] = self.content();
        let Some(mut view) = Pixmap::new(cw.max(1.0) as u32, ch.max(1.0) as u32) else {
            return;
        };
        let id = Transform::identity();
        let mut paint = Paint::default();
        let scroll = self.scroll;
        if let Some(y) = self.divider {
            if let Some(rule) = tiny_skia::Rect::from_xywh(
                self.px(8.0),
                (y - scroll).round(),
                cw - self.px(16.0),
                1.0,
            ) {
                paint.set_color(crate::theme::ink(26));
                view.fill_rect(rule, &paint, id, None);
            }
        }
        let cells = self.cells.clone();
        for (i, cell) in cells.iter().enumerate() {
            let y = cell.y - scroll;
            if y + cell.h < 0.0 || y > ch {
                continue;
            }
            let app = self.apps[cell.app].clone();
            let marked = self.selected == Some(i);
            let pressed = self.press == Some(Press::Cell(i));
            match self.view {
                View::Grid => {
                    if marked {
                        if let Some(mark) = rounded_rect(
                            cell.x + 6.0 * s,
                            y + 2.0 * s,
                            cell.w - 12.0 * s,
                            cell.h - 4.0 * s,
                            14.0 * s,
                        ) {
                            paint.set_color(crate::theme::ink(30));
                            view.fill_shape(&mark, &paint);
                        }
                    }
                    let icon = self.px(GRID_ICON);
                    let ix = (cell.x + (cell.w - icon) / 2.0).round();
                    let iy = (y + 12.0 * s).round();
                    draw_icon(&mut view, app.icon.as_deref(), ix, iy, icon, pressed, s);
                    let max = (cell.w - 14.0 * s).max(10.0) as u32;
                    if let Some((glyphs, used)) = self.text(&app.name, 12.0 * s, max) {
                        let used = used.max(1);
                        let lx = (cell.x + cell.w / 2.0 - used as f32 / 2.0).round();
                        let ly = (iy + icon + 7.0 * s).round();
                        if let Some(part) = IntRect::from_xywh(0, 0, used, glyphs.height())
                            .and_then(|r| glyphs.clone_rect(r))
                        {
                            let opacity = if pressed { 0.6 } else { 0.92 };
                            crate::render::blit_text(&mut view, &part, lx, ly, opacity);
                        }
                    }
                }
                View::List => {
                    if marked {
                        if let Some(mark) = rounded_rect(cell.x, y, cell.w, cell.h, 10.0 * s) {
                            paint.set_color(crate::theme::accent_row(255));
                            view.fill_shape(&mark, &paint);
                        }
                    }
                    let icon = self.px(LIST_ICON);
                    let ix = cell.x + self.px(10.0);
                    let iy = (y + (cell.h - icon) / 2.0).round();
                    draw_icon(&mut view, app.icon.as_deref(), ix, iy, icon, pressed, s);
                    let nx = ix + icon + self.px(12.0);
                    let max = (cell.w - (nx - cell.x) - self.px(12.0)).max(10.0) as u32;
                    if let Some((glyphs, used)) = self.text(&app.name, 14.0 * s, max) {
                        if let Some(part) = IntRect::from_xywh(0, 0, used.max(1), glyphs.height())
                            .and_then(|r| glyphs.clone_rect(r))
                        {
                            crate::render::blit_text_on(
                                &mut view,
                                &part,
                                nx.floor(),
                                y + (cell.h - glyphs.height() as f32) / 2.0,
                                if pressed { 0.6 } else { 1.0 },
                                marked,
                            );
                        }
                    }
                }
            }
        }

        if self.cells.is_empty() {
            let message = if self.apps.is_empty() {
                "Finding apps…"
            } else {
                "No Results"
            };
            if let Some((glyphs, used)) = self.text(message, 18.0 * s, cw as u32) {
                if let Some(part) = IntRect::from_xywh(0, 0, used.max(1), glyphs.height())
                    .and_then(|r| glyphs.clone_rect(r))
                {
                    let x = ((cw - used as f32) / 2.0).floor();
                    crate::render::blit_text(&mut view, &part, x, (ch * 0.4).floor(), 0.5);
                }
            }
        }

        // The scroll bar, when there's more than fits.
        let max = self.max_scroll();
        if max > 0.0 {
            let thumb_h = (ch * ch / self.content_h).max(30.0 * s);
            let thumb_y = (ch - thumb_h) * (scroll / max);
            if let Some(thumb) = rounded_rect(cw - 5.0 * s, thumb_y, 4.0 * s, thumb_h, 2.0 * s) {
                paint.set_color(crate::theme::ink(60));
                view.fill_shape(&thumb, &paint);
            }
        }

        canvas.draw_pixmap(
            cx as i32,
            cy as i32,
            view.as_ref(),
            &PixmapPaint::default(),
            id,
            None,
        );
    }

    /// The app to start for Return: the marked one, or the best match while searching.
    fn chosen(&self) -> Option<String> {
        let i = self
            .selected
            .or_else(|| (!self.field.is_empty()).then_some(0))?;
        Some(self.apps[self.cells.get(i)?.app].target.clone())
    }

    /// The wheel or a touchpad turned over the point (x, y).
    fn wheel(&mut self, delta: i32, y: i32) {
        let m = self.margin();
        let tags_top = m + self.px(FIELD_H);
        let on_tags = (y as f32) >= tags_top && (y as f32) < tags_top + self.px(TAGS_H);
        let amount = delta as f32 / 120.0 * self.px(72.0);
        if on_tags {
            let room = self.panel().0 - 2.0 * self.px(SIDE);
            let most = (self.tags_width() - room).max(0.0);
            self.tags_scroll = (self.tags_scroll - amount).clamp(0.0, most);
        } else {
            self.scroll = (self.scroll - amount).clamp(0.0, self.max_scroll());
        }
        self.draw();
    }
}

/// An app's icon `side` big at (x, y), or a faint tile while it's still loading.
fn draw_icon(
    canvas: &mut Pixmap,
    icon: Option<&Pixmap>,
    x: f32,
    y: f32,
    side: f32,
    pressed: bool,
    s: f32,
) {
    match icon {
        Some(icon) => {
            let opacity = if pressed { 0.55 } else { 1.0 };
            crate::render::draw_scaled(canvas, icon, x, y, side, opacity);
        }
        None => {
            if let Some(tile) = rounded_rect(
                x + 3.0 * s,
                y + 3.0 * s,
                side - 6.0 * s,
                side - 6.0 * s,
                side * 0.22,
            ) {
                let mut paint = Paint::default();
                paint.set_color(crate::theme::ink(24));
                canvas.fill_shape(&tile, &paint);
            }
        }
    }
}

/// The Start button's icon for the Dock: Apps' tile holding four blue squares, the sign of
/// Start on Windows.
pub fn start_icon(size: u32) -> Option<Pixmap> {
    let (mut canvas, inset, side) = icon_tile(size)?;
    let gap = side * 0.035;
    let margin = side * 0.23;
    let square = (side - 2.0 * margin - gap) / 2.0;
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(10, 132, 255, 255));
    for i in 0..4 {
        let x = inset + margin + (i % 2) as f32 * (square + gap);
        let y = inset + margin + (i / 2) as f32 * (square + gap);
        if let Some(shape) = rounded_rect(x, y, square, square, square * 0.08) {
            canvas.fill_shape(&shape, &paint);
        }
    }
    Some(canvas)
}

/// The blank tile of the Dock's own icons, `size` pixels square, and where it sits in it.
fn icon_tile(size: u32) -> Option<(Pixmap, f32, f32)> {
    let mut canvas = Pixmap::new(size, size)?;
    let n = size as f32;
    let inset = n * 0.07;
    let side = n - 2.0 * inset;
    let id = Transform::identity();
    let tile = rounded_rect(inset, inset, side, side, side * 0.225)?;
    let shader = LinearGradient::new(
        Point::from_xy(0.0, inset),
        Point::from_xy(0.0, inset + side),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(70, 72, 84, 255)),
            GradientStop::new(
                1.0,
                crate::theme::rgba([30, 31, 38, 255], [242, 242, 244, 255]),
            ),
        ],
        SpreadMode::Pad,
        id,
    )?;
    canvas.fill_shape(
        &tile,
        &Paint {
            shader,
            ..Paint::default()
        },
    );
    Some((canvas, inset, side))
}

/// Apps' own icon for the Dock, `size` pixels square: a dark tile holding a grid of coloured
/// squares, for the apps.
pub fn dock_icon(size: u32) -> Option<Pixmap> {
    let (mut canvas, inset, side) = icon_tile(size)?;
    const COLOURS: [(u8, u8, u8); 9] = [
        (255, 95, 87),
        (255, 159, 10),
        (255, 214, 10),
        (48, 209, 88),
        (100, 210, 255),
        (10, 132, 255),
        (94, 92, 230),
        (191, 90, 242),
        (255, 55, 95),
    ];
    let gap = side * 0.07;
    let margin = side * 0.2;
    let square = (side - 2.0 * margin - 2.0 * gap) / 3.0;
    let mut paint = Paint::default();
    for (i, &(r, g, b)) in COLOURS.iter().enumerate() {
        let (col, row) = ((i % 3) as f32, (i / 3) as f32);
        let x = inset + margin + col * (square + gap);
        let y = inset + margin + row * (square + gap);
        if let Some(shape) = rounded_rect(x, y, square, square, square * 0.28) {
            paint.set_color(Color::from_rgba8(r, g, b, 255));
            canvas.fill_shape(&shape, &paint);
        }
    }
    Some(canvas)
}

use crate::win::{WM_MOUSELEAVE, point};

/// Shows the ⋯ menu under its button and takes on the view chosen.
fn more_menu(hwnd: HWND) {
    let Some((view, at)) = with(|p| {
        p.menu_open = true;
        p.press = None;
        p.draw();
        let (bx, by) = p.more_button();
        let at = POINT {
            x: p.origin.x + bx as i32,
            y: p.origin.y + (by + p.px(18.0)) as i32,
        };
        (p.view, at)
    }) else {
        return;
    };
    let mut menu = crate::menu::Menu::new();
    menu.add(MENU_GRID, "Grid").checked(view == View::Grid);
    menu.add(MENU_LIST, "List").checked(view == View::List);
    // Runs its own message loop: nothing may be borrowed.
    let choice = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point: at,
            align: crate::menu::Align::Centre,
            edge: crate::menu::Edge::Top,
        },
    );
    with(|p| {
        p.menu_open = false;
        let chosen = match choice {
            MENU_GRID => Some(View::Grid),
            MENU_LIST => Some(View::List),
            _ => None,
        };
        if let Some(chosen) = chosen.filter(|&v| v != p.view) {
            p.view = chosen;
            save_view(chosen);
            p.relayout();
            p.scroll = 0.0;
            p.selected = p.searched();
            p.pointed = false;
        }
        p.draw();
    });
    // The menu may have left the front elsewhere (a click on another app closed it).
    if unsafe { GetForegroundWindow() } != hwnd {
        close(None);
    }
}

const APP_OPEN: usize = 1;
const APP_ADMIN: usize = 2;
const APP_KEEP: usize = 3;
const APP_SHOW_FILE: usize = 4;
const APP_UNINSTALL: usize = 5;

/// A right-click on cell `index`: marks its app and offers what can be done with it.
fn app_menu(hwnd: HWND, index: usize) {
    let Some((name, target)) = with(|p| {
        let listed = &p.apps[p.cells.get(index)?.app];
        let found = (listed.name.clone(), listed.target.clone());
        p.menu_open = true;
        p.press = None;
        p.selected = Some(index);
        p.pointed = true;
        p.draw();
        Some(found)
    })
    .flatten() else {
        return;
    };
    let app = crate::apps::App::from_start(&name, &target);
    let file = app.exe.clone();
    let (app, docked) = crate::app_in_dock(&app);
    let mut menu = crate::menu::Menu::new();
    menu.add(APP_OPEN, "Open");
    // Store apps can't run as administrator, and have no file to show.
    if file.is_some() {
        menu.add(APP_ADMIN, "Run as administrator");
    }
    menu.separator();
    menu.add(APP_KEEP, "Keep in Dock").checked(docked);
    menu.add(APP_SHOW_FILE, "Show in File Explorer")
        .enabled(file.is_some());
    menu.separator();
    menu.add(APP_UNINSTALL, "Uninstall…");
    // Runs its own message loop: nothing may be borrowed.
    let choice = crate::menu::show(
        hwnd,
        &menu,
        crate::menu::Anchor {
            point: crate::win::cursor(),
            align: crate::menu::Align::Left,
            edge: crate::menu::Edge::Top,
        },
    );
    // The pointer may have moved off the app while the menu was open.
    let (x, y) = crate::win::cursor_in(hwnd);
    with(|p| {
        p.menu_open = false;
        if p.hit(x, y) != Press::Cell(index) {
            p.unpoint(true);
        }
    });
    // Goes away without giving the front back, as something else is about to take it.
    let leave = || {
        with(|p| p.previous = None);
        close(None);
    };
    match choice {
        APP_OPEN => close(Some(target)),
        APP_ADMIN => {
            leave();
            crate::search::used(&target);
            crate::spotlight::run_as_admin(&target);
        }
        APP_KEEP => crate::keep_from_apps(&app, !docked),
        APP_SHOW_FILE => {
            leave();
            if let Some(file) = file {
                crate::shell::show_in_explorer(&file);
            }
        }
        // Windows' own list, which asks first and knows how each app is uninstalled.
        APP_UNINSTALL => {
            leave();
            crate::shell::open_path("ms-settings:appsfeatures");
        }
        // The menu may have left the front elsewhere (a click on another app closed it).
        _ => {
            if unsafe { GetForegroundWindow() } != hwnd {
                close(None);
            }
        }
    }
}

unsafe extern "system" fn apps_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ACTIVATE => {
            // Another app came forward, or a click landed elsewhere: get out of the way.
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && with(|p| !p.menu_open).unwrap_or(false)
            {
                with(|p| p.previous = None);
                close(None);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FRAME_TIMER => {
            let done = with(|p| p.step()).unwrap_or(true);
            let gone = with(|p| p.closing.is_some() && p.opacity() <= 0.0).unwrap_or(false);
            if gone {
                finish();
            } else if done {
                crate::win::stop_timer(hwnd, FRAME_TIMER);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FOCUS_TIMER => {
            crate::running::activate(hwnd);
            let got = unsafe { GetForegroundWindow() } == hwnd;
            let tries = with(|p| {
                p.focus_tries = p.focus_tries.saturating_sub(1);
                p.focus_tries
            })
            .unwrap_or(0);
            if got || tries == 0 {
                crate::win::stop_timer(hwnd, FOCUS_TIMER);
            }
            // Without the keyboard Apps can't be typed in, and no click elsewhere would put
            // it away.
            if !got && tries == 0 {
                close(None);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CARET_TIMER => {
            with(|p| {
                p.field.caret_on = !p.field.caret_on;
                if p.closing.is_none() {
                    p.draw();
                }
            });
            LRESULT(0)
        }
        WM_GATHERED => {
            with(|p| {
                if p.closing.is_none() {
                    p.take_catalog();
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            match key {
                k if k == VK_ESCAPE.0 => {
                    // Esc clears the search first, then puts Apps away.
                    let cleared = with(|p| {
                        let cleared = p.field.clear();
                        if cleared {
                            p.refilter();
                        }
                        cleared
                    });
                    if cleared == Some(false) {
                        close(None);
                    }
                }
                k if k == VK_RETURN.0 => {
                    if let Some(target) = with(|p| p.chosen()).flatten() {
                        close(Some(target));
                    }
                }
                k if k == VK_TAB.0 => {
                    let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    with(|p| p.next_category(back));
                }
                k if [VK_LEFT.0, VK_RIGHT.0, VK_UP.0, VK_DOWN.0].contains(&k) => {
                    with(|p| p.move_selection(k));
                }
                _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let unit = wparam.0 as u16;
            // Read before borrowing: the clipboard is Windows' to hand over.
            let pasted = (unit == crate::field::PASTE)
                .then(|| crate::field::clipboard_text(hwnd))
                .flatten();
            with(|p| match p.field.char(unit, pasted) {
                Change::Text => p.refilter(),
                Change::Look => p.draw(),
                Change::None => {}
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam);
            with(|p| {
                if p.closing.is_some() || p.last_mouse == (x, y) {
                    return;
                }
                p.last_mouse = (x, y);
                if !std::mem::replace(&mut p.tracking, true) {
                    crate::win::track_leave(hwnd);
                }
                // The pointer marks the app under it, as on macOS, and lets go of it when it
                // moves off.
                if let Press::Cell(i) = p.hit(x, y) {
                    if p.selected != Some(i) || !p.pointed {
                        p.selected = Some(i);
                        p.pointed = true;
                        p.draw();
                    }
                } else {
                    p.unpoint(false);
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|p| {
                p.tracking = false;
                // A menu over Apps takes the pointer, but the app it's for stays marked.
                if !p.menu_open {
                    p.last_mouse = (-1, -1);
                    p.unpoint(true);
                }
            });
            LRESULT(0)
        }
        // A hand over an app, a tag and the ⋯ button, the text pointer over the search field.
        WM_SETCURSOR if crate::win::over_inside(lparam) => {
            let (x, y) = crate::win::cursor_in(hwnd);
            let shape = with(|p| match p.hit(x, y) {
                Press::Cell(_) | Press::Tag(_) | Press::More => IDC_HAND,
                Press::Panel if (y as f32) < p.margin() + p.px(FIELD_H) => IDC_IBEAM,
                Press::Panel | Press::Outside => IDC_ARROW,
            });
            crate::win::show_pointer(shape.unwrap_or(IDC_ARROW))
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point(lparam);
            with(|p| {
                if p.closing.is_none() {
                    p.press = Some(p.hit(x, y));
                    p.draw();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lparam);
            enum Then {
                Nothing,
                Launch(String),
                Menu,
                Close,
            }
            let then = with(|p| {
                let Some(press) = p.press.take() else {
                    return Then::Nothing;
                };
                let then = match (press, p.hit(x, y)) {
                    (Press::Cell(a), Press::Cell(b)) if a == b => {
                        Then::Launch(p.apps[p.cells[a].app].target.clone())
                    }
                    (Press::Tag(a), Press::Tag(b)) if a == b => {
                        let tags = p.tags();
                        if let Some(&(category, ..)) = tags.get(a) {
                            p.category = category;
                            p.refilter();
                        }
                        Then::Nothing
                    }
                    (Press::More, Press::More) => Then::Menu,
                    (Press::Outside, Press::Outside) => Then::Close,
                    _ => Then::Nothing,
                };
                p.draw();
                then
            })
            .unwrap_or(Then::Nothing);
            match then {
                Then::Launch(target) => close(Some(target)),
                Then::Menu => more_menu(hwnd),
                Then::Close => close(None),
                Then::Nothing => {}
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x, y) = point(lparam);
            let hit = with(|p| p.closing.is_none().then(|| p.hit(x, y))).flatten();
            if let Some(Press::Cell(index)) = hit {
                app_menu(hwnd, index);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            // The wheel's position comes in screen pixels.
            let (_, sy) = point(lparam);
            with(|p| {
                if p.closing.is_none() {
                    let y = sy - p.origin.y;
                    p.wheel(delta, y);
                }
            });
            LRESULT(0)
        }
        // Alt+F4 puts Apps away, as Esc does.
        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE => {
            close(None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    crate::win::register(crate::win::class(w!("LimaniApps"), apps_proc));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(names: &[&str]) -> Vec<Listed> {
        names
            .iter()
            .map(|n| Listed {
                name: n.to_string(),
                target: format!("shell:AppsFolder\\{n}"),
                category: category_of(n),
                icon: None,
            })
            .collect()
    }

    fn names(apps: &[Listed], shown: &[usize]) -> Vec<String> {
        shown.iter().map(|&i| apps[i].name.clone()).collect()
    }

    #[test]
    fn apps_are_listed_a_to_z_whatever_their_case() {
        let mut apps = listed(&["paint", "Calculator", "Brave", "zoom", "Adobe"]);
        sort_by_name(&mut apps);
        assert_eq!(
            names(&apps, &[0, 1, 2, 3, 4]),
            ["Adobe", "Brave", "Calculator", "paint", "zoom"]
        );
    }

    #[test]
    fn searching_puts_names_that_start_with_the_text_first() {
        let apps = listed(&["Adobe Photoshop", "Notepad", "Photos", "Snipping Tool"]);
        assert_eq!(
            names(&apps, &filter(&apps, "pho", None)),
            ["Photos", "Adobe Photoshop"]
        );
        assert_eq!(filter(&apps, "", None).len(), 4);
        assert!(filter(&apps, "xyz", None).is_empty());
        assert_eq!(names(&apps, &filter(&apps, "tep", None)), ["Notepad"]);
    }

    #[test]
    fn searching_forgives_what_spotlight_does() {
        let apps = listed(&["Google Chrome", "Notepad", "Visual Studio Code"]);
        for (query, found) in [
            ("chrme", "Google Chrome"),
            ("vsc", "Visual Studio Code"),
            ("code visual", "Visual Studio Code"),
        ] {
            assert_eq!(names(&apps, &filter(&apps, query, None)), [found]);
        }
        // After the names that have the text itself.
        let apps = listed(&["Note Every Word", "Renew"]);
        assert_eq!(
            names(&apps, &filter(&apps, "new", None)),
            ["Renew", "Note Every Word"]
        );
    }

    #[test]
    fn apps_are_sorted_into_categories_by_their_names() {
        let cases = [
            ("Steam", Category::Games),
            ("VALORANT", Category::Games),
            ("Visual Studio Code", Category::Developer),
            ("Discord", Category::Social),
            ("Spotify", Category::Entertainment),
            ("Adobe Photoshop 2025", Category::Creativity),
            ("Word", Category::Productivity),
            ("Brave", Category::Reading),
            ("Task Manager", Category::Utilities),
            ("Barcode Studio", Category::Other),
            ("Some App", Category::Other),
        ];
        for (name, category) in cases {
            assert_eq!(category_of(name), category, "{name}");
        }
    }

    #[test]
    fn a_category_shows_only_its_apps() {
        let apps = listed(&["Discord", "Steam", "Telegram", "Word"]);
        assert_eq!(
            names(&apps, &filter(&apps, "", Some(Category::Social))),
            ["Discord", "Telegram"]
        );
        assert_eq!(
            names(&apps, &filter(&apps, "te", Some(Category::Social))),
            ["Telegram"]
        );
    }

    #[test]
    fn the_apps_used_most_come_first() {
        let apps = listed(&["Brave", "Discord", "Steam", "Word"]);
        let uses: HashMap<String, u32> = [
            (apps[2].target.clone(), 9),
            (apps[0].target.clone(), 4),
            (apps[3].target.clone(), 0),
            ("shell:AppsFolder\\Gone".to_owned(), 50),
        ]
        .into_iter()
        .collect();
        assert_eq!(names(&apps, &most_used(&apps, &uses)), ["Steam", "Brave"]);
    }

    #[test]
    fn the_grid_scrolls_down_below_the_ones_used_most() {
        let shown: Vec<usize> = (0..30).collect();
        let (cells, height, divider) = lay_out(View::Grid, 928.0, 1.0, &[3, 4], &shown);
        assert_eq!(cells.len(), 32);
        // 928 px fits eight columns; the used ones have a row and a line of their own.
        let divider = divider.expect("a line under the used ones");
        assert!(cells[..2].iter().all(|c| c.y + c.h <= divider));
        assert!(cells[2..].iter().all(|c| c.y > divider));
        assert_eq!(cells[2].x, 0.0);
        assert!((cells[9].x - cells[2].x - 7.0 * 116.0).abs() < 0.01);
        assert!(cells[10].y > cells[9].y, "the ninth wraps to a new row");
        assert!(height >= cells.last().map_or(0.0, |c| c.y + c.h));
        // The list is one app per row and has no row of used ones.
        let (cells, _, divider) = lay_out(View::List, 600.0, 1.0, &[3], &shown);
        assert_eq!(cells.len(), 30);
        assert!(divider.is_none());
        assert!(cells.windows(2).all(|w| w[1].y > w[0].y && w[1].x == 0.0));
    }

    #[test]
    fn arrows_move_across_and_between_rows() {
        let shown: Vec<usize> = (0..20).collect();
        let (cells, ..) = lay_out(View::Grid, 928.0, 1.0, &[], &shown);
        assert_eq!(step(&cells, 0, VK_RIGHT.0), 1);
        assert_eq!(step(&cells, 0, VK_LEFT.0), 0);
        assert_eq!(step(&cells, 1, VK_DOWN.0), 9);
        assert_eq!(step(&cells, 9, VK_UP.0), 1);
        assert_eq!(step(&cells, 0, VK_UP.0), 0);
        // From the last full row down to the shorter one, to the nearest app in it.
        assert_eq!(step(&cells, 15, VK_DOWN.0), 19);
        assert_eq!(step(&cells, 19, VK_DOWN.0), 19);
    }

    /// Renders Apps with made-up apps, in both views and searching, to apps-view.png.
    #[test]
    #[ignore]
    fn preview_apps_view() {
        let names = [
            "Brave",
            "Calculator",
            "Discord",
            "File Explorer",
            "GIMP",
            "Microsoft Edge",
            "Notepad",
            "OBS Studio",
            "Paint",
            "Photos",
            "PowerShell",
            "Settings",
            "Spotify",
            "Steam",
            "Task Manager",
            "Telegram",
            "Terminal",
            "VALORANT",
            "Visual Studio Code",
            "VLC media player",
            "Word",
            "Excel",
            "Snipping Tool",
            "Weather",
            "Xbox",
            "Zoom",
            "7-Zip File Manager",
            "Blender",
            "Call of Duty",
            "Clock",
            "Copilot",
            "Obsidian",
        ];
        let mut apps = listed(&names);
        sort_by_name(&mut apps);
        for (i, app) in apps.iter_mut().enumerate() {
            if i % 5 != 4 {
                app.icon = dock_icon(64).map(Arc::new);
            }
        }
        let uses: HashMap<String, u32> = [("Steam", 9), ("Brave", 7), ("Discord", 5)]
            .iter()
            .map(|&(n, c)| (format!("shell:AppsFolder\\{n}"), c))
            .collect();
        let pad = |view, query: &str, category| {
            let mut p = Pad {
                behind: None,
                hwnd: HWND::default(),
                scale: 1.0,
                origin: POINT::default(),
                size: (1056, 756),
                surface: None,
                apps: apps.clone(),
                uses: uses.clone(),
                field: Field::with(query),
                category,
                view,
                categories: Vec::new(),
                cells: Vec::new(),
                content_h: 0.0,
                divider: None,
                scroll: 0.0,
                tags_scroll: 0.0,
                selected: None,
                pointed: false,
                tracking: false,
                press: None,
                last_mouse: (0, 0),
                opened: Instant::now(),
                closing: None,
                menu_open: false,
                focus_tries: 0,
                labels: HashMap::new(),
                previous: None,
                glass: crate::glass::Glass::new(crate::glass::PANEL),
            };
            p.refilter();
            if p.selected.is_none() {
                p.selected = Some(4);
            }
            p.render().expect("render")
        };
        let shots = [
            pad(View::Grid, "", None),
            pad(View::List, "", None),
            pad(View::Grid, "s", Some(Category::Games)),
        ];
        let mut sheet = Pixmap::new(1056, 756 * 3).unwrap();
        sheet.fill(Color::from_rgba8(70, 90, 120, 255));
        for (i, shot) in shots.iter().enumerate() {
            sheet.draw_pixmap(
                0,
                756 * i as i32,
                shot.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        sheet.save_png("apps-view.png").unwrap();
    }

    #[test]
    fn the_dock_icon_is_drawn_at_any_size() {
        for size in [32, 48, 96, 144] {
            let icon = dock_icon(size).expect("icon");
            assert_eq!((icon.width(), icon.height()), (size, size));
            assert_eq!(icon.pixel(size / 2, size / 2).expect("pixel").alpha(), 255);
            assert_eq!(icon.pixel(0, 0).expect("pixel").alpha(), 0);
        }
    }
}
