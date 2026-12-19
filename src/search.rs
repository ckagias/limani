//! What Spotlight finds: the apps of the Start menu (every app in Windows' Apps folder), pages
//! of Windows Settings, and the files and folders in the user's own folders, plus sums worked
//! out as they're typed. The apps and files are gathered on a background thread and kept up to
//! date each time Spotlight opens, so typing only ever searches a list in memory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    App,
    Setting,
    Folder,
    File,
}

impl Kind {
    /// The heading results of this kind are listed under.
    pub fn heading(self) -> &'static str {
        match self {
            Kind::App => "Applications",
            Kind::Setting => "System Settings",
            Kind::Folder => "Folders",
            Kind::File => "Documents",
        }
    }

    /// How many results of this kind are listed, after the top hit.
    fn limit(self) -> usize {
        match self {
            Kind::App => 3,
            Kind::Setting => 4,
            Kind::Folder => 2,
            Kind::File => 4,
        }
    }

    /// A head start for the kinds people look for most.
    fn weight(self) -> i32 {
        match self {
            Kind::App => 60,
            Kind::Setting => 30,
            Kind::Folder => 5,
            Kind::File => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// What opens it: a path, a `shell:AppsFolder\…` name or a `ms-settings:` page.
    pub target: String,
    /// Shown dimmed beside the name: where a file is.
    pub detail: String,
    /// Other words that find it, for settings ("wallpaper" finds Background): phrases
    /// separated by `;`, or words by spaces.
    pub keywords: String,
}

/// How well `name` matches `query`, both lower case; 0 is no match.
fn name_score(name: &str, query: &str) -> i32 {
    if query.is_empty() {
        return 0;
    }
    if name == query {
        return 1000;
    }
    if name.starts_with(query) {
        return 900;
    }
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| w.starts_with(query)) {
        return 800;
    }
    // "vsc" for Visual Studio Code.
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if query.chars().count() >= 2 && initials.starts_with(query) {
        return 760;
    }
    if name.contains(query) {
        return 600;
    }
    // Every word starting one of the name's, in any order: "mouse speed" for "Change mouse
    // pointer speed".
    let query_words: Vec<&str> = query.split_whitespace().collect();
    if query_words.len() >= 2
        && query_words
            .iter()
            .all(|q| words.iter().any(|w| w.starts_with(q)))
    {
        return 650;
    }
    // The letters in runs, each run starting a word: "dis c" in "Disk Cleanup". Only for
    // longer queries, as short ones match nearly everything this way.
    if query.chars().count() >= 3 && in_runs(name, query) {
        return 300;
    }
    // One letter left out: "chrme" for Chrome.
    if query.chars().count() >= 4 && misses_letter(name, query) {
        return 250;
    }
    0
}

/// Whether `query` finds an app called `name`, both lower case.
pub fn finds(name: &str, query: &str) -> bool {
    name_score(name, query) > 0
}

/// Whether `query`'s letters appear in `name` in order, in runs that each start a word.
fn in_runs(name: &str, query: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let query: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).collect();
    let starts_word = |i: usize| i == 0 || !name[i - 1].is_alphanumeric();
    fn rest(
        name: &[char],
        query: &[char],
        after: usize,
        starts_word: &dyn Fn(usize) -> bool,
    ) -> bool {
        let Some(&q) = query.first() else { return true };
        // Carry on the run, or start a new one at a later word.
        if after < name.len() && name[after] == q && rest(name, &query[1..], after + 1, starts_word)
        {
            return true;
        }
        (after + 1..name.len())
            .filter(|&i| name[i] == q && starts_word(i))
            .any(|i| rest(name, &query[1..], i + 1, starts_word))
    }
    (0..name.len())
        .filter(|&i| name[i] == query[0] && starts_word(i))
        .any(|i| rest(&name, &query[1..], i + 1, &starts_word))
}

/// Whether a word in `name`, and what follows it, starts with `query` but for one letter that
/// `query` leaves out. The word's first letter has to be there.
fn misses_letter(name: &str, query: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let query: Vec<char> = query.chars().collect();
    (0..name.len())
        .filter(|&i| i == 0 || !name[i - 1].is_alphanumeric())
        .any(|i| {
            let word = &name[i..];
            let same = word.iter().zip(&query).take_while(|(a, b)| a == b).count();
            same > 0
                && word
                    .get(same + 1..)
                    .is_some_and(|rest| rest.starts_with(&query[same..]))
        })
}

