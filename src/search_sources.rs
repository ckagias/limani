//! Where Spotlight's apps and files come from: Windows' Apps folder, which lists every app the
//! Start menu does, Store apps included, and the user's own folders.

use std::path::PathBuf;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Videos, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderPath, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{GUID, w};

use crate::apps::display_name;
use crate::search::{Entry, Kind};

/// Names and targets of the Apps folder that aren't apps: uninstallers, readmes, web links
/// and folders.
fn is_app(name: &str, id: &str) -> bool {
    let lower_name = name.to_lowercase();
    let lower = id.to_lowercase();
    let not_apps = [
        ".url", ".html", ".htm", ".chm", ".txt", ".pdf", ".rtf", ".md",
    ];
    !lower_name.starts_with("uninstall")
        && !lower_name.contains("readme")
        && !lower.starts_with("http:")
        && !lower.starts_with("https:")
        && !not_apps.iter().any(|ext| lower.ends_with(ext))
        && !std::path::Path::new(id).is_dir()
}

/// Every app in the Start menu. Runs on a background thread.
pub fn apps() -> Vec<Entry> {
    let mut apps = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(folder) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None)
        else {
            return apps;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return apps;
        };
        loop {
            let mut item = [None];
            let mut fetched = 0;
            if items.Next(&mut item, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = item[0].take() else { break };
            let (Some(name), Some(id)) = (
                display_name(&item, SIGDN_NORMALDISPLAY),
                display_name(&item, SIGDN_PARENTRELATIVEPARSING),
            ) else {
                continue;
            };
            if is_app(&name, &id) {
                apps.push(Entry {
                    name,
                    kind: Kind::App,
                    target: format!(r"shell:AppsFolder\{id}"),
                    detail: String::new(),
                    keywords: "",
                });
            }
        }
    }
    apps
}

/// The folders searched for files: Desktop, Documents, Downloads, Pictures, Videos, Music.
pub fn user_folders() -> Vec<PathBuf> {
    let ids: [&GUID; 6] = [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Videos,
        &FOLDERID_Music,
    ];
    ids.into_iter()
        .filter_map(|id| unsafe {
            let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0 as *const _));
            text.map(PathBuf::from)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstallers_and_readmes_are_not_apps() {
        assert!(is_app("Steam", r"C:\Program Files (x86)\Steam\steam.exe"));
        assert!(!is_app("Uninstall Steam", r"C:\x\uninstall.exe"));
        assert!(!is_app("Website", r"C:\x\site.url"));
        assert!(!is_app("Support", "https://support.example.com/"));
        assert!(!is_app("Windows", r"C:\Windows"));
    }

    #[test]
    #[ignore = "lists this PC's apps"]
    fn the_apps_folder_lists_apps() {
        let apps = apps();
        for app in &apps {
            println!("{}\t{}", app.name, app.target);
        }
        assert!(
            apps.iter()
                .any(|a| a.name == "Notepad" || a.name == "Calculator")
        );
    }
}
