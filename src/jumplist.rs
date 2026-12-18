//! An app's jump list, as the taskbar shows it on right-click: the items pinned to it, its own
//! categories (a browser's "Most visited", VS Code's recent folders), its recent or frequent
//! files, and its tasks ("New window").
//!
//! Windows has no public way to read another app's jump list; only the taskbar does, through
//! shell interfaces it doesn't document: `IApplicationResolver` names the app the list is filed
//! under, `IAutomaticDestinationList` holds its pinned, recent and frequent items, and the
//! reading side of `ICustomDestinationList` holds what the app wrote itself. Their layouts have
//! stayed the same since Windows 10 (10547); Open-Shell and taskbar tools rely on them. If a
//! Windows build changes them, nothing is found and the menu just has its own items.
//!
//! Called on the Dock's thread, which has COM.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::io::Read;

use tiny_skia::Pixmap;
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_IsDestListSeparator, PKEY_Link_Arguments, PKEY_Title,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream, STREAM_SEEK_SET,
};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    CMF_DEFAULTONLY, CMINVOKECOMMANDINFO, DestinationList, IContextMenu, IShellItem, IShellLinkW,
    SEE_MASK_FLAG_LOG_USAGE, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHCreateItemFromIDList,
    SHCreateMemStream, SHDefExtractIconW, SHELLEXECUTEINFOW, SHGetIDListFromObject,
    SHLoadIndirectString, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH,
    SIGDN_NORMALDISPLAY, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyIcon, DestroyMenu, DestroyWindow, GET_MENU_DEFAULT_ITEM_FLAGS,
    GetMenuDefaultItem, HICON, SW_SHOWNORMAL,
};
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCSTR, PCWSTR, PWSTR};

use crate::apps::{App, Target};

/// Recent, frequent and the app's own items together, as many as the taskbar shows by
/// default. Pinned items and tasks are all shown.
const MAX_ITEMS: usize = 10;
/// The longest name shown, in characters, before it's cut with an ellipsis.
const MAX_LABEL: usize = 48;
const EXPLORER_APP_ID: &str = "Microsoft.Windows.Explorer";

const CLSID_APPLICATION_RESOLVER: GUID = GUID::from_u128(0x660b90c8_73a9_4b58_8cae_355b7f55341b);
const CLSID_AUTOMATIC_DESTINATION_LIST: GUID =
    GUID::from_u128(0xf0ae1542_f497_484b_a175_a20db09144ba);
/// The custom list's reading interface changed its IID within Windows 10 (10240, then 10547)
/// but kept its layout; the object is asked for each.
const IID_CUSTOM_LISTS: [GUID; 2] = [
    GUID::from_u128(0x507101cd_f6ad_46c8_8e20_eeb9e6bac47f),
    GUID::from_u128(0xfebd543d_1f7b_4b38_940b_5933bd2cb21b),
];

#[windows_core::interface("de25675a-72de-44b4-9373-05170450c140")]
unsafe trait IApplicationResolver: IUnknown {
    fn GetAppIDForShortcut(&self, item: *mut c_void, app_id: *mut PWSTR) -> HRESULT;
    fn GetAppIDForShortcutObject(
        &self,
        link: *mut c_void,
        item: *mut c_void,
        app_id: *mut PWSTR,
    ) -> HRESULT;
    fn GetAppIDForWindow(
        &self,
        hwnd: HWND,
        app_id: *mut PWSTR,
        pinning_prevented: *mut BOOL,
        explicit: *mut BOOL,
        embedded_shortcut_valid: *mut BOOL,
    ) -> HRESULT;
}