/// How well `entry` matches `query` (lower case), counting how often it's been opened.
fn score(entry: &Entry, query: &str, uses: &HashMap<String, u32>) -> i32 {
    let name = entry.name.to_lowercase();
    let mut best = name_score(&name, query);
    let keywords = entry.keywords.to_lowercase();
    if best == 0 && !keywords.is_empty() {
        best = keywords
            .split(';')
            .map(|k| name_score(k.trim(), query).min(800) - 120)
            .max()
            .unwrap_or(0)
            .max(0);
    }
    // Words spread over the name and keywords: "default browser" for Default apps, whose
    // keywords name browsers.
    if best == 0 && query.contains(' ') && !keywords.is_empty() {
        let words: Vec<&str> = name
            .split(|c: char| !c.is_alphanumeric())
            .chain(keywords.split(|c: char| !c.is_alphanumeric()))
            .filter(|w| !w.is_empty())
            .collect();
        if query
            .split_whitespace()
            .all(|q| words.iter().any(|w| w.starts_with(q)))
        {
            best = 520;
        }
    }
    // Loose matches are only worth it for apps' names; elsewhere they're mostly noise.
    if best == 0 || (best <= 300 && entry.kind != Kind::App) {
        return 0;
    }
    let used = uses.get(&entry.target).copied().unwrap_or(0);
    best + entry.kind.weight() + (used as i32 * 25).min(200) - (name.chars().count() as i32 / 4)
}

/// One thing Spotlight lists.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Entry(Entry),
    /// A sum and its answer.
    Sum(String),
    /// Search the web for the query.
    Web(String),
    /// Something copied earlier, from the clipboard history.
    Clip(String),
}

/// The lines of the result list: headings and the hits under them.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Heading(&'static str),
    Hit(Hit),
}

/// Which results Spotlight lists, each with a switch in Settings.
#[derive(Clone, Copy, Debug)]
pub struct Sources {
    pub apps: bool,
    pub settings: bool,
    pub folders: bool,
    pub documents: bool,
    pub calculator: bool,
    pub web: bool,
}

impl Sources {
    pub const ALL: Self = Self {
        apps: true,
        settings: true,
        folders: true,
        documents: true,
        calculator: true,
        web: true,
    };

    fn lists(self, entry: &Entry) -> bool {
        match entry.kind {
            Kind::App => self.apps,
            // Limani's own settings are the way back to these switches.
            Kind::Setting => self.settings || entry.target == LIMANI_SETTINGS,
            Kind::Folder => self.folders,
            Kind::File => self.documents,
        }
    }
}

/// What Spotlight shows for `query`: the best match as the Top Hit, then the rest by kind, and
/// last a web search.
pub fn find(
    entries: &[Entry],
    query: &str,
    uses: &HashMap<String, u32>,
    sources: Sources,
) -> Vec<Line> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let lower = query.to_lowercase();
    let mut lines = Vec::new();
    if sources.calculator
        && let Some(answer) = calculate(query)
    {
        lines.push(Line::Heading("Calculator"));
        lines.push(Line::Hit(Hit::Sum(answer)));
    }
    let mut scored: Vec<(i32, &Entry)> = entries
        .iter()
        .filter(|e| sources.lists(e))
        .map(|e| (score(e, &lower, uses), e))
        .filter(|(s, _)| *s > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    // The same app can be listed twice (a shortcut in two Start folders).
    let mut seen = std::collections::HashSet::new();
    scored.retain(|(_, e)| seen.insert((e.kind, e.name.to_lowercase(), e.detail.clone())));

    let mut rest = scored.iter().map(|(_, e)| *e);
    if let Some(top) = rest.next() {
        lines.push(Line::Heading("Top Hit"));
        lines.push(Line::Hit(Hit::Entry(top.clone())));
    }
    let rest: Vec<&Entry> = rest.collect();
    for kind in [Kind::App, Kind::Setting, Kind::Folder, Kind::File] {
        let of_kind: Vec<&&Entry> = rest
            .iter()
            .filter(|e| e.kind == kind)
            .take(kind.limit())
            .collect();
        if !of_kind.is_empty() {
            lines.push(Line::Heading(kind.heading()));
            lines.extend(
                of_kind
                    .into_iter()
                    .map(|e| Line::Hit(Hit::Entry((*e).clone()))),
            );
        }
    }
    if sources.web {
        lines.push(Line::Heading("Web"));
        lines.push(Line::Hit(Hit::Web(query.to_owned())));
    }
    lines
}

