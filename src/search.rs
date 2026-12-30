//! What Spotlight finds: the apps of the Start menu (every app in Windows' Apps folder), pages
//! of Windows Settings, and the files and folders in the user's own folders, plus sums worked
//! out as they're typed (`calc.rs`). The apps and files are gathered on a background thread and
//! kept up to date each time Spotlight opens, one source at a time, so typing only ever
//! searches a list in memory. The list of files is also kept in a file, so Spotlight has it
//! the moment it opens, even after it let go of it from memory.

use std::collections::{HashMap, VecDeque};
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
    /// `name` and `keywords` as `fold` makes them, made once so a keystroke doesn't make them again
    /// for every entry.
    lower: String,
    lower_keywords: String,
}

impl Entry {
    pub fn new(
        name: impl Into<String>,
        kind: Kind,
        target: impl Into<String>,
        detail: impl Into<String>,
        keywords: impl Into<String>,
    ) -> Self {
        let name = name.into();
        let keywords = keywords.into();
        Entry {
            lower: fold(&name),
            lower_keywords: fold(&keywords),
            name,
            kind,
            target: target.into(),
            detail: detail.into(),
            keywords,
        }
    }
}

/// `text` as searches compare it: in lower case, Greek without its accents and with one sigma,
/// as neither is always typed, and capitals carry no accents.
pub fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'ά' => 'α',
            'έ' => 'ε',
            'ή' => 'η',
            'ί' | 'ϊ' | 'ΐ' => 'ι',
            'ό' => 'ο',
            'ύ' | 'ϋ' | 'ΰ' => 'υ',
            'ώ' => 'ω',
            'ς' => 'σ',
            c => c,
        })
        .collect()
}

/// How well `name` matches `query`, both folded; 0 is no match.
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

/// Whether `query` finds an app called `name`, both folded.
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

/// How well `entry` matches `query` (folded), counting how often it's been opened.
fn score(entry: &Entry, query: &str, uses: &HashMap<String, u32>) -> i32 {
    let name = entry.lower.as_str();
    let mut best = name_score(name, query);
    let keywords = entry.lower_keywords.as_str();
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
    /// Ctrl+2's filter: nothing but files and folders, not even Limani's own settings.
    pub only_files: bool,
}

impl Sources {
    pub const ALL: Self = Self {
        apps: true,
        settings: true,
        folders: true,
        documents: true,
        calculator: true,
        web: true,
        only_files: false,
    };

    /// Only files and folders, whichever of them are on: Ctrl+2's filter.
    pub fn files_only(self) -> Self {
        Self {
            apps: false,
            settings: false,
            calculator: false,
            web: false,
            only_files: true,
            ..self
        }
    }

    /// Whether any file or folder can be listed.
    pub fn any_files(self) -> bool {
        self.folders || self.documents
    }

    fn lists(self, entry: &Entry) -> bool {
        match entry.kind {
            Kind::App => self.apps,
            // Limani's own settings are the way back to these switches.
            Kind::Setting => self.settings || (entry.target == LIMANI_SETTINGS && !self.only_files),
            Kind::Folder => self.folders,
            Kind::File => self.documents,
        }
    }
}

