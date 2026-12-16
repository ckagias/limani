//! The apps the dock shows: the taskbar's own pinned list, in its order, followed by running
//! apps that aren't pinned. Windows belong to an app the way the taskbar groups them: by
//! app ID when the window or shortcut declares one, otherwise by executable.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IDataObject, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_BINARY,
    RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_Downloads, IShellItem, IShellItem2, IShellLinkW, IStartMenuPinnedList,
    KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_NOASYNC,
    SHCreateItemFromIDList, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHGetKnownFolderPath,
    SHGetNameFromIDList, SHQUERYRBINFO, SHQueryRecycleBinW, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
    ShellLink, StartMenuPin,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR, w};

use crate::dock_list::Kept;
use crate::running::{Window, file_name};

/// Starts `target` from Limani's own process.
fn execute(target: &Target, arguments: Option<&HSTRING>, wait: u32) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | wait,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if let Some(arguments) = arguments {
        info.lpParameters = PCWSTR(arguments.as_ptr());
    }
    let parsing;
    match target {
        Target::Pin(id_list) => {
            info.fMask |= SEE_MASK_IDLIST;
            info.lpIDList = id_list.as_ptr() as *mut _;
        }
        Target::Parsing(name) => {
            parsing = HSTRING::from(name);
            info.lpFile = PCWSTR(parsing.as_ptr());
        }
    }
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

/// The path or `::` name of the shell item `id_list` points at.
fn parsing_name(id_list: &[u8]) -> Option<HSTRING> {
    unsafe {
        let name =
            SHGetNameFromIDList(id_list.as_ptr().cast(), SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        let text = HSTRING::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0 as *const _));
        Some(text)
    }
}

pub const TASKBAND_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband");

#[derive(Clone)]
pub struct App {
    pub name: String,
    /// Lower-case app ID, when the shortcut or window declares one.
    pub aumid: Option<String>,
    /// Lower-case full path of the executable.
    pub exe: Option<String>,
    /// Lower-case executable file names whose windows belong to this app.
    pub exe_names: Vec<String>,
    pub target: Target,
    pub kind: Kind,
    /// The apps of a group, which owns their windows.
    pub members: Vec<App>,
}

/// Apps, and the two folders at the end of the dock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    App,
    Downloads,
    RecycleBin,
    /// A blank gap between icons; its key is kept as its name.
    Spacer,
    /// A folder added to the dock, which opens as a stack like Downloads.
    Stack,
    /// Opens Apps, every installed app, as on macOS.
    AllApps,
    /// A minimized window shown as a tile of its own past the divider; its target names it.
    Window,
    /// Several apps under one icon, which opens a grid of them.
    Group,
    /// Opens Windows' Start menu.
    Start,
}

/// What the name of an app of the Start menu's starts with, before its ID.
const START_APP: &str = r"shell:AppsFolder\";
/// The start of a window tile's key.
const WINDOW_TILE: &str = "::window:";
/// What clicking the app starts, and where its icon comes from.
#[derive(Clone)]
pub enum Target {
    /// A taskbar pin: a shell item, usually a shortcut or a Store app.
    Pin(Vec<u8>),
    /// A path or `shell:AppsFolder\<app id>` name.
    Parsing(String),
}

impl App {
    /// Identifies the app across refreshes, so icons are loaded only once.
    pub fn key(&self) -> String {
        match self.kind {
            Kind::Downloads => return "::downloads".into(),
            Kind::AllApps => return ALL_APPS_KEY.into(),
            Kind::Start => return START_KEY.into(),
            Kind::RecycleBin => return "::recycle-bin".into(),
            Kind::Spacer => return self.name.clone(),
            Kind::Window => {
                if let Target::Parsing(name) = &self.target {
                    return name.clone();
                }
            }
            Kind::Stack => {
                if let Target::Parsing(path) = &self.target {
                    return format!("::stack:{}", path.to_lowercase());
                }
            }
            Kind::Group => {
                if let Target::Parsing(key) = &self.target {
                    return key.clone();
                }
            }
            Kind::App => {}
        }
        self.aumid
            .clone()
            .or_else(|| self.exe.clone())
            .unwrap_or_else(|| self.name.to_lowercase())
    }

    /// Whether this is File Explorer, or another pin that opens in it.
    pub fn is_file_explorer(&self) -> bool {
        self.aumid.as_deref() == Some(EXPLORER_KEY)
            || self.exe_names.iter().any(|name| name == "explorer.exe")
    }

