//! Quick Look's preview handlers, the ones File Explorer's preview pane uses, run on a thread
//! of their own: Word or PowerPoint can take seconds to start theirs, and the Dock mustn't
//! wait. The handlers themselves always run in another process (Windows' preview host, or the
//! Office app), drawing into Quick Look's window; one that crashes takes only that down.
//!
//! Quick Look sends this thread what to show; when a file has no handler, or its handler
//! fails, the thread hands the file back to `quicklook::load` to draw itself.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Media::Audio::{CoRegisterMessageFilter, IMessageFilter, IMessageFilter_Impl};
use windows::Win32::Media::HTASK;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromString, CoCreateInstance, INTERFACEINFO,
};
use windows::Win32::System::Ole::{IObjectWithSite, OleInitialize};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{
    ASSOCF_INIT_DEFAULTTOSTAR, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW, IInitializeWithItem,
    IPreviewHandler, IPreviewHandlerFrame, IPreviewHandlerFrame_Impl, IPreviewHandlerVisuals,
    IShellItem, PREVIEWHANDLERFRAMEINFO, SHCreateItemFromParsingName, SHCreateStreamOnFileEx,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SW_HIDE,
    SW_SHOWNA, ShowWindowAsync, TranslateMessage, WM_APP,
};
use windows::core::{GUID, HSTRING, Interface, implement};

/// The preview handler category, under a file type's shell extensions.
const PREVIEW_HANDLER: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";
const STGM_READ: u32 = 0;
const STGM_SHARE_DENY_NONE: u32 = 0x40;
/// Wakes the thread: there's something in `ASKED`.
const WM_ASKED: u32 = WM_APP + 1;

/// What Quick Look asks of the thread.
enum Ask {
    /// Show the file at `path` in `pane` (a window inside Quick Look's `host`), inside
    /// `rect`; `key` names it to Quick Look, and `width` is how wide a PDF's pages are drawn if
    /// Limani has to draw it itself.
    Show {
        key: String,
        path: String,
        host: HWND,
        pane: HWND,
        rect: RECT,
        width: u32,
    },
    /// The window changed size.
    Resize(RECT),
    /// Quick Look closed: let the shown file go.
    Unload,
    /// Limani is quitting: let the file go, then say so.
    Finish(std::sync::mpsc::Sender<()>),
}

// The window handle is only passed on.
unsafe impl Send for Ask {}

static ASKED: Mutex<VecDeque<Ask>> = Mutex::new(VecDeque::new());
/// Whether the thread was ever started.
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Shows the file at `path` in `pane`; see [`Ask::Show`].
pub fn show(key: String, path: String, host: HWND, pane: HWND, rect: RECT, width: u32) {
    ask(Ask::Show {
        key,
        path,
        host,
        pane,
        rect,
        width,
    });
}

pub fn resize(rect: RECT) {
    ask(Ask::Resize(rect));
}

pub fn unload() {
    ask(Ask::Unload);
}

/// Waits (up to two seconds) for what was asked of the thread to be done, if it was ever started.
pub fn finish() {
    if STARTED.load(std::sync::atomic::Ordering::Relaxed) {
        let (done, wait) = std::sync::mpsc::channel();
        ask(Ask::Finish(done));
        let _ = wait.recv_timeout(std::time::Duration::from_secs(2));
    }
}

fn ask(asked: Ask) {
    if let Ok(mut queue) = ASKED.lock() {
        queue.push_back(asked);
    }
    if let Some(&thread) = thread() {
        unsafe {
            let _ = PostThreadMessageW(thread, WM_ASKED, WPARAM(0), LPARAM(0));
        }
    }
}

/// The thread's id, started the first time it's needed.
fn thread() -> Option<&'static u32> {
    static THREAD: OnceLock<Option<u32>> = OnceLock::new();
    THREAD
        .get_or_init(|| {
            let (ready, wait) = std::sync::mpsc::channel();
            STARTED.store(true, std::sync::atomic::Ordering::Relaxed);
            std::thread::Builder::new()
                .name("quick-look".into())
                .spawn(move || run(ready))
                .ok()?;
            wait.recv().ok()
        })
        .as_ref()
}