/// Works out `text` if it's a sum, as "12*3" or "(1+2)^3 / 4": the answer, formatted.
pub fn calculate(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '×' | 'x' | 'X' => '*',
            '÷' => '/',
            ',' => '.',
            c => c,
        })
        .collect();
    // A plain number isn't a sum, and neither is anything with no number in it.
    if !text.chars().any(|c| c.is_ascii_digit()) || !text.chars().any(|c| "+-*/^%(".contains(c)) {
        return None;
    }
    let mut parser = Sum {
        chars: text.chars().collect(),
        at: 0,
        depth: 0,
    };
    let value = parser.expression()?;
    if parser.at != parser.chars.len() || !value.is_finite() {
        return None;
    }
    Some(format_number(value))
}

fn format_number(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    let text = format!("{value:.10}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

struct Sum {
    chars: Vec<char>,
    at: usize,
    /// How many brackets, signs and powers are open, which each go a level deeper.
    depth: usize,
}

/// The deepest a sum may nest: far past anything typed by hand, and short of what would
/// overflow the stack.
const MOST_DEPTH: usize = 100;

impl Sum {
    /// Runs `inner` one level deeper, unless the sum is nested too far to read.
    fn nested(&mut self, inner: impl FnOnce(&mut Self) -> Option<f64>) -> Option<f64> {
        if self.depth >= MOST_DEPTH {
            return None;
        }
        self.depth += 1;
        let value = inner(self);
        self.depth -= 1;
        value
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.at += 1;
        }
        found
    }

    fn expression(&mut self) -> Option<f64> {
        let mut value = self.term()?;
        loop {
            if self.eat('+') {
                value += self.term()?;
            } else if self.eat('-') {
                value -= self.term()?;
            } else {
                return Some(value);
            }
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut value = self.power()?;
        loop {
            if self.eat('*') {
                value *= self.power()?;
            } else if self.eat('/') {
                value /= self.power()?;
            } else if self.eat('%') {
                // "50%" alone is a percentage; "7 % 3" a remainder.
                match self.peek() {
                    Some(c) if c.is_ascii_digit() || c == '(' || c == '.' => {
                        value %= self.power()?
                    }
                    _ => value /= 100.0,
                }
            } else {
                return Some(value);
            }
        }
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.eat('^') {
            // Right to left: 2^3^2 is 2^9.
            return Some(base.powf(self.nested(Self::power)?));
        }
        Some(base)
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.nested(Self::unary)?);
        }
        if self.eat('+') {
            return self.nested(Self::unary);
        }
        self.atom()
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.nested(Self::expression)?;
            // A sum still being typed may not have closed its brackets yet.
            self.eat(')');
            return Some(value);
        }
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        let number: String = self.chars[start..self.at].iter().collect();
        number.parse().ok()
    }
}

