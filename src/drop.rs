//! Files dragged onto the dock. An app opens them; the folders pass them on to the shell's own
//! drop handler, as File Explorer does, so the Recycle Bin recycles them and Downloads takes
//! them in, with Windows' own copy or move cursor. A single folder let go on the Dock but not
//! on an icon joins the Dock as a stack, as on macOS.

use std::sync::{Mutex, MutexGuard};

use windows::Win32::Foundation::{POINT, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{BHID_SFUIObject, IShellItem};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, Result, implement};

/// What's under the pointer as files pass over the dock.
pub enum Over {
    /// Icon `index`, and the folder it stands for if the shell should take the files, or
    /// None if the dock opens them itself.
    Icon(usize, Option<IShellItem>),
    /// The Dock, but no icon that takes files: a folder let go here joins the Dock.
    Bar,
    Nothing,
}

/// What the dock does as files pass over it.
pub struct Host {
    /// The pointer is at this screen point: what's under it.
    pub over: fn(POINT) -> Over,
    /// Add `folder` to the Dock as a stack. Returns whether it did.
    pub add_folder: fn(&str) -> bool,
    /// The files left the dock, or were dropped.
    pub leave: fn(),
    /// Open the files in the app of icon `index`. Returns whether it did.
    pub open: fn(usize, &IDataObject) -> bool,
}

#[implement(IDropTarget)]
pub struct DockDrop {
    host: Host,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    data: Option<IDataObject>,
    /// The icon under the pointer, and its own drop handler if it takes these files.
    index: Option<usize>,
    target: Option<IDropTarget>,
    /// The icon is an app the dock gives the files to.
    opens: bool,
    /// Over the bar with a single folder, which would join the Dock.
    adds: Option<String>,
}

// OLE only calls a registered drop target on the thread that registered it, the dock's own,
// so the COM pointers held here never actually cross threads.
unsafe impl Send for State {}

impl DockDrop {
    pub fn new(host: Host) -> IDropTarget {
        DockDrop {
            host,
            state: Mutex::default(),
        }
        .into()
    }

    /// The state, never held across a call out to another object.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Follows the pointer, swapping drop handlers as it moves between icons, and says what
    /// dropping here would do.
    fn track(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) {
        let allowed = unsafe { *effect };
        let over = (self.host.over)(POINT { x: pt.x, y: pt.y });
        // A folder over the bar: shown as a link, as it adds a pointer to it, not a copy.
        if let Over::Bar = over {
            let (current, data) = {
                let state = self.state();
                (state.target.clone(), state.data.clone())
            };
            if let Some(old) = current {
                unsafe {
                    let _ = old.DragLeave();
                }
            }
            let folder = data.as_ref().and_then(single_folder);
            let result = match &folder {
                Some(_) if allowed.0 & DROPEFFECT_LINK.0 != 0 => DROPEFFECT_LINK,
                Some(_) => allowed,
                None => DROPEFFECT_NONE,
            };
            let mut state = self.state();
            state.index = None;
            state.target = None;
            state.opens = false;
            state.adds = folder;
            unsafe { *effect = result };
            return;
        }
        let hit = match over {
            Over::Icon(index, item) => Some((index, item)),
            _ => None,
        };
        let index = hit.as_ref().map(|(i, _)| *i);
        let (same, current, opens, data) = {
            let mut state = self.state();
            state.adds = None;
            (
                state.index == index,
                state.target.clone(),
                state.opens,
                state.data.clone(),
            )
        };
        // An app copies nothing: it opens the files where they are.
        let open_effect = if allowed.0 & DROPEFFECT_COPY.0 != 0 {
            DROPEFFECT_COPY
        } else {
            allowed
        };
        let mut result = DROPEFFECT_NONE;
        if same {
            if let Some(target) = current {
                let mut e = allowed;
                if unsafe { target.DragOver(keys, *pt, &mut e) }.is_ok() {
                    result = e;
                }
            } else if opens {
                result = open_effect;
            }
        } else {
            if let Some(old) = current {
                unsafe {
                    let _ = old.DragLeave();
                }
            }
            let mut target = None;
            let mut opens = false;
            match (hit, data) {
                (Some((_, Some(item))), Some(data)) => {
                    let handler: Option<IDropTarget> =
                        unsafe { item.BindToHandler(None, &BHID_SFUIObject) }.ok();
                    if let Some(handler) = handler {
                        let mut e = allowed;
                        if unsafe { handler.DragEnter(&data, keys, *pt, &mut e) }.is_ok() {
                            result = e;
                            target = Some(handler);
                        }
                    }
                }
                (Some((_, None)), Some(data)) if !files(&data).is_empty() => {
                    opens = true;
                    result = open_effect;
                }
                _ => {}
            }
            let mut state = self.state();
            state.index = index;
            state.target = target;
            state.opens = opens;
        }
        unsafe { *effect = result };
    }

