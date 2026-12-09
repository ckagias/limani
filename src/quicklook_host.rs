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
}

// The window handle is only passed on.
unsafe impl Send for Ask {}

static ASKED: Mutex<VecDeque<Ask>> = Mutex::new(VecDeque::new());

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
            let _ = handler.Unload();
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
                    }
                    Err(refused) => crate::quicklook::load(path, key, width, host, refused),
                }
            }
            Ask::Resize(rect) => {
                if let Some((handler, _)) = shown {
                    let _ = unsafe { handler.SetRect(&rect) };
                }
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
    start(path, host, rect, &clsid).ok_or(true)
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
            return None;
        }
        Some(handler)
    }
}