    pub fn owns(&self, window: &Window) -> bool {
        if self.kind == Kind::Group {
            return self.members.iter().any(|app| app.owns(window));
        }
        if let (Some(mine), Some(theirs)) = (&self.aumid, &window.aumid) {
            return mine == theirs;
        }
        if self.exe.is_some() && self.exe == window.exe {
            return true;
        }
        window
            .exe_name
            .as_ref()
            .is_some_and(|name| self.exe_names.contains(name))
    }

    pub fn shell_item(&self) -> Option<IShellItem> {
        if self.kind == Kind::Window {
            return None;
        }
        unsafe {
            match &self.target {
                Target::Pin(id_list) => {
                    SHCreateItemFromIDList(id_list.as_ptr().cast::<ITEMIDLIST>()).ok()
                }
                // An empty name would mean the desktop.
                Target::Parsing(name) if name.is_empty() => None,
                Target::Parsing(name) => {
                    SHCreateItemFromParsingName(&HSTRING::from(name), None).ok()
                }
            }
        }
    }

    pub fn launch(&self) {
        self.launch_with(None);
    }

    /// Opens `data`'s files in the app. Returns whether it did.
    pub fn open_files(&self, data: &IDataObject) -> bool {
        // Store apps take them this way too: Windows passes the arguments on.
        let files = crate::drop::files(data);
        if files.is_empty() {
            return false;
        }
        let arguments: Vec<String> = files.iter().map(|f| quoted(f)).collect();
        self.launch_with(Some(&arguments.join(" ")));
        true
    }

    /// Starts the app, passing it `arguments` if given.
    fn launch_with(&self, arguments: Option<&str>) {
        let arguments = arguments.map(HSTRING::from);
        let name = match &self.target {
            Target::Parsing(name) => Some(HSTRING::from(name)),
            // Store apps and the like have no path; they open by their ID list, below.
            Target::Pin(id_list) => {
                parsing_name(id_list).filter(|n| !n.starts_with(&[b':' as u16]))
            }
        };
        let target = self.target.clone();
        match name {
            // The thread the fallback runs on ends at once, so it waits for the launch.
            Some(name) => crate::launch::open(name, arguments.clone(), None, move || {
                execute(&target, arguments.as_ref(), SEE_MASK_NOASYNC)
            }),
            None => execute(&target, arguments.as_ref(), 0),
        }
    }

    /// A blank gap in the dock, known by `key`.
    pub fn spacer(key: &str) -> App {
        App {
            members: Vec::new(),
            name: key.to_owned(),
            aumid: None,
            exe: None,
            exe_names: Vec::new(),
            target: Target::Parsing(String::new()),
            kind: Kind::Spacer,
        }
    }

    /// A group of `members`, known by its key, `::group:` and the id.
    pub fn group(key: &str, name: &str, members: Vec<App>) -> App {
        App {
            members,
            name: name.to_owned(),
            aumid: None,
            exe: None,
            exe_names: Vec::new(),
            target: Target::Parsing(key.to_owned()),
            kind: Kind::Group,
        }
    }

    /// A tile for minimized `window`, named by its title.
    pub fn window_tile(window: HWND, title: String) -> App {
        App {
            members: Vec::new(),
            name: title,
            aumid: None,
            exe: None,
            exe_names: Vec::new(),
            target: Target::Parsing(format!("{WINDOW_TILE}{}", window.0 as usize)),
            kind: Kind::Window,
        }
    }

    /// The window a tile stands for.
    pub fn tile_window(&self) -> Option<HWND> {
        let Target::Parsing(name) = &self.target else {
            return None;
        };
        let raw: usize = name.strip_prefix(WINDOW_TILE)?.parse().ok()?;
        (self.kind == Kind::Window).then_some(HWND(raw as _))
    }

    /// An app kept in the dock that isn't pinned to the taskbar.
    pub fn from_kept(kept: &Kept) -> App {
        App {
            members: Vec::new(),
            name: kept.name.clone(),
            aumid: kept.aumid.clone(),
            exe: kept.exe.clone(),
            exe_names: kept
                .exe
                .as_deref()
                .and_then(file_name)
                .into_iter()
                .collect(),
            target: Target::Parsing(kept.target.clone()),
            kind: Kind::App,
        }
    }