/// Pages of Windows Settings, with words that find them.
const SETTINGS: &[(&str, &str, &str)] = &[
    (
        "Display",
        "ms-settings:display",
        "screen resolution brightness monitor scale",
    ),
    ("Night light", "ms-settings:nightlight", "blue light warm"),
    ("Graphics", "ms-settings:display-advancedgraphics", "gpu"),
    (
        "Sound",
        "ms-settings:sound",
        "audio volume speakers microphone output input",
    ),
    (
        "Notifications",
        "ms-settings:notifications",
        "alerts do not disturb focus",
    ),
    (
        "Power & battery",
        "ms-settings:powersleep",
        "battery sleep power energy",
    ),
    (
        "Storage",
        "ms-settings:storagesense",
        "disk space drive cleanup",
    ),
    (
        "Multitasking",
        "ms-settings:multitasking",
        "snap windows desktops alt tab",
    ),
    ("Clipboard", "ms-settings:clipboard", "copy paste history"),
    (
        "About",
        "ms-settings:about",
        "pc name specs version computer",
    ),
    (
        "Bluetooth & devices",
        "ms-settings:bluetooth",
        "devices pair headphones",
    ),
    (
        "Printers & scanners",
        "ms-settings:printers",
        "printer scanner",
    ),
    (
        "Mouse",
        "ms-settings:mousetouchpad",
        "pointer cursor scroll",
    ),
    (
        "Touchpad",
        "ms-settings:devices-touchpad",
        "trackpad gestures",
    ),
    (
        "Network & internet",
        "ms-settings:network",
        "ethernet connection",
    ),
    ("Wi-Fi", "ms-settings:network-wifi", "wifi wireless"),
    ("VPN", "ms-settings:network-vpn", ""),
    ("Proxy", "ms-settings:network-proxy", ""),
    (
        "Background",
        "ms-settings:personalization-background",
        "wallpaper desktop picture",
    ),
    (
        "Colors",
        "ms-settings:colors",
        "dark mode light accent theme",
    ),
    ("Themes", "ms-settings:themes", "personalization"),
    ("Lock screen", "ms-settings:lockscreen", ""),
    ("Fonts", "ms-settings:fonts", "typeface"),
    (
        "Installed apps",
        "ms-settings:appsfeatures",
        "uninstall programs remove apps",
    ),
    (
        "Default apps",
        "ms-settings:defaultapps",
        "browser open with",
    ),
    ("Startup apps", "ms-settings:startupapps", "login boot"),
    ("Your info", "ms-settings:yourinfo", "account profile"),
    (
        "Sign-in options",
        "ms-settings:signinoptions",
        "password pin hello login",
    ),
    ("Date & time", "ms-settings:dateandtime", "clock timezone"),
    ("Language & region", "ms-settings:regionlanguage", "locale"),
    ("Typing", "ms-settings:typing", "keyboard autocorrect"),
    ("Game Mode", "ms-settings:gaming-gamemode", "gaming"),
    (
        "Accessibility",
        "ms-settings:easeofaccess",
        "narrator magnifier contrast",
    ),
    (
        "Privacy & security",
        "ms-settings:privacy",
        "permissions camera location",
    ),
    (
        "Windows Update",
        "ms-settings:windowsupdate",
        "updates upgrade",
    ),
    (
        "Windows Security",
        "windowsdefender:",
        "virus antivirus defender firewall",
    ),
    ("Recovery", "ms-settings:recovery", "reset restore"),
    (
        "Limani Settings",
        LIMANI_SETTINGS,
        "dock menu bar magnification spotlight",
    ),
];

/// Opens Limani's own settings window rather than a page of Windows'.
pub const LIMANI_SETTINGS: &str = "limani:settings";

fn settings_entries() -> Vec<Entry> {
    SETTINGS
        .iter()
        .map(|&(name, target, keywords)| Entry {
            name: name.to_owned(),
            kind: Kind::Setting,
            target: target.to_owned(),
            detail: String::new(),
            keywords: keywords.to_owned(),
        })
        .collect()
}

/// Everything there is to find, shared with the thread that gathers it.
pub struct Index {
    pub entries: Vec<Entry>,
    /// How often each target has been opened from Spotlight, so favourites come first.
    pub uses: HashMap<String, u32>,
    /// The file of uses couldn't be read, so nothing is saved over it until it can be.
    uses_unreadable: bool,
    gathered: Option<Instant>,
    gathering: bool,
}

pub fn index() -> &'static Arc<Mutex<Index>> {
    static INDEX: OnceLock<Arc<Mutex<Index>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let uses = load_uses();
        Arc::new(Mutex::new(Index {
            entries: settings_entries(),
            uses_unreadable: uses.is_none(),
            uses: uses.unwrap_or_default(),
            gathered: None,
            gathering: false,
        }))
    })
}

/// Lets go of the apps and files gathered, keeping only Spotlight's own items, until the next
/// `refresh`. Windows' settings are kept apart and stay. Not while they're being gathered.
pub fn forget() {
    let mut state = index().lock().unwrap_or_else(|e| e.into_inner());
    if !state.gathering {
        state.entries = settings_entries();
        state.gathered = None;
    }
}

