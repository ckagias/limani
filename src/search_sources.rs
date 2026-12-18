//! Where Spotlight's apps and files come from: Windows' Apps folder, which lists every app the
//! Start menu does, Store apps included, and the user's own folders.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
    FOLDERID_Pictures, FOLDERID_Videos, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderPath, SHLoadIndirectString, SIGDN,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{GUID, HSTRING, PCWSTR, w};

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

/// The items of shell folder `folder`, as (name, parsing name) with the parsing name of kind
/// `parsing`. Runs on a background thread.
fn folder_items(folder: PCWSTR, parsing: SIGDN) -> Vec<(String, String)> {
    let mut found = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(folder, None) else {
            return found;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return found;
        };
        loop {
            let mut item = [None];
            let mut fetched = 0;
            if items.Next(&mut item, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = item[0].take() else { break };
            if let (Some(name), Some(id)) = (
                display_name(&item, SIGDN_NORMALDISPLAY),
                display_name(&item, parsing),
            ) {
                found.push((name, id));
            }
        }
    }
    found
}

/// Every app in the Start menu.
pub fn apps() -> Vec<Entry> {
    folder_items(w!("shell:AppsFolder"), SIGDN_PARENTRELATIVEPARSING)
        .into_iter()
        .filter(|(name, id)| is_app(name, id))
        .map(|(name, id)| Entry {
            name,
            kind: Kind::App,
            target: format!(r"shell:AppsFolder\{id}"),
            detail: String::new(),
            keywords: String::new(),
        })
        .collect()
}

/// The Control Panel's tasks, as "Change how your mouse works" (its All Tasks folder).
pub fn control_panel_tasks() -> Vec<Entry> {
    folder_items(
        w!("shell:::{ED7BA470-8E54-465E-825C-99712043E01C}"),
        SIGDN_DESKTOPABSOLUTEPARSING,
    )
    .into_iter()
    .map(|(name, id)| Entry {
        name,
        kind: Kind::Setting,
        target: id,
        detail: "Control Panel".to_owned(),
        keywords: String::new(),
    })
    .collect()
}

/// Every setting Windows Settings' own search finds, with its words, opening on its page.
///
/// Settings keeps them in `AllSystemSettings_*.xml` lists, one per kind of Windows, naming
/// each setting's page by an ID, and pairs those IDs with `ms-settings:` links in its program.
/// The list whose pages it can link the most of is this Windows' own.
pub fn system_settings() -> Vec<Entry> {
    let Some(windir) = std::env::var_os("WINDIR") else {
        return Vec::new();
    };
    let base = PathBuf::from(windir).join("ImmersiveControlPanel");
    let links = page_links(&std::fs::read(base.join("SystemSettings.dll")).unwrap_or_default());
    let Ok(dir) = std::fs::read_dir(base.join("Settings")) else {
        return Vec::new();
    };
    let lists: Vec<String> = dir
        .flatten()
        .filter(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("AllSystemSettings")
        })
        .filter_map(|f| std::fs::read_to_string(f.path()).ok())
        .collect();
    let Some(best) = lists
        .iter()
        .map(|text| settings_list(text))
        .max_by_key(|list| list.iter().filter(|s| links.contains_key(&s.page)).count())
    else {
        return Vec::new();
    };
    // Each page's own entry carries its title, shown beside its settings.
    let titles: HashMap<String, String> = best
        .iter()
        .filter(|s| s.file.trim_start_matches("AAA_").trim_end_matches("-2") == s.page)
        .filter_map(|s| Some((s.page.clone(), resolve(&s.name)?)))
        .collect();
    let mut seen = HashSet::new();
    best.into_iter()
        .filter_map(|setting| {
            let link = links.get(&setting.page)?;
            let name = resolve(&setting.name)?;
            if !seen.insert((name.to_lowercase(), link.clone())) {
                return None;
            }
            let keywords = setting
                .keywords
                .iter()
                .filter_map(|k| resolve(k))
                .collect::<Vec<_>>()
                .join(";");
            let detail = titles
                .get(&setting.page)
                .filter(|title| **title != name)
                .cloned()
                .unwrap_or_else(|| "Settings".to_owned());
            Some(Entry {
                name,
                kind: Kind::Setting,
                target: link.clone(),
                detail,
                keywords,
            })
        })
        .collect()
}

/// One setting of a list, its texts still as references to Windows' resources.
#[derive(Debug, PartialEq)]
struct Listed {
    file: String,
    page: String,
    name: String,
    keywords: Vec<String>,
}

fn tag<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find("</")? + start;
    Some(block[start..end].trim())
}