    /// An app of the Start menu's: `target` is its `shell:AppsFolder\<id>` name.
    pub fn from_start(name: &str, target: &str) -> App {
        let item: Option<IShellItem2> =
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(target), None).ok() };
        let program = item.and_then(|item| unsafe {
            let path = item.GetString(&PKEY_Link_TargetParsingPath).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0 as *const _));
            text
        });
        Self::from_start_parts(name, target, program.as_deref())
    }

    fn from_start_parts(name: &str, target: &str, program: Option<&str>) -> App {
        let id = target
            .strip_prefix(START_APP)
            .unwrap_or(target)
            .to_lowercase();
        // A shortcut can lead to something that isn't a program.
        let exe = program
            .map(str::to_lowercase)
            .filter(|path| path.ends_with(".exe"));
        Self::from_kept(&Kept {
            name: name.to_owned(),
            target: target.to_owned(),
            // For a program without an app ID of its own, Windows makes one of its path, which
            // its windows don't have.
            aumid: (exe.is_none() || !id.contains('\\')).then_some(id),
            exe,
        })
    }

    /// Whether `other`, an app in the Dock, is this app of the Start menu's.
    pub fn is_same(&self, other: &App) -> bool {
        if other.kind != Kind::App {
            return false;
        }
        match (&self.aumid, &other.aumid) {
            (Some(mine), Some(theirs)) => mine == theirs,
            // A shortcut with arguments, such as a command prompt that sets something up:
            // the program alone isn't the same thing.
            (Some(mine), None) if mine.starts_with("microsoft.autogenerated") => false,
            _ => self.exe.is_some() && self.exe == other.exe,
        }
    }

    /// What the dock stores to keep this app. Pins and folders are kept already.
    pub fn to_kept(&self) -> Option<Kept> {
        let Target::Parsing(target) = &self.target else {
            return None;
        };
        (self.kind == Kind::App && !target.is_empty()).then(|| Kept {
            name: self.name.clone(),
            target: target.clone(),
            aumid: self.aumid.clone(),
            exe: self.exe.clone(),
        })
    }

    /// The file to show in File Explorer for "Show in File Explorer", if the app has one.
    pub fn file(&self) -> Option<String> {
        if let Some(exe) = &self.exe {
            return Some(exe.clone());
        }
        match &self.target {
            Target::Parsing(name) if !name.starts_with("shell:") => Some(name.clone()),
            _ => None,
        }
    }

    /// An app for running windows that match no pin, named and launched like the taskbar
    /// would: through its app ID if Windows knows it, otherwise through its executable.
    pub fn unpinned(window: &Window) -> App {
        let by_id = window.aumid.as_ref().and_then(|id| {
            let name = format!(r"shell:AppsFolder\{id}");
            let item: IShellItem =
                unsafe { SHCreateItemFromParsingName(&HSTRING::from(&name), None).ok()? };
            Some((
                Target::Parsing(name),
                display_name(&item, SIGDN_NORMALDISPLAY),
            ))
        });
        let (target, name) = by_id.unwrap_or_else(|| {
            let exe = window.exe.clone().unwrap_or_default();
            // Named as the taskbar names it: by the program's own description.
            let name = program_description(&exe).or_else(|| {
                window
                    .exe_name
                    .as_deref()
                    .map(|name| name.strip_suffix(".exe").unwrap_or(name).to_owned())
            });
            (Target::Parsing(exe), name)
        });
        App {
            members: Vec::new(),
            name: name.unwrap_or_default(),
            aumid: window.aumid.clone(),
            exe: window.exe.clone(),
            exe_names: window.exe_name.iter().cloned().collect(),
            target,
            kind: Kind::App,
        }
    }
}

/// The Apps icon's key in the Dock's order.
pub const ALL_APPS_KEY: &str = "::apps";

/// The Apps icon in the Dock, which opens every installed app.
pub fn all_apps() -> App {
    App {
        members: Vec::new(),
        name: "Apps".to_owned(),
        aumid: None,
        exe: None,
        exe_names: Vec::new(),
        target: Target::Parsing(String::new()),
        kind: Kind::AllApps,
    }
}

/// File Explorer's key. It's never unpinned from the taskbar: when it is, Windows empties
/// Quick access's pinned folders and forgets the recent ones.
pub const EXPLORER_KEY: &str = "microsoft.windows.explorer";

/// The Start icon's key in the Dock's order.
pub const START_KEY: &str = "::start";