fn run(ready: std::sync::mpsc::Sender<u32>) {
    unsafe {
        let _ = OleInitialize(None);
        // Its message queue, so nothing posted before the loop starts is lost.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        // Patient with apps that answer they're busy, as File Explorer is.
        let patient: IMessageFilter = Patient.into();
        let _ = CoRegisterMessageFilter(&patient, None);
    }
    let _ = ready.send(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() });
    let mut shown = None;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == WM_ASKED {
            handle(&mut shown);
        } else {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Does what was asked: only the last file asked for is shown, as the selection may have
/// moved on while a slow handler started.
/// Unloads the shown file's handler and hides its pane, so Limani's own drawing shows.
fn let_go(shown: &mut Option<(IPreviewHandler, HWND)>) {
    if let Some((handler, pane)) = shown.take() {
        unsafe {
            let _ = ShowWindowAsync(pane, SW_HIDE);
            // As File Explorer ends a preview: Unload first, then the site is let go, so the app
            // that drew it (Word) isn't kept alive by a reference to Limani's frame.
            let _ = handler.Unload();
            if let Ok(site) = handler.cast::<IObjectWithSite>() {
                let _ = site.SetSite(None::<&windows::core::IUnknown>);
            }
        }
    }
}

fn handle(shown: &mut Option<(IPreviewHandler, HWND)>) {
    let asked: Vec<Ask> = ASKED
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default();
    let last_show = asked.iter().rposition(|a| matches!(a, Ask::Show { .. }));
    for (index, asked) in asked.into_iter().enumerate() {
        match asked {
            Ask::Show { .. } if Some(index) != last_show => {}
            Ask::Show {
                key,
                path,
                host,
                pane,
                rect,
                width,
            } => {
                let_go(shown);
                match preview(&path, pane, rect) {
                    Ok(handler) => {
                        // The pane comes out only now: until then Limani's own drawing shows.
                        let _ = unsafe { ShowWindowAsync(pane, SW_SHOWNA) };
                        *shown = Some((handler, pane));
                        let _ = unsafe {
                            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(host),
                                crate::quicklook::WM_HANDLED,
                                WPARAM(0),
                                LPARAM(0),
                            )
                        };
                    }
                    Err(refused) => {
                        // A handler that was started and failed may have an app running
                        // (Word) until the window it was given is gone.
                        if refused {
                            let _ = unsafe {
                                windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                    Some(host),
                                    crate::quicklook::WM_HANDLED,
                                    WPARAM(1),
                                    LPARAM(0),
                                )
                            };
                        }
                        crate::quicklook::load(path, key, width, host, refused)
                    }
                }
            }
            Ask::Resize(rect) => {
                if let Some((handler, _)) = shown {
                    let _ = unsafe { handler.SetRect(&rect) };
                }
            }
            Ask::Finish(done) => {
                let_go(shown);
                let _ = done.send(());
            }
            Ask::Unload => let_go(shown),
        }
    }
}

/// The Windows Media Player preview handler, which some text files' types (TypeScript's
/// .ts is an MPEG stream's too) send to.
const MEDIA_PLAYER_PREVIEW: GUID = GUID::from_u128(0x031EE060_67BC_460D_8847_E4A7C5E45A27);

/// The preview handler for files ending in `extension`, found where File Explorer looks: the
/// default app's file type first, then the extension itself and what Windows says of it for
/// every app (an .mp3 opened by VLC still has Windows Media Player's previewer).
fn handler_of(extension: &str) -> Option<GUID> {
    let extension = format!(".{extension}");
    let mut buffer = [0u16; 64];
    let mut len = buffer.len() as u32;
    let found = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_DEFAULTTOSTAR,
            ASSOCSTR_SHELLEXTENSION,
            &HSTRING::from(extension.as_str()),
            &HSTRING::from(PREVIEW_HANDLER),
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
            &mut len,
        )
    }
    .is_ok();
    let text = if found {
        String::from_utf16_lossy(&buffer[..buffer.iter().position(|&c| c == 0).unwrap_or(0)])
    } else {
        use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;
        let read = |key: &str| {
            crate::about::reg_string(
                HKEY_CLASSES_ROOT,
                &format!("{key}\\shellex\\{PREVIEW_HANDLER}"),
                "",
            )
        };
        let perceived = crate::about::reg_string(HKEY_CLASSES_ROOT, &extension, "PerceivedType");
        read(&extension)
            .or_else(|| read(&format!("SystemFileAssociations\\{extension}")))
            .or_else(|| {
                read(&format!(
                    "SystemFileAssociations\\{}",
                    perceived.as_deref()?
                ))
            })
            .or_else(|| {
                // The other apps that open it: Windows Media Player's file type keeps its
                // previewer when another app is made the default.
                other_apps(&extension).iter().find_map(|app| read(app))
            })?
    };
    unsafe { CLSIDFromString(&HSTRING::from(text.as_str())) }.ok()
}