/// What Spotlight shows for `query`: the best match as the Top Hit, then the rest by kind, and
/// last a web search.
pub fn find<'a>(
    entries: impl IntoIterator<Item = &'a Entry>,
    query: &str,
    uses: &HashMap<String, u32>,
    sources: Sources,
) -> Vec<Line> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let lower = fold(query);
    let mut lines = Vec::new();
    if sources.calculator
        && let Some(answer) = crate::calc::calculate(query)
    {
        lines.push(Line::Heading("Calculator"));
        lines.push(Line::Hit(Hit::Sum(answer)));
    }
    let mut scored: Vec<(i32, &Entry)> = entries
        .into_iter()
        .filter(|e| sources.lists(e))
        .map(|e| (score(e, &lower, uses), e))
        .filter(|(s, _)| *s > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    // The same app can be listed twice (a shortcut in two Start folders).
    let mut seen = std::collections::HashSet::new();
    scored.retain(|(_, e)| seen.insert((e.kind, e.lower.as_str(), e.detail.as_str())));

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

/// The heading of the clipboard history's rows.
pub const CLIPBOARD: &str = "Clipboard History";

/// Takes rows off `lines` until they fit in `room`, `height` saying how tall a list is. The
/// ones that go first are the least wanted: documents and copies from the clipboard, then
/// folders, settings and apps, each from the bottom up. The top hit, the sum and the web
/// search always stay, and so does a heading's row until it is the heading's last.
pub fn fit(lines: &mut Vec<Line>, room: f32, height: impl Fn(&[Line]) -> f32) {
    while height(lines) > room {
        let Some(at) = least_wanted(lines) else { break };
        lines.remove(at);
        // A heading with no rows left goes with them.
        let alone = lines.get(at).is_none_or(|l| matches!(l, Line::Heading(_)));
        if alone && at > 0 && matches!(lines[at - 1], Line::Heading(_)) {
            lines.remove(at - 1);
        }
    }
}

/// The row `fit` takes off next, if any may go.
fn least_wanted(lines: &[Line]) -> Option<usize> {
    let rank = |heading: &str| -> Option<u8> {
        match heading {
            h if h == Kind::File.heading() || h == CLIPBOARD => Some(0),
            h if h == Kind::Folder.heading() => Some(1),
            h if h == Kind::Setting.heading() => Some(2),
            h if h == Kind::App.heading() => Some(3),
            _ => None,
        }
    };
    let mut under = None;
    let mut best: Option<(u8, usize)> = None;
    for (at, line) in lines.iter().enumerate() {
        match line {
            Line::Heading(h) => under = rank(h),
            Line::Hit(_) => {
                if let Some(r) = under
                    && best.is_none_or(|(b, _)| r <= b)
                {
                    best = Some((r, at));
                }
            }
        }
    }
    best.map(|(_, at)| at)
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
        .map(|&(name, target, keywords)| Entry::new(name, Kind::Setting, target, "", keywords))
        .collect()
}

/// Where a list of entries comes from. Each is gathered on its own and replaces only its
/// own list when it's ready.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// Spotlight's own pages of settings.
    Settings,
    Apps,
    /// Windows' own settings and the Control Panel's tasks.
    System,
    /// The files and folders under one of the user's folders.
    Folder(PathBuf),
}

struct Part {
    source: Source,
    entries: Vec<Entry>,
}

/// Everything there is to find, shared with the thread that gathers it.
pub struct Index {
    parts: Vec<Part>,
    /// How often each target has been opened from Spotlight, so favourites come first.
    pub uses: HashMap<String, u32>,
    /// The file of uses couldn't be read, so nothing is saved over it until it can be.
    uses_unreadable: bool,
    /// Counts the times the index was thrown away. A gather started before that is out of
    /// date, and what it finds is not kept.
    generation: u64,
    gathered: Option<Instant>,
    /// The generation a gather is running for.
    gathering: Option<u64>,
}

impl Index {
    fn new(uses: Option<HashMap<String, u32>>) -> Self {
        Index {
            parts: vec![Part {
                source: Source::Settings,
                entries: settings_entries(),
            }],
            uses_unreadable: uses.is_none(),
            uses: uses.unwrap_or_default(),
            generation: 0,
            gathered: None,
            gathering: None,
        }
    }

    /// Everything gathered so far.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.parts.iter().flat_map(|p| p.entries.iter())
    }

    fn part(&self, source: &Source) -> Option<&[Entry]> {
        self.parts
            .iter()
            .find(|p| p.source == *source)
            .map(|p| p.entries.as_slice())
    }

    /// Puts `entries` in place of the list from `source`, unless the gather that found them
    /// began before the index was last thrown away.
    fn publish(&mut self, generation: u64, source: Source, entries: Vec<Entry>) -> bool {
        if generation != self.generation {
            return false;
        }
        match self.parts.iter_mut().find(|p| p.source == source) {
            Some(part) => part.entries = entries,
            None => self.parts.push(Part { source, entries }),
        }
        true
    }

    /// Lets go of every list but Spotlight's own pages of settings.
    fn forget(&mut self) {
        self.parts.retain(|p| p.source == Source::Settings);
        self.parts.shrink_to_fit();
        self.generation += 1;
        self.gathered = None;
        self.gathering = None;
    }

    /// Drops the lists of folders that are no longer searched.
    fn keep_folders(&mut self, roots: &[PathBuf]) {
        self.parts.retain(|p| match &p.source {
            Source::Folder(root) => roots.contains(root),
            _ => true,
        });
    }

    fn has_files(&self) -> bool {
        self.parts
            .iter()
            .any(|p| matches!(p.source, Source::Folder(_)))
    }
}