#[windows_core::interface("e9c5ef8d-fd41-4f72-ba87-eb03bad5817c")]
unsafe trait IAutomaticDestinationList: IUnknown {
    fn Initialize(&self, app_id: PCWSTR, link: PCWSTR, reserved: PCWSTR) -> HRESULT;
    fn HasList(&self, has: *mut BOOL) -> HRESULT;
    fn GetList(
        &self,
        kind: i32,
        max: u32,
        flags: u32,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> HRESULT;
}

#[windows_core::interface("507101cd-f6ad-46c8-8e20-eeb9e6bac47f")]
unsafe trait ICustomList: IUnknown {
    fn SetMinItems(&self) -> HRESULT;
    fn SetApplicationID(&self, app_id: PCWSTR) -> HRESULT;
    fn GetSlotCount(&self) -> HRESULT;
    fn GetCategoryCount(&self, count: *mut u32) -> HRESULT;
    fn GetCategory(&self, index: u32, flags: i32, category: *mut Category) -> HRESULT;
    fn DeleteCategory(&self) -> HRESULT;
    fn EnumerateCategoryDestinations(
        &self,
        index: u32,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> HRESULT;
}

#[repr(C)]
#[derive(Default)]
struct Category {
    kind: i32,
    /// The name of an app's own category, or which known category it is.
    name_or_known: usize,
    count: i32,
    reserved: [i32; 10],
}

const CATEGORY_CUSTOM: i32 = 0;
const CATEGORY_KNOWN: i32 = 1;
const CATEGORY_TASKS: i32 = 2;
const KNOWN_FREQUENT: i32 = 1;
const KNOWN_RECENT: i32 = 2;
const LIST_PINNED: i32 = 0;
const LIST_RECENT: i32 = 1;
const LIST_FREQUENT: i32 = 2;

/// One part of a jump list, under its heading.
pub struct Group {
    pub title: String,
    pub entries: Vec<Entry>,
}

pub enum Entry {
    Item {
        label: String,
        icon: Option<Pixmap>,
        opens: Opens,
    },
    /// Between an app's tasks.
    Separator,
}

/// What an entry opens.
pub enum Opens {
    /// A file or folder, opened in the app the list belongs to.
    Item(IShellItem),
    /// A shortcut the app wrote: a task, or most of its own categories' items.
    Link(IShellLinkW),
}

/// The jump list of `app`, whose open windows are `windows`, with icons `icon` pixels square.
/// A window can name the list it belongs to at run time, so each is asked until one has a list.
pub fn for_app(app: &App, windows: &[HWND], icon: u32) -> Vec<Group> {
    let mut tried = Vec::new();
    let windows = windows.iter().take(6).copied().map(Some);
    for window in std::iter::once(None).chain(windows) {
        let Some(id) = app_id(app, window) else {
            continue;
        };
        if tried.contains(&id) {
            continue;
        }
        let groups = read(&id, icon);
        if !groups.is_empty() {
            return groups;
        }
        tried.push(id);
    }
    Vec::new()
}

/// The name Windows files `app`'s jump list under, worked out as the taskbar does: from its
/// open `window` when given, else from its shortcut or program.
fn app_id(app: &App, window: Option<HWND>) -> Option<String> {
    let resolver: IApplicationResolver = unsafe {
        CoCreateInstance::<_, IUnknown>(&CLSID_APPLICATION_RESOLVER, None, CLSCTX_INPROC_SERVER)
            .ok()?
            .cast()
            .ok()?
    };
    let mut id = PWSTR::null();
    if let Some(hwnd) = window {
        let (mut prevented, mut explicit, mut embedded) =
            (BOOL::default(), BOOL::default(), BOOL::default());
        let found = unsafe {
            resolver.GetAppIDForWindow(hwnd, &mut id, &mut prevented, &mut explicit, &mut embedded)
        };
        return if found.is_ok() { take(id) } else { None };
    }
    if let Target::Parsing(name) = &app.target
        && let Some(store_app) = name.strip_prefix(r"shell:AppsFolder\")
    {
        return Some(store_app.to_owned());
    }
    if app.exe.as_deref().is_some_and(is_explorer) {
        // File Explorer files its list under its own name, not its program's.
        return Some(EXPLORER_APP_ID.to_owned());
    }
    let item = app.shell_item()?;
    let link = item_path(&item).is_some_and(|path| path.to_lowercase().ends_with(".lnk"));
    unsafe {
        if link || matches!(app.target, Target::Pin(_)) {
            // A pin is a shortcut, which can name the app itself (a browser's does).
            if resolver.GetAppIDForShortcut(item.as_raw(), &mut id).is_ok() {
                return take(id);
            }
        }
        // A program without a shortcut, through one made for it in memory.
        let exe = app.exe.as_ref()?;
        let shortcut: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shortcut.SetPath(&HSTRING::from(exe.as_str())).ok()?;
        resolver
            .GetAppIDForShortcutObject(shortcut.as_raw(), item.as_raw(), &mut id)
            .ok()
            .ok()?;
    }
    take(id)
}

fn is_explorer(exe: &str) -> bool {
    std::env::var("WINDIR")
        .is_ok_and(|windir| exe.eq_ignore_ascii_case(&format!(r"{windir}\explorer.exe")))
}

/// The jump list filed under `id`, in the taskbar's order: pinned items, the app's categories
/// (its own, recent, frequent), then its tasks. Empty groups are left out.
fn read(id: &str, icon: u32) -> Vec<Group> {
    let id = HSTRING::from(id);
    let automatic = automatic_list(&id);
    let custom = custom_list(&id);
    let mut groups = Vec::new();
    // Each item shown once: one pinned also stays in the recent list.
    let mut seen = Vec::new();

    let pinned = automatic
        .as_ref()
        .map(|list| automatic_entries(list, LIST_PINNED, icon))
        .unwrap_or_default();
    add(&mut groups, "Pinned", pinned, usize::MAX, &mut seen);

    let mut tasks = None;
    let count = custom.as_ref().map_or(0, |list| {
        let mut count = 0;
        unsafe { list.GetCategoryCount(&mut count) }
            .ok()
            .map_or(0, |()| count)
    });
    for index in 0..count {
        let Some(list) = &custom else { break };
        let room = MAX_ITEMS.saturating_sub(shown(&groups));
        let mut category = Category::default();
        if unsafe { list.GetCategory(index, 1, &mut category) }.is_err() {
            continue;
        }
        match category.kind {
            CATEGORY_CUSTOM => {
                // The app's own category: the union holds its name, ours to free.
                let Some(name) = take(PWSTR(category.name_or_known as *mut u16)) else {
                    continue;
                };
                let entries = destinations(list, index, false, icon);
                add(&mut groups, &indirect(&name), entries, room, &mut seen);
            }
            CATEGORY_KNOWN => {
                let (title, kind) = match category.name_or_known as u32 as i32 {
                    KNOWN_FREQUENT => ("Frequent", LIST_FREQUENT),
                    KNOWN_RECENT => ("Recent", LIST_RECENT),
                    _ => continue,
                };
                let entries = automatic
                    .as_ref()
                    .map(|list| automatic_entries(list, kind, icon))
                    .unwrap_or_default();
                add(&mut groups, title, entries, room, &mut seen);
            }
            CATEGORY_TASKS if tasks.is_none() => tasks = Some(index),
            _ => {}
        }
    }
    // An app that wrote no list of its own gets its recent items.
    if count == 0 {
        let room = MAX_ITEMS.saturating_sub(shown(&groups));
        let entries = automatic
            .as_ref()
            .map(|list| automatic_entries(list, LIST_RECENT, icon))
            .unwrap_or_default();
        add(&mut groups, "Recent", entries, room, &mut seen);
    }
    if let (Some(list), Some(index)) = (&custom, tasks) {
        let entries = destinations(list, index, true, icon);
        add(&mut groups, "Tasks", entries, usize::MAX, &mut Vec::new());
    }
    groups
}

/// Items in groups that count towards [`MAX_ITEMS`].
fn shown(groups: &[Group]) -> usize {
    groups
        .iter()
        .filter(|group| group.title != "Pinned")
        .map(|group| group.entries.len())
        .sum()
}

/// Adds the entries not shown yet, up to `room`, as a group under `title` if any are left.
fn add(
    groups: &mut Vec<Group>,
    title: &str,
    entries: Vec<(String, Entry)>,
    room: usize,
    seen: &mut Vec<String>,
) {
    let mut kept: Vec<Entry> = Vec::new();
    for (key, entry) in entries {
        if kept
            .iter()
            .filter(|e| matches!(e, Entry::Item { .. }))
            .count()
            >= room
        {
            break;
        }
        if !key.is_empty() {
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
        }
        // A separator never starts or doubles a group.
        let after_separator = kept
            .last()
            .is_none_or(|last| matches!(last, Entry::Separator));
        if matches!(entry, Entry::Separator) && after_separator {
            continue;
        }
        kept.push(entry);
    }
    if matches!(kept.last(), Some(Entry::Separator)) {
        kept.pop();
    }
    if !kept.is_empty() {
        groups.push(Group {
            title: title.to_owned(),
            entries: kept,
        });
    }
}

fn automatic_list(id: &HSTRING) -> Option<IAutomaticDestinationList> {
    unsafe {
        let list: IAutomaticDestinationList = CoCreateInstance::<_, IUnknown>(
            &CLSID_AUTOMATIC_DESTINATION_LIST,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .ok()?
        .cast()
        .ok()?;
        list.Initialize(PCWSTR(id.as_ptr()), PCWSTR::null(), PCWSTR::null())
            .ok()
            .ok()?;
        Some(list)
    }
}

fn custom_list(id: &HSTRING) -> Option<ICustomList> {
    unsafe {
        let object: IUnknown =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER).ok()?;
        let list = IID_CUSTOM_LISTS.iter().find_map(|iid| {
            let mut raw = std::ptr::null_mut();
            object
                .query(iid, &mut raw)
                .is_ok()
                .then(|| ICustomList::from_raw(raw))
        })?;
        list.SetApplicationID(PCWSTR(id.as_ptr())).ok().ok()?;
        Some(list)
    }
}

fn automatic_entries(
    list: &IAutomaticDestinationList,
    kind: i32,
    icon: u32,
) -> Vec<(String, Entry)> {
    let mut raw = std::ptr::null_mut();
    let got = unsafe { list.GetList(kind, MAX_ITEMS as u32 * 2, 1, &IObjectArray::IID, &mut raw) };
    if got.is_err() || raw.is_null() {
        return Vec::new();
    }
    entries(&unsafe { IObjectArray::from_raw(raw) }, false, icon)
}

fn destinations(list: &ICustomList, index: u32, tasks: bool, icon: u32) -> Vec<(String, Entry)> {
    let mut raw = std::ptr::null_mut();
    let got = unsafe { list.EnumerateCategoryDestinations(index, &IObjectArray::IID, &mut raw) };
    if got.is_err() || raw.is_null() {
        return Vec::new();
    }
    entries(&unsafe { IObjectArray::from_raw(raw) }, tasks, icon)
}

/// Each entry, with the key that tells whether it's already shown.
fn entries(array: &IObjectArray, tasks: bool, icon: u32) -> Vec<(String, Entry)> {
    let count = unsafe { array.GetCount() }.unwrap_or(0);
    (0..count)
        .filter_map(|index| unsafe { array.GetAt::<IUnknown>(index) }.ok())
        .filter_map(|object| entry(&object, tasks, icon))
        .collect()
}

fn entry(object: &IUnknown, tasks: bool, icon: u32) -> Option<(String, Entry)> {
    if let Ok(item) = object.cast::<IShellItem>() {
        let label = name(&item, SIGDN_NORMALDISPLAY)?;
        let key = name(&item, SIGDN_DESKTOPABSOLUTEPARSING)
            .unwrap_or_default()
            .to_uppercase();
        let picture = crate::icons::load(&item, icon);
        return Some((
            key,
            Entry::Item {
                label: shorten(&label),
                icon: picture,
                opens: Opens::Item(item),
            },
        ));
    }
    let link = object.cast::<IShellLinkW>().ok()?;
    let store = link.cast::<IPropertyStore>().ok();
    let property = |key: &PROPERTYKEY| {
        store
            .as_ref()
            .and_then(|store| unsafe { store.GetValue(key) }.ok())
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    if tasks && property(&PKEY_AppUserModel_IsDestListSeparator) == "true" {
        return Some((String::new(), Entry::Separator));
    }
    let title = Some(property(&PKEY_Title))
        .filter(|title| !title.is_empty())
        .map(|title| indirect(&title));
    // What the shortcut opens: its name stands in for a missing title, its icon for the link's.
    let target = unsafe { link.GetIDList() }
        .ok()
        .filter(|id_list| !id_list.is_null())
        .and_then(|id_list| {
            let item = unsafe { SHCreateItemFromIDList::<IShellItem>(id_list) }.ok();
            unsafe { CoTaskMemFree(Some(id_list as *const c_void)) };
            item
        });
    let label = title
        .or_else(|| {
            target
                .as_ref()
                .and_then(|item| name(item, SIGDN_NORMALDISPLAY))
        })
        .filter(|label| !label.is_empty())?;
    let path = target
        .as_ref()
        .and_then(|item| name(item, SIGDN_DESKTOPABSOLUTEPARSING))
        .unwrap_or_default();
    let key = format!("{path}\u{0}{}", property(&PKEY_Link_Arguments)).to_uppercase();
    let picture = link_icon(&link, icon).or_else(|| {
        target
            .as_ref()
            .and_then(|item| crate::icons::load(item, icon))
    });
    Some((
        key,
        Entry::Item {
            label: shorten(&label),
            icon: picture,
            opens: Opens::Link(link),
        },
    ))
}

/// The icon the app chose for a shortcut it wrote, if it chose one.
fn link_icon(link: &IShellLinkW, size: u32) -> Option<Pixmap> {
    let mut path = [0u16; 1024];
    let mut index = 0;
    unsafe { link.GetIconLocation(&mut path, &mut index) }.ok()?;
    let len = path.iter().position(|&unit| unit == 0).unwrap_or(0);
    if len == 0 {
        return None;
    }
    let path = expand(&String::from_utf16_lossy(&path[..len]));
    let mut icon = HICON::default();
    unsafe {
        SHDefExtractIconW(&HSTRING::from(path), index, 0, Some(&mut icon), None, size)
            .ok()
            .ok()?;
    }
    let picture = crate::tray::render(icon, size);
    unsafe {
        let _ = DestroyIcon(icon);
    }
    picture
}

/// Opens `entry` as the taskbar would. A file goes to `program`, the app whose list it's in,
/// rather than to the file type's usual app.
pub fn open(opens: &Opens, program: Option<&str>) {
    match opens {
        Opens::Item(item) => open_item(item, program),
        // From a copy of Limani made for it, so the app it starts isn't left under this one.
        Opens::Link(link) => {
            if !save(link).is_some_and(crate::launch::task_helper) {
                invoke_default(link, HWND::default(), 0);
            }
        }
    }
}

/// That copy's work: runs the task on standard input.
pub fn run_task() {
    // OLE, as some of a shortcut's handlers need it.
    let _ = unsafe { OleInitialize(None) };
    let mut task = Vec::new();
    if std::io::stdin().read_to_end(&mut task).is_err() {
        return;
    }
    let Some(link) = load(&task) else { return };
    let owner = crate::launch::front_window();
    // The copy ends right after, so the task has to be under way first.
    invoke_default(&link, owner, SEE_MASK_NOASYNC);
    let _ = unsafe { DestroyWindow(owner) };
}

/// All of a shortcut, as it's written to a file.
fn save(link: &IShellLinkW) -> Option<Vec<u8>> {
    unsafe {
        let stream = SHCreateMemStream(None)?;
        link.cast::<IPersistStream>()
            .ok()?
            .Save(&stream, true)
            .ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let (mut bytes, mut part) = (Vec::new(), [0u8; 4096]);
        loop {
            let mut read = 0;
            stream
                .Read(part.as_mut_ptr().cast(), part.len() as u32, Some(&mut read))
                .ok()
                .ok()?;
            if read == 0 {
                return Some(bytes);
            }
            bytes.extend_from_slice(&part[..read as usize]);
        }
    }
}

fn load(bytes: &[u8]) -> Option<IShellLinkW> {
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
        Some(link)
    }
}

fn open_item(item: &IShellItem, program: Option<&str>) {
    let file = item_path(item).filter(|path| std::path::Path::new(path).is_file());
    if let (Some(exe), Some(file)) = (program.filter(|p| p.to_lowercase().ends_with(".exe")), file)
    {
        run(exe.into(), Some(format!("\"{file}\"").into()));
        return;
    }
    match name(item, SIGDN_DESKTOPABSOLUTEPARSING).filter(|n| !n.starts_with("::")) {
        Some(name) => run(name.into(), None),
        None => {
            let Ok(id_list) = (unsafe { SHGetIDListFromObject(item) }) else {
                return;
            };
            let mut info = execute_info();
            info.fMask |= SEE_MASK_IDLIST;
            info.lpIDList = id_list.cast();
            unsafe {
                let _ = ShellExecuteExW(&mut info);
                CoTaskMemFree(Some(id_list as *const c_void));
            }
        }
    }
}

fn execute_info() -> SHELLEXECUTEINFOW {
    SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_LOG_USAGE,
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    }
}

/// Starts `file` through Explorer, or from here if it can't be reached.
fn run(file: HSTRING, arguments: Option<HSTRING>) {
    let (name, parameters) = (file.clone(), arguments.clone());
    crate::launch::open(file, arguments, None, move || {
        let mut info = execute_info();
        info.lpFile = PCWSTR(name.as_ptr());
        let folder = crate::launch::program_folder(&name.to_string_lossy());
        if let Some(folder) = &folder {
            info.lpDirectory = PCWSTR(folder.as_ptr());
        }
        if let Some(parameters) = &parameters {
            info.lpParameters = PCWSTR(parameters.as_ptr());
        }
        unsafe {
            let _ = ShellExecuteExW(&mut info);
        }
    });
}

/// Runs the default command of a shortcut's menu: how the taskbar opens a task, so Store
/// apps' tasks open in their app too.
fn invoke_default(link: &IShellLinkW, owner: HWND, wait: u32) {
    let Ok(menu) = link.cast::<IContextMenu>() else {
        return;
    };
    unsafe {
        let Ok(popup) = CreatePopupMenu() else { return };
        if menu
            .QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_DEFAULTONLY)
            .is_ok()
        {
            let id = GetMenuDefaultItem(popup, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0));
            if id != u32::MAX && id != 0 {
                let info = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    fMask: wait,
                    hwnd: owner,
                    lpVerb: PCSTR((id - 1) as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                let _ = menu.InvokeCommand(&info);
            }
        }
        let _ = DestroyMenu(popup);
    }
}

/// `text` with each `%NAME%` replaced by that environment variable, as icon locations write
/// `%ProgramFiles%`. Unknown names stay as they are.
fn expand(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => out.push_str(&value),
            _ => out.push_str(&rest[start..start + end + 2]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn item_path(item: &IShellItem) -> Option<String> {
    name(item, SIGDN_FILESYSPATH)
}

fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    take(unsafe { item.GetDisplayName(kind) }.ok()?)
}

/// Resolves names written as `@file.dll,-id` or `ms-resource:...`.
fn indirect(text: &str) -> String {
    if !text.starts_with('@') {
        return text.to_owned();
    }
    let mut buffer = [0u16; 512];
    if unsafe { SHLoadIndirectString(&HSTRING::from(text), &mut buffer, None) }.is_ok() {
        let len = buffer.iter().position(|&unit| unit == 0).unwrap_or(0);
        if len > 0 {
            return String::from_utf16_lossy(&buffer[..len]);
        }
    }
    text.to_owned()
}

fn shorten(label: &str) -> String {
    if label.chars().count() <= MAX_LABEL {
        return label.to_owned();
    }
    let cut: String = label.chars().take(MAX_LABEL - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Reads and frees a string the shell allocated.
fn take(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let value = unsafe { text.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(text.0 as *const c_void)) };
    value.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> (String, Entry) {
        (label.to_owned(), Entry::Separator)
    }

    #[test]
    fn a_task_is_handed_over_whole() {
        let _ = unsafe { OleInitialize(None) };
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        unsafe {
            link.SetPath(&HSTRING::from(r"C:\Windows\System32\cmd.exe"))
                .unwrap();
            link.SetArguments(&HSTRING::from("/c exit")).unwrap();
        }
        let copy = load(&save(&link).unwrap()).unwrap();
        let mut arguments = [0u16; 64];
        unsafe { copy.GetArguments(&mut arguments) }.unwrap();
        assert_eq!(String::from_utf16_lossy(&arguments[..7]), "/c exit");
    }

    #[test]
    fn environment_variables_are_expanded() {
        let windir = std::env::var("WINDIR").unwrap();
        assert_eq!(expand(r"%WINDIR%\a.dll"), format!(r"{windir}\a.dll"));
        assert_eq!(expand("%NO_SUCH_VARIABLE_HERE%"), "%NO_SUCH_VARIABLE_HERE%");
        assert_eq!(expand("100%"), "100%");
    }

    #[test]
    fn long_names_are_cut_with_an_ellipsis() {
        assert_eq!(shorten("notes.txt"), "notes.txt");
        let long = "a".repeat(80);
        let cut = shorten(&long);
        assert_eq!(cut.chars().count(), MAX_LABEL);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn separators_never_start_end_or_double_a_group() {
        let mut groups = Vec::new();
        add(
            &mut groups,
            "Tasks",
            vec![item(""), item(""), item("")],
            usize::MAX,
            &mut Vec::new(),
        );
        assert!(groups.is_empty());
    }

    /// Prints the jump lists of the apps given in LIMANI_JUMP (exe paths or Store app IDs,
    /// separated by `;`), as the Dock would show them.
    #[test]
    #[ignore = "reads this PC's jump lists"]
    fn print_jump_lists() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let wanted = std::env::var("LIMANI_JUMP").unwrap_or_default();
        for target in wanted.split(';').filter(|t| !t.is_empty()) {
            let app = if target.starts_with("shell:") {
                crate::apps::App::from_start(target, target)
            } else {
                crate::apps::App::from_kept(&crate::dock_list::Kept {
                    name: target.to_owned(),
                    target: target.to_owned(),
                    aumid: None,
                    exe: Some(target.to_lowercase()),
                })
            };
            println!("== {target}: id {:?}", app_id(&app, None));
            for group in for_app(&app, &[], 16) {
                println!("  [{}]", group.title);
                for entry in &group.entries {
                    match entry {
                        Entry::Item { label, icon, opens } => println!(
                            "    {label}{}{}",
                            if icon.is_some() { "" } else { " (no icon)" },
                            match opens {
                                Opens::Item(_) => "",
                                Opens::Link(_) => " (shortcut)",
                            }
                        ),
                        Entry::Separator => println!("    ---"),
                    }
                }
            }
        }
    }
}