/// The file types of the other apps that can open files ending in `extension`, as listed
/// under it for File Explorer's Open With.
fn other_apps(extension: &str) -> Vec<String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };
    let mut key = HKEY::default();
    let path = HSTRING::from(format!("{extension}\\OpenWithProgids"));
    if unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &path, None, KEY_READ, &mut key) }.is_err() {
        return Vec::new();
    }
    let mut apps = Vec::new();
    for index in 0..64 {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        let read = unsafe {
            RegEnumValueW(
                key,
                index,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if read.is_err() {
            break;
        }
        apps.push(String::from_utf16_lossy(&name[..len as usize]));
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    apps
}

/// What a preview handler is given to ask of the window it's in, as File Explorer gives its
/// own: Office's previewers won't draw without it. Limani has no shortcuts to share.
#[implement(IPreviewHandlerFrame)]
struct PreviewFrame;

impl IPreviewHandlerFrame_Impl for PreviewFrame_Impl {
    fn GetWindowContext(&self) -> windows::core::Result<PREVIEWHANDLERFRAMEINFO> {
        Ok(PREVIEWHANDLERFRAMEINFO::default())
    }

    fn TranslateAccelerator(
        &self,
        _message: *const windows::Win32::UI::WindowsAndMessaging::MSG,
    ) -> windows::core::Result<()> {
        Err(windows::Win32::Foundation::S_FALSE.into())
    }
}

/// Tells COM to try again when another app answers that it's busy, as File Explorer does:
/// Word turns down calls while it starts its previewer. It gives up after a few seconds.
#[implement(IMessageFilter)]
struct Patient;

impl IMessageFilter_Impl for Patient_Impl {
    fn HandleInComingCall(
        &self,
        _call_type: u32,
        _caller: HTASK,
        _tick_count: u32,
        _info: *const INTERFACEINFO,
    ) -> u32 {
        0 // SERVERCALL_ISHANDLED
    }

    fn RetryRejectedCall(&self, _callee: HTASK, tick_count: u32, reject_type: u32) -> u32 {
        const SERVERCALL_RETRYLATER: u32 = 2;
        if reject_type == SERVERCALL_RETRYLATER && tick_count < 8_000 {
            100
        } else {
            u32::MAX
        }
    }

    fn MessagePending(&self, _callee: HTASK, _tick_count: u32, _pending_type: u32) -> u32 {
        2 // PENDINGMSG_WAITDEFPROCESS
    }
}

/// The file's preview handler, showing it in `host` inside `rect`; if it has none, `Err`
/// says whether one was found but wouldn't show it.
fn preview(path: &str, host: HWND, rect: RECT) -> Result<IPreviewHandler, bool> {
    let Some(clsid) = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .and_then(handler_of)
    else {
        return Err(false);
    };
    if clsid == MEDIA_PLAYER_PREVIEW && crate::quicklook_load::is_text(path) {
        return Err(false);
    }
    // Windows' own text previewer draws white and ignores the colours Quick Look gives it, and
    // reads the whole file: Limani's text view is dark like the rest, and reads the first part.
    if matches!(
        std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref(),
        Some("txt" | "csv" | "tsv" | "log" | "ini" | "cfg" | "conf")
    ) {
        return Err(false);
    }
    let office = is_office_file(path);
    if office && !office_file_opens(path) {
        return Err(true);
    }
    // Word, Excel and PowerPoint start an app of their own to preview; one whose preview
    // failed can stay running for good, so any that appeared are ended again.
    let before = if office {
        office_processes()
    } else {
        Vec::new()
    };
    let started = start(path, host, rect, &clsid);
    if started.is_none() && office {
        // Listed at once: an app started later, by a script say, is someone else's.
        let mut new = office_processes();
        new.retain(|id| !before.contains(id));
        end_windowless(new);
    }
    started.ok_or(true)
}

/// Whether `path` is a Word, Excel or PowerPoint file, whose previewers run the Office app.
fn is_office_file(path: &str) -> bool {
    matches!(
        std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .as_deref(),
        Some(
            "doc"
                | "docx"
                | "docm"
                | "dot"
                | "dotx"
                | "dotm"
                | "xls"
                | "xlsx"
                | "xlsm"
                | "xlsb"
                | "xlt"
                | "xltx"
                | "xltm"
                | "ppt"
                | "pptx"
                | "pptm"
                | "pps"
                | "ppsx"
                | "pot"
                | "potx"
        )
    )
}

/// Whether Office would preview the file at all, so its app isn't started for nothing: Office
/// refuses a file downloaded from the internet (as it does in File Explorer), and one that
/// isn't an Office file inside. Either left the app running with nothing to show.
fn office_file_opens(path: &str) -> bool {
    use std::io::Read;
    if crate::quicklook_load::downloaded(path) {
        return false;
    }
    let mut head = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        // A zip (the newer formats), or an old compound file (the older ones, and the
        // password-protected).
        && (head == *b"PK\x03\x04" || head == [0xD0, 0xCF, 0x11, 0xE0])
}

/// The ids of the Word, Excel and PowerPoint processes running.
fn office_processes() -> Vec<u32> {
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    let mut ids = vec![0u32; 4096];
    let mut bytes = 0u32;
    if unsafe { EnumProcesses(ids.as_mut_ptr(), (ids.len() * 4) as u32, &mut bytes) }.is_err() {
        return Vec::new();
    }
    ids.truncate(bytes as usize / 4);
    ids.into_iter()
        .filter(|&id| {
            let Ok(process) =
                (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) })
            else {
                return false;
            };
            let mut name = [0u16; 520];
            let mut len = name.len() as u32;
            let read = unsafe {
                QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(name.as_mut_ptr()),
                    &mut len,
                )
            };
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(process) };
            read.is_ok()
                && String::from_utf16_lossy(&name[..len as usize])
                    .rsplit('\\')
                    .next()
                    .is_some_and(|exe| {
                        ["winword.exe", "excel.exe", "powerpnt.exe"]
                            .iter()
                            .any(|office| exe.eq_ignore_ascii_case(office))
                    })
        })
        .collect()
}