fn lock(index: &Mutex<Index>) -> std::sync::MutexGuard<'_, Index> {
    index.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn index() -> &'static Arc<Mutex<Index>> {
    static INDEX: OnceLock<Arc<Mutex<Index>>> = OnceLock::new();
    INDEX.get_or_init(|| Arc::new(Mutex::new(Index::new(load_uses()))))
}

/// Lets go of the apps and files gathered, keeping only Spotlight's own items, until the next
/// `refresh`, which reads the files from their cache before it looks again. A gather still
/// running finds its results are no longer wanted.
pub fn forget() {
    lock(index()).forget();
}

/// How long what was gathered stays as it is when Spotlight opens again.
const FRESH: Duration = Duration::from_secs(60);

/// Gathers the apps and files again on a background thread if it's been a while, calling
/// `done` there (to ask the window to search again) each time there's more to search.
pub fn refresh(done: impl Fn() + Send + 'static) {
    let index = index().clone();
    let generation = {
        let mut state = lock(&index);
        let fresh = state.gathered.is_some_and(|at| at.elapsed() < FRESH);
        if fresh || state.gathering == Some(state.generation) {
            return;
        }
        state.gathering = Some(state.generation);
        state.generation
    };
    std::thread::spawn(move || gather(&index, generation, &done));
}

/// Windows' own settings change only with Windows, so they're read once, after the apps and
/// files are ready to search, as reading them takes a few seconds.
static SYSTEM: OnceLock<Vec<Entry>> = OnceLock::new();