/// The Start icon in the Dock, which opens Windows' Start menu.
pub fn start_menu() -> App {
    App {
        name: "Start".to_owned(),
        kind: Kind::Start,
        ..all_apps()
    }
}

/// The groups that have apps among `pool`, as icons for the dock, and the keys of all the
/// apps that are in a group, which the dock leaves out so they show only in it. A group's
/// apps that aren't in the pool (a pin the taskbar has lost, say) are left out of it, and a
/// group with none is dropped.
pub fn grouped(groups: &[crate::dock_list::Group], pool: &[App]) -> (Vec<App>, Vec<String>) {
    let mut icons = Vec::new();
    let mut inside = Vec::new();
    for group in groups {
        let members: Vec<App> = group
            .members
            .iter()
            .filter(|key| !inside.contains(*key))
            .filter_map(|key| pool.iter().find(|app| app.key() == *key))
            .cloned()
            .collect();
        if members.is_empty() {
            continue;
        }
        inside.extend(members.iter().map(App::key));
        icons.push(App::group(&group.key(), &group.name, members));
    }
    (icons, inside)
}

/// The taskbar's pinned apps, in taskbar order.
pub fn pinned() -> Vec<App> {
    pin_id_lists(&read_favorites())
        .into_iter()
        .filter_map(pinned_app)
        .collect()
}

/// Pins followed by every running app that isn't pinned, in the order of `unpinned_order`
/// (keys of apps seen running before, oldest first). New ones are appended to that order.
pub fn arrange(pins: &[App], windows: &[Window], unpinned_order: &mut Vec<String>) -> Vec<App> {
    let mut extra: Vec<App> = Vec::new();
    for window in windows {
        if pins.iter().any(|pin| pin.owns(window)) || extra.iter().any(|app| app.owns(window)) {
            continue;
        }
        extra.push(App::unpinned(window));
    }
    unpinned_order.retain(|key| extra.iter().any(|app| &app.key() == key));
    for app in &extra {
        if !unpinned_order.contains(&app.key()) {
            unpinned_order.push(app.key());
        }
    }
    extra.sort_by_key(|app| unpinned_order.iter().position(|key| *key == app.key()));

    let mut apps = pins.to_vec();
    apps.extend(extra);
    apps
}

/// A folder or other shell place in the dock, named as File Explorer names it.
fn folder(parsing: String, kind: Kind, fallback: &str) -> App {
    let item: Option<IShellItem> =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(&parsing), None).ok() };
    let name = item
        .and_then(|item| display_name(&item, SIGDN_NORMALDISPLAY))
        .unwrap_or_else(|| fallback.to_owned());
    App {
        members: Vec::new(),
        name,
        aumid: None,
        exe: None,
        exe_names: Vec::new(),
        target: Target::Parsing(parsing),
        kind,
    }
}

/// A folder added to the dock as a stack.
pub fn stack(path: &str) -> App {
    let fallback = path.rsplit('\\').next().unwrap_or(path).to_owned();
    folder(path.to_owned(), Kind::Stack, &fallback)
}

/// The Downloads folder and the Recycle Bin, which close the dock as on macOS.
pub fn folders() -> Vec<App> {
    let downloads = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) }
        .ok()
        .and_then(|path| {
            let text = unsafe { path.to_string() }.ok();
            unsafe { CoTaskMemFree(Some(path.0 as *const _)) };
            text
        });
    let mut folders = Vec::new();
    if let Some(path) = downloads {
        folders.push(folder(path, Kind::Downloads, "Downloads"));
    }
    folders.push(folder(
        "shell:RecycleBinFolder".to_owned(),
        Kind::RecycleBin,
        "Recycle Bin",
    ));
    folders
}

/// Whether the Recycle Bin holds anything, which changes its icon.
pub fn recycle_bin_full() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.is_ok() && info.i64NumItems > 0
}

/// Unpins `pin`, one of [`pinned`], from the taskbar. [`PinWatch`] signals once it's gone.
/// Call it with nothing borrowed: the shell may send messages meanwhile.
pub fn unpin(pin: &App) -> windows::core::Result<()> {
    let Target::Pin(id_list) = &pin.target else {
        return Ok(());
    };
    unsafe {
        let item: IShellItem = SHCreateItemFromIDList(id_list.as_ptr().cast::<ITEMIDLIST>())?;
        let pins: IStartMenuPinnedList =
            CoCreateInstance(&StartMenuPin, None, CLSCTX_INPROC_SERVER)?;
        pins.RemoveFromList(&item)
    }
}