/// The settings of one list. Settings shown only on some PCs (with a battery, a touchpad, a
/// pen) are left out, as there's no telling here whether this PC has one.
fn settings_list(text: &str) -> Vec<Listed> {
    text.split("<SearchableContent")
        .skip(1)
        .filter(|block| !block.contains("<Condition"))
        .filter_map(|block| {
            let page = block
                .split("<Node Type=\"Page\">")
                .nth(1)?
                .split('<')
                .next()?;
            Some(Listed {
                file: tag(block, "Filename")?.to_owned(),
                page: page.trim().to_owned(),
                name: tag(block, "Description")?.to_owned(),
                keywords: ["HighKeywords", "Keywords"]
                    .iter()
                    .filter_map(|t| tag(block, t))
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

/// The `ms-settings:` link of each Settings page, from the strings of the Settings program,
/// where each page's ID is followed by its link.
fn page_links(program: &[u8]) -> HashMap<String, String> {
    let mut links = HashMap::new();
    // The strings are UTF-16; try both byte alignments.
    for offset in 0..2 {
        let mut strings = Vec::new();
        let mut current = String::new();
        // A program that isn't there, or is a single byte, has no strings to find.
        for pair in program.get(offset..).unwrap_or_default().chunks_exact(2) {
            let unit = u16::from_le_bytes([pair[0], pair[1]]);
            if (0x20..0x7F).contains(&unit) {
                current.push(unit as u8 as char);
            } else {
                if current.len() >= 6 {
                    strings.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
        for pair in strings.windows(2) {
            if pair[0].starts_with("SettingsPage") && pair[1].starts_with("ms-settings:") {
                links
                    .entry(pair[0].clone())
                    .or_insert_with(|| pair[1].clone());
            }
        }
    }
    links
}

/// A text from Windows' resources, as `@{windows?ms-resource://…}`.
fn resolve(reference: &str) -> Option<String> {
    if !reference.starts_with('@') {
        return Some(reference.to_owned()).filter(|t| !t.is_empty());
    }
    let mut buffer = vec![0u16; 2048];
    unsafe { SHLoadIndirectString(&HSTRING::from(reference), &mut buffer, None) }.ok()?;
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..end])).filter(|t| !t.is_empty())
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
    fn a_missing_or_tiny_program_has_no_page_links() {
        assert!(page_links(&[]).is_empty());
        assert!(page_links(&[b'S']).is_empty());
    }

    #[test]
    fn page_links_pair_each_page_with_the_link_after_it() {
        let wide = |strings: &[&str]| -> Vec<u8> {
            strings
                .iter()
                .flat_map(|s| s.encode_utf16().chain([0u16]))
                .flat_map(u16::to_le_bytes)
                .collect()
        };
        let program = wide(&[
            "SettingsPageA",
            "ms-settings:a",
            "ms-settings:a-too",
            "SettingsPageB",
            "SettingsPageC",
            "ms-settings:c",
        ]);
        let links = page_links(&program);
        assert_eq!(
            links.get("SettingsPageA").map(String::as_str),
            Some("ms-settings:a")
        );
        assert_eq!(links.get("SettingsPageB"), None);
        assert_eq!(
            links.get("SettingsPageC").map(String::as_str),
            Some("ms-settings:c")
        );
    }

    #[test]
    fn lists_skip_settings_that_depend_on_the_pc() {
        let list = r#"<PCSettings>
  <SearchableContent>
    <Filename>AAA_Thing</Filename>
    <SettingIdentity><SettingPaths><Path>
      <Node Type="Page">SettingsPageThing</Node>
    </Path></SettingPaths></SettingIdentity>
    <SettingInformation>
      <Description>Change the thing</Description>
      <HighKeywords>thing;stuff</HighKeywords>
    </SettingInformation>
  </SearchableContent>
  <SearchableContent>
    <Filename>AAA_Battery</Filename>
    <Condition>HasBattery</Condition>
    <SettingIdentity><SettingPaths><Path>
      <Node Type="Page">SettingsPageBattery</Node>
    </Path></SettingPaths></SettingIdentity>
    <SettingInformation><Description>Battery saver</Description></SettingInformation>
  </SearchableContent>
</PCSettings>"#;
        assert_eq!(
            settings_list(list),
            vec![Listed {
                file: "AAA_Thing".into(),
                page: "SettingsPageThing".into(),
                name: "Change the thing".into(),
                keywords: vec!["thing;stuff".into()],
            }]
        );
    }

    #[test]
    #[ignore = "reads this PC's Windows settings"]
    fn this_windows_settings_are_found() {
        let settings = system_settings();
        let tasks = control_panel_tasks();
        println!(
            "{} settings, {} Control Panel tasks",
            settings.len(),
            tasks.len()
        );
        for s in settings
            .iter()
            .filter(|s| s.name.to_lowercase().contains("mouse"))
            .take(8)
        {
            println!(
                "{} | {} | {} | {}",
                s.name,
                s.detail,
                s.target,
                &s.keywords[..s.keywords.len().min(60)]
            );
        }
        for t in tasks.iter().take(3) {
            println!("{} | {}", t.name, t.target);
        }
        assert!(settings.len() > 300);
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