/// Gathers the apps and files again on a background thread if it's been a while, calling
/// `done` there (to ask the window to search again) each time there's more to search.
pub fn refresh(done: impl Fn() + Send + 'static) {
    let index = index().clone();
    {
        let mut state = index.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = state
            .gathered
            .is_some_and(|at| at.elapsed() < Duration::from_secs(60));
        if fresh || state.gathering {
            return;
        }
        state.gathering = true;
    }
    std::thread::spawn(move || {
        let mut entries = settings_entries();
        entries.extend(crate::search_sources::apps());
        for root in crate::search_sources::user_folders() {
            walk(&root, &root, 0, &mut entries);
        }
        // Windows' own settings change only with Windows, so they're read once, after the
        // apps and files are ready to search, as reading them takes a few seconds.
        static SYSTEM: OnceLock<Vec<Entry>> = OnceLock::new();
        let publish = |entries: &[Entry], last: bool| {
            let mut state = index.lock().unwrap_or_else(|e| e.into_inner());
            state.entries = entries.to_vec();
            if last {
                state.gathered = Some(Instant::now());
                state.gathering = false;
            }
        };
        if SYSTEM.get().is_none() {
            publish(&entries, false);
            done();
            let system = SYSTEM.get_or_init(system_settings);
            entries.extend(system.iter().cloned());
            publish(&entries, true);
            done();
            return;
        }
        entries.extend(SYSTEM.get().into_iter().flatten().cloned());
        publish(&entries, true);
        done();
    });
}

/// Windows Settings' own settings and the Control Panel's tasks, less the pages Spotlight
/// already lists by their short names.
fn system_settings() -> Vec<Entry> {
    let built_in: Vec<String> = SETTINGS.iter().map(|s| s.0.to_lowercase()).collect();
    let mut system = crate::search_sources::system_settings();
    system.extend(crate::search_sources::control_panel_tasks());
    system.retain(|e| !built_in.contains(&e.name.to_lowercase()));
    system
}

/// Notes that `target` was opened, so it ranks higher next time.
pub fn used(target: &str) {
    let mut state = index().lock().unwrap_or_else(|e| e.into_inner());
    if state.uses_unreadable
        && let Some(uses) = load_uses()
    {
        state.uses = uses;
        state.uses_unreadable = false;
    }
    *state.uses.entry(target.to_owned()).or_default() += 1;
    if !state.uses_unreadable {
        save_uses(&state.uses);
    }
}

/// Whether anything has been opened that could be forgotten.
pub fn has_history() -> bool {
    !index()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .uses
        .is_empty()
}

/// Forgets what has been opened and how often, so nothing ranks higher for it any more.
pub fn delete_history() {
    let mut state = index().lock().unwrap_or_else(|e| e.into_inner());
    state.uses.clear();
    // A file that can't be read isn't written over, until it can be.
    if state.uses_unreadable {
        state.uses_unreadable = load_uses().is_none();
    }
    if !state.uses_unreadable {
        save_uses(&state.uses);
    }
}

fn uses_path() -> Option<PathBuf> {
    Some(crate::settings::path()?.with_file_name("spotlight.txt"))
}

/// How often each target was opened, as the file has it: empty if there is no file, and None if
/// there is one that can't be read.
fn load_uses() -> Option<HashMap<String, u32>> {
    let text = match uses_path()
        .map(|p| crate::files::read(&p))
        .unwrap_or(crate::files::Read::Missing)
    {
        crate::files::Read::Text(text) => text,
        crate::files::Read::Missing => return Some(HashMap::new()),
        crate::files::Read::Unreadable => return None,
    };
    Some(
        text.lines()
            .filter_map(|line| {
                let (count, target) = line.split_once('\t')?;
                Some((target.to_owned(), count.parse().ok()?))
            })
            .collect(),
    )
}

fn save_uses(uses: &HashMap<String, u32>) {
    let Some(path) = uses_path() else { return };
    let text: String = uses
        .iter()
        .map(|(target, count)| format!("{count}\t{target}\n"))
        .collect();
    let _ = crate::files::write(&path, &text);
}