/// Whether the process `id` has a window on screen.
fn has_visible_window(id: u32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };
    struct Search {
        id: u32,
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner == search.id && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            search.found = true;
            return false.into();
        }
        true.into()
    }
    let mut search = Search { id, found: false };
    let _ = unsafe { EnumWindows(Some(each), LPARAM((&raw mut search) as isize)) };
    search.found
}

/// Ends those of the Office apps `started` during a failed preview that still have no window
/// a few seconds later: the previewer's own, which it leaves running.
fn end_windowless(started: Vec<u32>) {
    std::thread::spawn(move || {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
        std::thread::sleep(std::time::Duration::from_secs(3));
        for id in office_processes() {
            // Still the same Office app: an id is given out again once its process ends.
            if !started.contains(&id) || has_visible_window(id) {
                continue;
            }
            if let Ok(process) = unsafe { OpenProcess(PROCESS_TERMINATE, false, id) } {
                let _ = unsafe { TerminateProcess(process, 1) };
                let _ = unsafe { windows::Win32::Foundation::CloseHandle(process) };
            }
        }
    });
}

fn start(path: &str, host: HWND, rect: RECT, clsid: &GUID) -> Option<IPreviewHandler> {
    unsafe {
        let handler: IPreviewHandler = CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER).ok()?;
        let initialized = if let Ok(init) = handler.cast::<IInitializeWithItem>() {
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None)
                .and_then(|item| init.Initialize(&item, STGM_READ))
                .is_ok()
        } else if let Ok(init) = handler.cast::<IInitializeWithFile>() {
            init.Initialize(&HSTRING::from(path), STGM_READ).is_ok()
        } else if let Ok(init) = handler.cast::<IInitializeWithStream>() {
            SHCreateStreamOnFileEx(
                &HSTRING::from(path),
                STGM_READ | STGM_SHARE_DENY_NONE,
                0,
                false,
                None,
            )
            .and_then(|stream| init.Initialize(&stream, STGM_READ))
            .is_ok()
        } else {
            false
        };
        if !initialized {
            let _ = handler.Unload();
            return None;
        }
        if let Ok(site) = handler.cast::<IObjectWithSite>() {
            let frame: IPreviewHandlerFrame = PreviewFrame.into();
            let _ = site.SetSite(&frame);
        }
        if let Ok(visuals) = handler.cast::<IPreviewHandlerVisuals>() {
            let (r, g, b) = crate::quicklook::background();
            let _ =
                visuals.SetBackgroundColor(COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16));
            let text = crate::theme::pick(0x00F0F0F0, 0x001E1C1C);
            let _ = visuals.SetTextColor(COLORREF(text));
        }
        handler.SetWindow(host, &rect).ok()?;
        if handler.DoPreview().is_err() {
            let _ = handler.Unload();
            if let Ok(site) = handler.cast::<IObjectWithSite>() {
                let _ = site.SetSite(None::<&windows::core::IUnknown>);
            }
            return None;
        }
        Some(handler)
    }
}