    /// Lets go of the icon's handler and the files.
    fn reset(&self) -> (Option<usize>, Option<IDropTarget>, bool, Option<String>) {
        let mut state = self.state();
        state.data = None;
        let opens = std::mem::take(&mut state.opens);
        (
            state.index.take(),
            state.target.take(),
            opens,
            state.adds.take(),
        )
    }
}

impl IDropTarget_Impl for DockDrop_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        {
            let mut state = self.state();
            *state = State {
                data: data.cloned(),
                ..State::default()
            };
        }
        self.track(keys, pt, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.track(keys, pt, effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let (_, Some(target), _, _) = self.reset() {
            unsafe {
                let _ = target.DragLeave();
            }
        }
        (self.host.leave)();
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let (index, target, opens, adds) = self.reset();
        let mut done = DROPEFFECT_NONE;
        if let Some(folder) = adds {
            if (self.host.add_folder)(&folder) {
                done = DROPEFFECT_LINK;
            }
            unsafe { *effect = done };
            (self.host.leave)();
            return Ok(());
        }
        match (index, target, data.cloned()) {
            (Some(_), Some(target), Some(data)) => {
                let mut e = unsafe { *effect };
                if unsafe { target.Drop(&data, keys, *pt, &mut e) }.is_ok() {
                    done = e;
                }
            }
            (Some(index), None, Some(data)) if opens => {
                if (self.host.open)(index, &data) {
                    done = DROPEFFECT_COPY;
                }
            }
            _ => {}
        }
        unsafe { *effect = done };
        (self.host.leave)();
        Ok(())
    }
}

/// The folder being dragged, if it's exactly one folder.
fn single_folder(data: &IDataObject) -> Option<String> {
    match files(data).as_slice() {
        [one] if std::path::Path::new(one).is_dir() => Some(one.clone()),
        _ => None,
    }
}

/// The paths of the files being dragged, if it's files.
pub fn files(data: &IDataObject) -> Vec<String> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let Ok(mut medium) = (unsafe { data.GetData(&format) }) else {
        return Vec::new();
    };
    let drop = HDROP(unsafe { medium.u.hGlobal }.0);
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    let files = (0..count)
        .filter_map(|i| {
            let len = unsafe { DragQueryFileW(drop, i, None) } as usize;
            let mut buffer = vec![0u16; len + 1];
            let got = unsafe { DragQueryFileW(drop, i, Some(&mut buffer)) } as usize;
            (got > 0).then(|| String::from_utf16_lossy(&buffer[..got]))
        })
        .collect();
    unsafe { ReleaseStgMedium(&mut medium) };
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::Ole::DROPEFFECT_COPY;
    use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateItemFromParsingName};
    use windows::core::HSTRING;

    fn item(path: &str) -> IShellItem {
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.expect(path)
    }

    /// Drops `file` on `on` the way the dock does, returning the effect.
    fn drop_on(file: &str, on: &str, allowed: DROPEFFECT) -> DROPEFFECT {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let data: IDataObject = item(file).BindToHandler(None, &BHID_DataObject).unwrap();
            let target: IDropTarget = item(on).BindToHandler(None, &BHID_SFUIObject).unwrap();
            let pt = POINTL::default();
            let mut effect = allowed;
            target
                .DragEnter(&data, MODIFIERKEYS_FLAGS(0), pt, &mut effect)
                .unwrap();
            assert_ne!(effect, DROPEFFECT_NONE, "{on} refused the file");
            target
                .Drop(&data, MODIFIERKEYS_FLAGS(0), pt, &mut effect)
                .unwrap();
            effect
        }
    }

    #[test]
    #[ignore = "touches the file system and opens Notepad"]
    fn shell_drop_handlers_take_files() {
        let dir = std::env::temp_dir().join("limani-drop-test");
        let into = dir.join("into");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&into).unwrap();
        let file = dir.join("dropped.txt");
        std::fs::write(&file, "hello from the dock").unwrap();
        let file = file.to_str().unwrap();

        // A folder takes the file in (the shell copies on another thread).
        drop_on(file, into.to_str().unwrap(), DROPEFFECT_COPY);
        let arrived = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            into.join("dropped.txt").exists()
        });
        assert!(arrived, "the folder didn't get the file");

        // The dock reads which files they are, to open them in an app.
        let data: IDataObject = unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            item(file).BindToHandler(None, &BHID_DataObject).unwrap()
        };
        assert_eq!(files(&data), vec![file.to_owned()]);

        // A Store app or a plain program opens it.
        let app = |target: &str, aumid: Option<&str>| {
            crate::apps::App::from_kept(&crate::dock_list::Kept {
                name: "Notepad".into(),
                target: target.into(),
                aumid: aumid.map(str::to_owned),
                exe: None,
            })
        };
        let opened = if std::env::var("LIMANI_DROP_APP").as_deref() == Ok("exe") {
            app(r"C:\Windows\System32\notepad.exe", None).open_files(&data)
        } else {
            app(
                r"shell:AppsFolder\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
                Some("microsoft.windowsnotepad_8wekyb3d8bbwe!app"),
            )
            .open_files(&data)
        };
        assert!(opened);
    }
}