/// Folders not worth searching: tools' caches and build output.
const SKIP: &[&str] = &[
    "node_modules",
    "target",
    "__pycache__",
    "venv",
    "site-packages",
    "bin",
    "obj",
    "build",
    "dist",
];
const MAX_DEPTH: usize = 6;
const MAX_FILES: usize = 60_000;

fn walk(root: &Path, dir: &Path, depth: usize, entries: &mut Vec<Entry>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let here = dir
        .strip_prefix(root.parent().unwrap_or(root))
        .unwrap_or(dir)
        .to_string_lossy()
        .replace('\\', " › ");
    for item in read.flatten() {
        if entries.len() >= MAX_FILES {
            return;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with(['.', '~', '$']) || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let Ok(kind) = item.file_type() else { continue };
        let path = item.path();
        if kind.is_dir() {
            if SKIP.iter().any(|s| name.eq_ignore_ascii_case(s)) {
                continue;
            }
            entries.push(Entry {
                name: name.clone(),
                kind: Kind::Folder,
                target: path.to_string_lossy().into_owned(),
                detail: here.clone(),
                keywords: String::new(),
            });
            if depth < MAX_DEPTH {
                walk(root, &path, depth + 1, entries);
            }
        } else if kind.is_file() {
            // Shortcuts by the name they show as, without .lnk.
            let shown = match name.rsplit_once('.') {
                Some((stem, ext)) if ext.eq_ignore_ascii_case("lnk") => stem.to_owned(),
                _ => name,
            };
            entries.push(Entry {
                name: shown,
                kind: Kind::File,
                target: path.to_string_lossy().into_owned(),
                detail: here.clone(),
                keywords: String::new(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_nested_too_deep_is_not_a_sum() {
        for opener in ["(", "-", "+"] {
            let sum = format!("{}1+2", opener.repeat(5000));
            assert_eq!(calculate(&sum), None, "{opener}");
        }
        assert_eq!(calculate(&format!("1{}", "^2".repeat(5000))), None);
    }

    #[test]
    fn a_sum_nested_by_hand_still_works() {
        assert_eq!(calculate("((1+2)*(3+4))").as_deref(), Some("21"));
        assert_eq!(calculate("2^3^2").as_deref(), Some("512"));
        assert_eq!(calculate("-(-3)+1").as_deref(), Some("4"));
    }

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry {
            name: name.into(),
            kind,
            target: name.into(),
            detail: String::new(),
            keywords: String::new(),
        }
    }

    fn hits(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .filter_map(|l| match l {
                Line::Hit(Hit::Entry(e)) => Some(e.name.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn names_rank_by_how_they_match() {
        assert!(name_score("discord", "disc") > name_score("hot discs", "disc"));
        assert!(name_score("visual studio code", "code") > name_score("encoder", "code"));
        assert!(name_score("visual studio code", "vsc") > 0);
        assert!(name_score("disk cleanup", "disc") > 0);
        assert_eq!(name_score("windows memory diagnostic", "disc"), 0);
        assert_eq!(name_score("spotify", "sp z"), 0);
        assert_eq!(name_score("steam", "st"), 900);
    }

    #[test]
    fn a_letter_can_be_left_out() {
        for (name, query) in [
            ("google chrome", "chrme"),
            ("google chrome", "gogle"),
            ("spotify", "sptify"),
            ("visual studio code", "visul stu"),
        ] {
            assert!(name_score(name, query) > 0, "{query}");
        }
        for (name, query) in [
            ("google chrome", "hrme"),
            ("google chrome", "chme"),
            ("steam", "stm"),
            ("steam", "steamx"),
        ] {
            assert!(name_score(name, query) < 250, "{query}");
        }
        // Only a last resort, and only for apps.
        assert!(name_score("chrome", "chrom") > name_score("chrome", "chrme"));
        let entries = [entry("Chrome", Kind::App), entry("Chrome", Kind::File)];
        let lines = find(&entries, "chrme", &HashMap::new(), Sources::ALL);
        assert_eq!(hits(&lines), ["Chrome"]);
    }

    #[test]
    fn apps_come_first_and_files_follow_by_kind() {
        let entries = vec![
            entry("Steam", Kind::App),
            entry("steam-notes.txt", Kind::File),
            entry("Steam screenshots", Kind::Folder),
            entry("Notepad", Kind::App),
        ];
        let lines = find(&entries, "steam", &HashMap::new(), Sources::ALL);
        assert_eq!(lines[0], Line::Heading("Top Hit"));
        assert_eq!(
            hits(&lines),
            ["Steam", "Steam screenshots", "steam-notes.txt"]
        );
        assert_eq!(lines.last(), Some(&Line::Hit(Hit::Web("steam".into()))));
    }

    #[test]
    fn switched_off_results_are_left_out() {
        let entries = [
            entry("Sound Recorder", Kind::App),
            entry("Sounds", Kind::Folder),
            entry("sound.txt", Kind::File),
        ];
        let none = Sources {
            apps: false,
            settings: false,
            folders: false,
            documents: false,
            calculator: false,
            web: false,
        };
        assert!(find(&entries, "sound", &HashMap::new(), none).is_empty());
        assert!(find(&entries, "2+2", &HashMap::new(), none).is_empty());
        let folders = Sources {
            folders: true,
            ..none
        };
        assert_eq!(
            hits(&find(&entries, "sound", &HashMap::new(), folders)),
            ["Sounds"]
        );
        let limani = find(&settings_entries(), "limani", &HashMap::new(), none);
        assert_eq!(hits(&limani), ["Limani Settings"]);
    }

    #[test]
    fn opening_something_often_moves_it_up() {
        let entries = vec![entry("Paint", Kind::App), entry("Paint 3D", Kind::App)];
        let mut uses = HashMap::new();
        assert_eq!(
            hits(&find(&entries, "pain", &uses, Sources::ALL))[0],
            "Paint"
        );
        uses.insert("Paint 3D".to_owned(), 5);
        assert_eq!(
            hits(&find(&entries, "pain", &uses, Sources::ALL))[0],
            "Paint 3D"
        );
    }

    #[test]
    fn keywords_find_settings() {
        let lines = find(
            &settings_entries(),
            "wallpaper",
            &HashMap::new(),
            Sources::ALL,
        );
        assert_eq!(hits(&lines)[0], "Background");
    }

    #[test]
    fn words_match_in_any_order_and_keyword_phrases_count() {
        assert!(name_score("change mouse pointer speed", "mouse speed") > 0);
        assert_eq!(name_score("change mouse pointer speed", "mouse zebra"), 0);
        let mut dark = entry("Choose your mode", Kind::Setting);
        dark.keywords = "theme; dark mode; light mode".into();
        let lines = find(&[dark], "dark mode", &HashMap::new(), Sources::ALL);
        assert_eq!(hits(&lines), ["Choose your mode"]);
    }

    #[test]
    #[ignore = "searches this PC's settings: run with --nocapture"]
    fn try_real_setting_searches() {
        let mut entries = settings_entries();
        entries.extend(system_settings());
        for query in [
            "dark mode",
            "mouse speed",
            "bluetooth",
            "resolution",
            "uninstall",
            "refresh rate",
            "hdr",
            "default browser",
        ] {
            let found: Vec<String> = find(&entries, query, &HashMap::new(), Sources::ALL)
                .into_iter()
                .filter_map(|l| match l {
                    Line::Hit(Hit::Entry(e)) => Some(format!("{} ({})", e.name, e.detail)),
                    _ => None,
                })
                .collect();
            println!("{query}: {}", found.join(" | "));
        }
    }

    #[test]
    fn sums_are_worked_out() {
        assert_eq!(calculate("12*3").as_deref(), Some("36"));
        assert_eq!(calculate("(1+2)^2 / 4").as_deref(), Some("2.25"));
        assert_eq!(calculate("2^3^2").as_deref(), Some("512"));
        assert_eq!(calculate("-4 + 10").as_deref(), Some("6"));
        assert_eq!(calculate("50%").as_deref(), Some("0.5"));
        assert_eq!(calculate("7 % 3").as_deref(), Some("1"));
        assert_eq!(calculate("3 x 4").as_deref(), Some("12"));
        assert_eq!(calculate("1/3").as_deref(), Some("0.3333333333"));
        assert_eq!(calculate("(2+3"), Some("5".into()));
        assert_eq!(calculate("42"), None);
        assert_eq!(calculate("steam"), None);
        assert_eq!(calculate("1/0"), None);
        assert_eq!(calculate("2+"), None);
    }
}