/// Signals an event whenever the taskbar's pin list changes, so pinning or unpinning an app
/// anywhere (Start, a jump list, File Explorer) shows up in the dock straight away.
pub struct PinWatch {
    key: HKEY,
    pub event: HANDLE,
}

impl PinWatch {
    pub fn new() -> Option<Self> {
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, TASKBAND_KEY, None, KEY_NOTIFY, &mut key)
                .ok()
                .ok()?;
            let event = CreateEventW(None, false, false, None).ok()?;
            let watch = Self { key, event };
            watch.arm();
            Some(watch)
        }
    }

    /// Asks for the next change. Each notification fires once, so this runs after every one.
    pub fn arm(&self) {
        unsafe {
            let _ = RegNotifyChangeKeyValue(
                self.key,
                false,
                REG_NOTIFY_CHANGE_LAST_SET,
                Some(self.event),
                true,
            );
        }
    }
}

impl Drop for PinWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

fn read_favorites() -> Vec<u8> {
    unsafe {
        let mut size = 0u32;
        let found = RegGetValueW(
            HKEY_CURRENT_USER,
            TASKBAND_KEY,
            w!("Favorites"),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        );
        if found.is_err() || size == 0 {
            return Vec::new();
        }
        let mut data = vec![0u8; size as usize];
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            TASKBAND_KEY,
            w!("Favorites"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if read.is_err() {
            return Vec::new();
        }
        data.truncate(size as usize);
        data
    }
}

/// The pin list is a run of entries: a type byte, a 4-byte length, then that many bytes
/// holding a shell item ID list. Anything that doesn't parse ends the list.
fn pin_id_lists(data: &[u8]) -> Vec<Vec<u8>> {
    let mut lists = Vec::new();
    let mut pos = 0;
    while let Some(header) = data.get(pos..pos + 5) {
        let len = u32::from_le_bytes([header[1], header[2], header[3], header[4]]) as usize;
        let start = pos + 5;
        let Some(entry) = data.get(start..start + len) else {
            break;
        };
        let Some(id_list_len) = id_list_len(entry) else {
            break;
        };
        lists.push(entry[..id_list_len].to_vec());
        pos = start + len;
    }
    lists
}

/// Length of the ID list at the start of `bytes`, including its 2-byte terminator.
fn id_list_len(bytes: &[u8]) -> Option<usize> {
    let mut pos = 0;
    loop {
        let size = u16::from_le_bytes([*bytes.get(pos)?, *bytes.get(pos + 1)?]) as usize;
        if size == 0 {
            return Some(pos + 2);
        }
        if size < 2 {
            return None;
        }
        pos += size;
    }
}

fn pinned_app(id_list: Vec<u8>) -> Option<App> {
    let item: IShellItem =
        unsafe { SHCreateItemFromIDList(id_list.as_ptr().cast::<ITEMIDLIST>()).ok()? };
    let name = display_name(&item, SIGDN_NORMALDISPLAY).unwrap_or_default();
    let mut app = App {
        members: Vec::new(),
        name,
        aumid: None,
        exe: None,
        exe_names: Vec::new(),
        target: Target::Pin(id_list),
        kind: Kind::App,
    };
    match display_name(&item, SIGDN_FILESYSPATH) {
        Some(path) if path.to_lowercase().ends_with(".lnk") => read_shortcut(&path, &mut app),
        Some(path) => {
            app.exe = Some(path.to_lowercase());
            app.exe_names.extend(file_name(&path));
        }
        // Store apps and other items that aren't files: their name in the Apps folder is
        // their app ID.
        None => {
            app.aumid = display_name(&item, SIGDN_PARENTRELATIVEPARSING).map(|id| id.to_lowercase())
        }
    }
    Some(app)
}

/// `path` in quotes, as one argument of a command line. A backslash before the closing quote,
/// as in a drive's `C:\`, is doubled: alone, it would make the quote part of the path.
fn quoted(path: &str) -> String {
    let slashes = path.len() - path.trim_end_matches('\\').len();
    format!("\"{path}{}\"", &path[path.len() - slashes..])
}

/// Reads the app ID, target and launch arguments of a pinned shortcut. Apps that launch
/// through an updater, like Discord's `Update.exe --processStart Discord.exe`, name the real
/// app in the arguments. Shortcuts with no file target point at shell folders, which open in
/// File Explorer.
fn read_shortcut(path: &str, app: &mut App) {
    let Ok(link) =
        (unsafe { CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) })
    else {
        return;
    };
    let loaded = link
        .cast::<IPersistFile>()
        .and_then(|file| unsafe { file.Load(&HSTRING::from(path), STGM_READ) });
    if loaded.is_err() {
        return;
    }
    if let Ok(store) = link.cast::<IPropertyStore>() {
        app.aumid = string_property(&store);
    }

    let mut buffer = [0u16; 1024];
    unsafe {
        let _ = link.GetArguments(&mut buffer);
    }
    app.exe_names.extend(process_start(&from_wide(&buffer)));

    let mut buffer = [0u16; 1024];
    unsafe {
        let _ = link.GetPath(&mut buffer, std::ptr::null_mut(), 0);
    }
    let target = from_wide(&buffer);
    if target.trim().is_empty() {
        app.exe_names.push("explorer.exe".to_owned());
    } else {
        app.exe = Some(target.to_lowercase());
        app.exe_names.extend(file_name(&target));
    }
}