/// Finds everything one source at a time, publishing each as soon as it's ready. Stops when
/// the index has been thrown away meanwhile.
fn gather(index: &Mutex<Index>, generation: u64, done: &dyn Fn()) {
    let publish = |source: Source, entries: Vec<Entry>| {
        let kept = lock(index).publish(generation, source, entries);
        if kept {
            done();
        }
        kept
    };
    let roots = crate::search_sources::user_folders();
    // The files of the last time, until this look is through: found at once, so a search
    // started as Spotlight opens has something to search.
    if !lock(index).has_files() {
        let cached = cache_path()
            .map(|p| crate::files::read(&p))
            .and_then(|read| match read {
                crate::files::Read::Text(text) => Some(parse_cache(&text, &roots, MAX_PER_FOLDER)),
                _ => None,
            })
            .unwrap_or_default();
        let any = !cached.is_empty();
        for (root, entries) in cached {
            if !lock(index).publish(generation, Source::Folder(root), entries) {
                return;
            }
        }
        if any {
            done();
        }
    }
    if !publish(Source::Apps, crate::search_sources::apps()) {
        return;
    }
    if let Some(system) = SYSTEM.get()
        && !publish(Source::System, system.clone())
    {
        return;
    }
    let mut cache = format!("{CACHE_HEADER}\n");
    let mut changed = false;
    for root in &roots {
        let found = walk(root, MAX_PER_FOLDER);
        let source = Source::Folder(root.clone());
        changed |= lock(index).part(&source) != Some(found.as_slice());
        cache.push_str(&cache_section(root, &found));
        if !publish(source, found) {
            return;
        }
    }
    if SYSTEM.get().is_none() {
        let system = SYSTEM.get_or_init(system_settings);
        if !publish(Source::System, system.clone()) {
            return;
        }
    }
    {
        let mut state = lock(index);
        if state.generation != generation {
            return;
        }
        state.keep_folders(&roots);
        state.gathered = Some(Instant::now());
        state.gathering = None;
    }
    if changed && let Some(path) = cache_path() {
        let _ = crate::files::write(&path, &cache);
    }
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

static REMEMBERING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether what's opened is kept, to rank it higher next time.
pub fn set_remembering(on: bool) {
    REMEMBERING.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Notes that `target` was opened, so it ranks higher next time, unless that's switched off.
pub fn used(target: &str) {
    if !REMEMBERING.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let mut state = lock(index());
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
    !lock(index()).uses.is_empty()
}

/// Forgets what has been opened and how often, so nothing ranks higher for it any more.
pub fn delete_history() {
    let mut state = lock(index());
    state.uses.clear();
    // A file that can't be read isn't written over, until it can be. Asked to delete, though,
    // the file goes: left behind, it would come back the next time something is opened.
    if state.uses_unreadable
        && let Some(path) = uses_path()
        && std::fs::remove_file(path).is_ok()
    {
        state.uses_unreadable = false;
    }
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
/// The most entries one folder adds, so a huge one can't use up what the others should have.
const MAX_PER_FOLDER: usize = 10_000;

/// The files and folders under `root`, at most `limit` of them, the nearest first: a folder is
/// read through before any folder inside it, so a budget that runs out costs the deepest files
/// and not the top ones.
fn walk(root: &Path, limit: usize) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut queue = VecDeque::from([(root.to_path_buf(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let here = here(root, &dir);
        for item in read.flatten() {
            if entries.len() >= limit {
                return entries;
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
                if depth < MAX_DEPTH {
                    queue.push_back((path.clone(), depth + 1));
                }
                entries.push(path_entry(&name, path, true, &here));
            } else if kind.is_file() {
                entries.push(path_entry(&name, path, false, &here));
            }
        }
    }
    entries
}

/// Where `dir` is, as shown beside what's in it: "Documents › Work".
fn here(root: &Path, dir: &Path) -> String {
    dir.strip_prefix(root.parent().unwrap_or(root))
        .unwrap_or(dir)
        .to_string_lossy()
        .replace('\\', " › ")
}

fn path_entry(name: &str, path: PathBuf, folder: bool, here: &str) -> Entry {
    let target = path.to_string_lossy().into_owned();
    if folder {
        return Entry::new(name, Kind::Folder, target, here, "");
    }
    // Shortcuts by the name they show as, without .lnk.
    let shown = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("lnk") => stem,
        _ => name,
    };
    Entry::new(shown, Kind::File, target, here, "")
}

const CACHE_HEADER: &str = "limani search cache 1";

fn cache_path() -> Option<PathBuf> {
    Some(crate::settings::path()?.with_file_name("search-index.txt"))
}

/// One folder's files and folders as the cache file keeps them: the folder, then a line for
/// each, `D` or `F` and the path from the folder. Names and the places shown beside them are
/// worked out again from these when they're read.
fn cache_section(root: &Path, entries: &[Entry]) -> String {
    let mut text = format!("R\t{}\n", root.display());
    for entry in entries {
        let letter = match entry.kind {
            Kind::Folder => 'D',
            Kind::File => 'F',
            _ => continue,
        };
        let Ok(relative) = Path::new(&entry.target).strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy();
        if relative.contains(['\n', '\t', '\r', '\u{FFFD}']) {
            continue;
        }
        text.push(letter);
        text.push('\t');
        text.push_str(&relative);
        text.push('\n');
    }
    text
}

/// The lists the cache file `text` holds for `roots`, at most `limit` entries each. A file
/// that isn't a cache, or one from another version, gives nothing, and lines that make no
/// sense are skipped.
fn parse_cache(text: &str, roots: &[PathBuf], limit: usize) -> Vec<(PathBuf, Vec<Entry>)> {
    let mut lines = text.lines();
    if lines.next() != Some(CACHE_HEADER) {
        return Vec::new();
    }
    let mut found: Vec<(PathBuf, Vec<Entry>)> = Vec::new();
    // The folder being read, and the last place shown, which most lines share.
    let mut current: Option<usize> = None;
    let mut shown: (PathBuf, String) = (PathBuf::new(), String::new());
    for line in lines {
        let Some((letter, rest)) = line.split_once('\t') else {
            continue;
        };
        if letter == "R" {
            // A folder listed twice is read once.
            let root = roots
                .iter()
                .find(|r| r.as_os_str() == rest && !found.iter().any(|(f, _)| f == *r));
            current = root.map(|r| {
                found.push((r.clone(), Vec::new()));
                found.len() - 1
            });
            continue;
        }
        let (Some(at), "D" | "F") = (current, letter) else {
            continue;
        };
        let relative = Path::new(rest);
        let sound = relative.is_relative()
            && relative
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
        let (root, entries) = &mut found[at];
        if !sound || entries.len() >= limit {
            continue;
        }
        let path = root.join(relative);
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            continue;
        };
        if shown.0 != parent {
            shown = (parent.to_path_buf(), here(root, parent));
        }
        let name = name.to_string_lossy().into_owned();
        entries.push(path_entry(&name, path, letter == "D", &shown.1));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind) -> Entry {
        Entry::new(name, kind, name, "", "")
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
    fn greek_is_found_without_accents_and_in_capitals() {
        assert_eq!(fold("Έγγραφα"), "εγγραφα");
        let names = ["Έγγραφα", "ΟΔΟΣ.pdf", "Λογαριασμός"];
        let entries: Vec<Entry> = names
            .iter()
            .map(|name| Entry::new(*name, Kind::File, *name, "", ""))
            .collect();
        for (query, name) in [
            ("εγγραφα", "Έγγραφα"),
            ("ΕΓΓΡΑΦΑ", "Έγγραφα"),
            ("οδός", "ΟΔΟΣ.pdf"),
            ("λογαριασμοσ", "Λογαριασμός"),
        ] {
            let found = find(&entries, query, &HashMap::new(), Sources::ALL);
            assert!(
                found
                    .iter()
                    .any(|l| matches!(l, Line::Hit(Hit::Entry(e)) if e.name == name)),
                "{query}"
            );
        }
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
            only_files: false,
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
    fn the_files_filter_lists_only_files_and_folders() {
        let mut entries = settings_entries();
        entries.extend([
            entry("Sound Recorder", Kind::App),
            entry("Sounds", Kind::Folder),
            entry("sound.txt", Kind::File),
        ]);
        let only = Sources::ALL.files_only();
        assert_eq!(
            hits(&find(&entries, "sound", &HashMap::new(), only)),
            ["Sounds", "sound.txt"]
        );
        // Neither the calculator, the web search nor Limani's settings.
        let lines = find(&entries, "limani", &HashMap::new(), only);
        assert!(lines.is_empty());
        assert!(find(&entries, "2+2", &HashMap::new(), only).is_empty());
        // Whatever is switched off in Settings stays off.
        let no_folders = Sources {
            folders: false,
            ..Sources::ALL
        }
        .files_only();
        assert_eq!(
            hits(&find(&entries, "sound", &HashMap::new(), no_folders)),
            ["sound.txt"]
        );
        let neither = Sources {
            folders: false,
            documents: false,
            ..Sources::ALL
        };
        assert!(!neither.files_only().any_files());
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
        let dark = Entry::new(
            "Choose your mode",
            Kind::Setting,
            "Choose your mode",
            "",
            "theme; dark mode; light mode",
        );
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

    /// An empty folder of this test's own, made fresh.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("limani-search-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn a_folder_that_runs_out_of_budget_loses_its_deepest_files() {
        let root = scratch("breadth").join("Docs");
        for n in 0..5 {
            touch(&root.join(format!("top{n}.txt")));
        }
        for n in 0..30 {
            touch(
                &root
                    .join("a")
                    .join("b")
                    .join("c")
                    .join(format!("deep{n}.txt")),
            );
        }
        let found = walk(&root, 12);
        assert_eq!(found.len(), 12);
        let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
        for n in 0..5 {
            assert!(names.contains(&format!("top{n}.txt").as_str()), "{names:?}");
        }
        assert!(names.contains(&"a") && names.contains(&"b") && names.contains(&"c"));
        assert!(names.iter().filter(|n| n.starts_with("deep")).count() <= 4);
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn every_folder_has_a_budget_of_its_own() {
        let base = scratch("budgets");
        let (big, small) = (base.join("Big"), base.join("Small"));
        for n in 0..50 {
            touch(&big.join(format!("{n}.txt")));
        }
        touch(&small.join("only.txt"));
        assert_eq!(walk(&big, 10).len(), 10);
        let found = walk(&small, 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].detail, "Small");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn walking_skips_tool_folders_hidden_names_and_shortcut_endings() {
        let root = scratch("skips").join("Docs");
        touch(&root.join("node_modules").join("x.js"));
        touch(&root.join(".git").join("config"));
        touch(&root.join("desktop.ini"));
        touch(&root.join("Notes.lnk"));
        touch(&root.join("sub").join("a.txt"));
        let found = walk(&root, 100);
        let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(names.contains(&"Notes") && names.contains(&"sub") && names.contains(&"a.txt"));
        let a = found.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!(a.detail, "Docs › sub");
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn the_cache_gives_back_what_was_saved() {
        let base = scratch("cache");
        let (docs, music) = (base.join("Docs"), base.join("Music"));
        touch(&docs.join("a.txt"));
        touch(&docs.join("Notes.lnk"));
        touch(&docs.join("sub").join("b.txt"));
        touch(&music.join("song.mp3"));
        let roots = vec![docs.clone(), music.clone()];
        let walked: Vec<_> = roots.iter().map(|r| (r.clone(), walk(r, 100))).collect();
        let text = walked
            .iter()
            .fold(format!("{CACHE_HEADER}\n"), |mut t, (r, e)| {
                t.push_str(&cache_section(r, e));
                t
            });
        let back = parse_cache(&text, &roots, 100);
        assert_eq!(back.len(), 2);
        for ((root, entries), (back_root, back_entries)) in walked.iter().zip(&back) {
            assert_eq!(root, back_root);
            let mut entries = entries.clone();
            let mut back_entries = back_entries.clone();
            entries.sort_by(|a, b| a.target.cmp(&b.target));
            back_entries.sort_by(|a, b| a.target.cmp(&b.target));
            assert_eq!(entries, back_entries);
        }
        // Only the folders searched now, and no more than the budget.
        let only = parse_cache(&text, &roots[1..], 100);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].0, music);
        assert_eq!(parse_cache(&text, &roots, 1)[0].1.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_damaged_cache_is_ignored_or_read_as_far_as_it_makes_sense() {
        let root = PathBuf::from(r"C:\Users\x\Docs");
        let roots = std::slice::from_ref(&root);
        assert!(parse_cache("", roots, 10).is_empty());
        assert!(
            parse_cache("not a cache\nR\tC:\\Users\\x\\Docs\nF\ta.txt\n", roots, 10).is_empty()
        );
        assert!(
            parse_cache(
                "limani search cache 9\nR\tC:\\Users\\x\\Docs\nF\ta.txt\n",
                roots,
                10
            )
            .is_empty()
        );
        let text = format!(
            "{CACHE_HEADER}\nF\tbefore-any-folder.txt\ngarbage\nR\tC:\\Elsewhere\nF\tother.txt\nR\t{}\nF\t..\\escape.txt\nF\tC:\\abs.txt\nX\tunknown\nF\tgood.txt\n\n",
            root.display()
        );
        let back = parse_cache(&text, roots, 10);
        assert_eq!(back.len(), 1);
        let names: Vec<&str> = back[0].1.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["good.txt"]);
    }

    #[test]
    fn an_out_of_date_gather_never_replaces_a_newer_one() {
        let mut index = Index::new(Some(HashMap::new()));
        let apps = |name: &str| vec![entry(name, Kind::App)];
        assert!(index.publish(0, Source::Apps, apps("Old")));
        assert!(index.publish(0, Source::Apps, apps("Older")));
        index.forget();
        // A gather from before the index was thrown away is turned away.
        assert!(!index.publish(0, Source::Apps, apps("Stale")));
        assert_eq!(index.entries().count(), settings_entries().len());
        assert!(index.publish(1, Source::Apps, apps("Fresh")));
        assert!(index.entries().any(|e| e.name == "Fresh"));
        assert!(
            !index
                .entries()
                .any(|e| e.name == "Stale" || e.name == "Old")
        );
    }

    #[test]
    fn publishing_replaces_one_source_and_leaves_the_rest() {
        let mut index = Index::new(Some(HashMap::new()));
        let docs = PathBuf::from(r"C:\Docs");
        let gone = PathBuf::from(r"C:\Gone");
        index.publish(0, Source::Apps, vec![entry("Steam", Kind::App)]);
        index.publish(
            0,
            Source::Folder(docs.clone()),
            vec![entry("a.txt", Kind::File)],
        );
        index.publish(
            0,
            Source::Folder(gone.clone()),
            vec![entry("b.txt", Kind::File)],
        );
        index.publish(
            0,
            Source::Folder(docs.clone()),
            vec![entry("c.txt", Kind::File)],
        );
        let names = |index: &Index| -> Vec<String> {
            index
                .entries()
                .map(|e| e.name.clone())
                .filter(|n| n.contains('.') || n == "Steam")
                .collect()
        };
        assert_eq!(names(&index), ["Steam", "c.txt", "b.txt"]);
        index.keep_folders(std::slice::from_ref(&docs));
        assert_eq!(names(&index), ["Steam", "c.txt"]);
        assert!(index.has_files());
        index.forget();
        assert!(!index.has_files());
    }

    fn rows(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Heading(h) => format!("# {h}"),
                Line::Hit(Hit::Entry(e)) => e.name.clone(),
                Line::Hit(Hit::Sum(s)) => format!("= {s}"),
                Line::Hit(Hit::Web(w)) => format!("web {w}"),
                Line::Hit(Hit::Clip(c)) => format!("clip {c}"),
            })
            .collect()
    }

    /// Headings count 1, rows 10.
    fn tall(lines: &[Line]) -> f32 {
        lines
            .iter()
            .map(|l| {
                if matches!(l, Line::Heading(_)) {
                    1.0
                } else {
                    10.0
                }
            })
            .sum()
    }

    fn crowded() -> Vec<Line> {
        let mut entries = vec![entry("sound", Kind::App), entry("sound app 2", Kind::App)];
        entries.push(entry("sound settings", Kind::Setting));
        entries.push(entry("sound folder", Kind::Folder));
        entries.push(entry("sound a.txt", Kind::File));
        entries.push(entry("sound b.txt", Kind::File));
        find(&entries, "sound", &HashMap::new(), Sources::ALL)
    }

    #[test]
    fn a_crowded_list_loses_documents_first_and_then_folders_settings_and_apps() {
        let lines = crowded();
        assert_eq!(
            lines.iter().filter(|l| matches!(l, Line::Hit(_))).count(),
            7
        );
        let mut fitted = lines.clone();
        fit(&mut fitted, tall(&lines), tall);
        assert_eq!(fitted, lines, "nothing goes while it fits");
        let mut fitted = lines.clone();
        fit(&mut fitted, tall(&lines) - 10.0, tall);
        let shown = rows(&fitted);
        assert!(!shown.contains(&"sound b.txt".to_owned()), "{shown:?}");
        assert!(shown.contains(&"sound a.txt".to_owned()), "{shown:?}");
        // Down to what must stay: the top hit and the web search.
        let mut least = lines.clone();
        fit(&mut least, 0.0, tall);
        assert_eq!(rows(&least), ["# Top Hit", "sound", "# Web", "web sound"]);
    }

    #[test]
    fn a_heading_leaves_with_its_last_row_and_fits_always_stop() {
        let lines = crowded();
        let mut fitted = lines.clone();
        // Room for one row less than the documents' two.
        fit(&mut fitted, tall(&lines) - 20.0 - 1.0, tall);
        let shown = rows(&fitted);
        assert!(!shown.contains(&"# Documents".to_owned()), "{shown:?}");
        assert!(shown.contains(&"# Folders".to_owned()), "{shown:?}");
        // No heading is ever left standing without a row.
        for room in (0..=tall(&lines) as i32).map(|r| r as f32) {
            let mut fitted = lines.clone();
            fit(&mut fitted, room, tall);
            for pair in fitted.windows(2) {
                assert!(
                    !(matches!(pair[0], Line::Heading(_)) && matches!(pair[1], Line::Heading(_))),
                    "{room}: {:?}",
                    rows(&fitted)
                );
            }
            assert!(!matches!(fitted.last(), Some(Line::Heading(_))));
        }
    }

    #[test]
    fn a_calculator_answer_and_the_clipboard_fit_too() {
        let mut entries = vec![entry("2 apps", Kind::App)];
        entries.push(entry("2 b.txt", Kind::File));
        let mut lines = find(&entries, "2*3", &HashMap::new(), Sources::ALL);
        assert_eq!(rows(&lines)[..2], ["# Calculator", "= 6"]);
        fit(&mut lines, 0.0, tall);
        assert_eq!(rows(&lines), ["# Calculator", "= 6", "# Web", "web 2*3"]);
        let mut clips = vec![Line::Heading(CLIPBOARD)];
        clips.extend((0..6).map(|n| Line::Hit(Hit::Clip(format!("c{n}")))));
        fit(&mut clips, 1.0 + 30.0, tall);
        assert_eq!(
            rows(&clips),
            ["# Clipboard History", "clip c0", "clip c1", "clip c2"]
        );
    }

    #[test]
    fn names_are_lowered_once_and_still_found_in_any_case() {
        let e = Entry::new("Visual Studio CODE", Kind::App, "t", "", "IDE;Editor");
        assert_eq!(e.lower, "visual studio code");
        assert_eq!(e.lower_keywords, "ide;editor");
        let found = find(
            [&e],
            "VSC".to_lowercase().as_str(),
            &HashMap::new(),
            Sources::ALL,
        );
        assert_eq!(hits(&found), ["Visual Studio CODE"]);
        let found = find([&e], "editor", &HashMap::new(), Sources::ALL);
        assert_eq!(hits(&found), ["Visual Studio CODE"]);
    }
}