pub fn string_property(store: &IPropertyStore) -> Option<String> {
    unsafe {
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let result = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        result
            .map(|id| id.trim().to_lowercase())
            .filter(|id| !id.is_empty())
    }
}

/// The description a program file carries, such as "Character Map" for charmap.exe.
pub fn program_description(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let path = HSTRING::from(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let block = data.as_ptr().cast();
        // The language and code page the strings are stored under.
        let mut pointer = std::ptr::null_mut();
        let mut len = 0;
        if !VerQueryValueW(
            block,
            w!(r"\VarFileInfo\Translation"),
            &mut pointer,
            &mut len,
        )
        .as_bool()
            || len < 4
        {
            return None;
        }
        let language = *(pointer as *const u16);
        let code_page = *(pointer as *const u16).add(1);
        let query = HSTRING::from(format!(
            r"\StringFileInfo\{language:04x}{code_page:04x}\FileDescription"
        ));
        if !VerQueryValueW(block, &query, &mut pointer, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = std::slice::from_raw_parts(pointer as *const u16, len as usize);
        let description = from_wide(text).trim().to_owned();
        (!description.is_empty()).then_some(description)
    }
}

pub fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let name = item.GetDisplayName(kind).ok()?;
        let result = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        result
    }
}

fn from_wide(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

fn process_start(arguments: &str) -> Option<String> {
    let mut words = arguments.split_whitespace();
    words.find(|w| w.eq_ignore_ascii_case("--processStart"))?;
    file_name(words.next()?.trim_matches('"'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        App::from_kept(&Kept {
            name: name.into(),
            target: name.into(),
            aumid: Some(name.into()),
            exe: None,
        })
    }

    fn group(id: &str, members: &[&str]) -> crate::dock_list::Group {
        crate::dock_list::Group {
            id: id.into(),
            name: format!("Group {id}"),
            members: members.iter().map(|m| m.to_string()).collect(),
        }
    }

    #[test]
    fn a_group_holds_its_apps_and_leaves_them_out_of_the_dock() {
        let pool = [app("a"), app("b"), app("c")];
        let (groups, inside) = grouped(&[group("1", &["c", "a", "gone"])], &pool);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key(), "::group:1");
        assert_eq!(groups[0].kind, Kind::Group);
        let names: Vec<_> = groups[0].members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["c", "a"]);
        assert_eq!(inside, ["c", "a"]);
    }

    #[test]
    fn a_group_with_none_of_its_apps_left_shows_nothing() {
        let (groups, inside) = grouped(&[group("1", &["gone"])], &[app("a")]);
        assert!(groups.is_empty() && inside.is_empty());
    }

    #[test]
    fn an_app_is_in_the_first_group_that_names_it() {
        let pool = [app("a"), app("b")];
        let (groups, _) = grouped(&[group("1", &["a"]), group("2", &["a", "b"])], &pool);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].members.len(), 1);
        assert_eq!(groups[1].members[0].name, "b");
    }

    #[test]
    fn start_menu_apps_are_known_in_the_dock() {
        let exe = r"C:\Apps\Editor\Editor.exe";
        let app = |id: &str, exe| App::from_start_parts("x", &format!("{START_APP}{id}"), exe);
        let dock = |aumid: Option<&str>, exe: Option<&str>| {
            App::from_kept(&Kept {
                name: "x".into(),
                target: "x".into(),
                aumid: aumid.map(str::to_lowercase),
                exe: exe.map(str::to_lowercase),
            })
        };
        // A Store app, by its ID.
        let store = app("A.Photos_x!App", None);
        assert!(store.is_same(&dock(Some("A.Photos_x!App"), None)));
        assert!(!store.is_same(&dock(None, Some(exe))));
        // One with an ID made of its path, by its program.
        let program = app(r"{6D809377}\Editor\Editor.exe", Some(exe));
        assert_eq!(program.aumid, None);
        assert_eq!(program.key(), exe.to_lowercase());
        assert!(program.is_same(&dock(None, Some(exe))));
        // One with an ID of its own, by either.
        let own = app("Vendor.Editor", Some(exe));
        assert!(own.is_same(&dock(Some("Vendor.Editor"), None)));
        assert!(own.is_same(&dock(None, Some(exe))));
        assert!(!own.is_same(&dock(Some("Other"), Some(exe))));
        // A shortcut with arguments isn't the bare program.
        let shortcut = app("Microsoft.AutoGenerated.{1}", Some(exe));
        assert!(!shortcut.is_same(&dock(None, Some(exe))));
        assert!(!own.is_same(&App::spacer("::spacer-1")));
    }

    #[test]
    #[ignore = "lists this PC's apps: run with --nocapture"]
    fn try_real_start_menu_apps() {
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
        }
        let pins = pinned();
        let apps = crate::search_sources::apps();
        let apps: Vec<App> = apps
            .iter()
            .map(|entry| App::from_start(&entry.name, &entry.target))
            .collect();
        for app in &apps {
            println!("{} | {:?} | {:?}", app.name, app.aumid, app.exe);
        }
        for pin in &pins {
            let found: Vec<&str> = apps
                .iter()
                .filter(|app| app.is_same(pin))
                .map(|app| app.name.as_str())
                .collect();
            println!("pin {} {:?} {:?}: {found:?}", pin.name, pin.aumid, pin.exe);
        }
    }

    #[test]
    fn a_dropped_drive_stays_one_argument() {
        assert_eq!(quoted(r"C:\a b\c.txt"), r#""C:\a b\c.txt""#);
        assert_eq!(quoted(r"C:\"), r#""C:\\""#);
    }

    #[test]
    fn programs_are_named_by_their_description() {
        assert_eq!(
            program_description(r"C:\Windows\System32\charmap.exe").as_deref(),
            Some("Character Map")
        );
        assert_eq!(program_description(r"C:\no such\program.exe"), None);
        assert_eq!(program_description(""), None);
    }

    #[test]
    fn finds_the_app_an_updater_starts() {
        assert_eq!(
            process_start("--processStart Discord.exe").as_deref(),
            Some("discord.exe")
        );
        assert_eq!(
            process_start(r#"--processStart "Slack.exe" --flag"#).as_deref(),
            Some("slack.exe")
        );
        assert_eq!(process_start("--source-shortcut-location=taskbar"), None);
    }

    #[test]
    fn splits_the_pin_list_into_id_lists() {
        // Two entries, each a type byte, a length, and an ID list of one 4-byte item plus
        // its terminator, followed by a trailing byte that ends the list.
        let entry = [0u8, 7, 0, 0, 0, 4, 0, 0xAB, 0xCD, 0, 0, 0xEE];
        let mut data = entry.to_vec();
        data.extend_from_slice(&entry);
        data.push(0xFF);
        let lists = pin_id_lists(&data);
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0], vec![4, 0, 0xAB, 0xCD, 0, 0]);
    }

    /// Prints what the dock sees on this machine: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn show_taskbar_apps() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let pins = pinned();
        for app in &pins {
            println!(
                "PIN  {:<22} aumid={:?} exe={:?} names={:?}",
                app.name, app.aumid, app.exe, app.exe_names
            );
        }
        let windows = crate::running::taskbar_windows(false);
        for window in &windows {
            println!(
                "WIN  aumid={:?} exe={:?} -> {:?}",
                window.aumid,
                window.exe_name,
                pins.iter().find(|p| p.owns(window)).map(|p| &p.name)
            );
        }
        let mut order = Vec::new();
        for app in arrange(&pins, &windows, &mut order) {
            println!("DOCK {}", app.name);
        }
    }
}
