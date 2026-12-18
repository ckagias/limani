//! The dock's own changes to the taskbar's pins: its order, the apps kept in it that aren't
//! pinned, and the pins taken out of it; and the apps used recently. Kept in `%APPDATA%\Limani\dock.txt`, one entry per
//! line, so the taskbar itself is never changed.

use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockList {
    /// App keys in the order the dock shows them. Apps not listed follow, in taskbar order.
    pub order: Vec<String>,
    /// Apps kept in the dock that aren't pinned to the taskbar.
    pub kept: Vec<Kept>,
    /// Keys of taskbar pins taken out of the dock.
    pub removed: Vec<String>,
    /// Apps that aren't kept in the dock and were closed recently, newest first. The dock
    /// shows them past the divider, as macOS shows recent apps.
    pub recent: Vec<Kept>,
    /// Folders added to the dock, past the divider, which open as stacks.
    pub stacks: Vec<String>,
    /// Groups of apps, each one icon in the dock that opens a grid of its apps.
    pub groups: Vec<Group>,
    /// The file was there but couldn't be read, so this list is empty and mustn't replace it.
    unreadable: bool,
}

/// Apps put together under one icon in the dock.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Tells it from the others; its key in the dock's order is `::group:` and this.
    pub id: String,
    pub name: String,
    /// Keys of its apps, in the order the group shows them.
    pub members: Vec<String>,
}

/// The start of a group's key in the dock's order.
pub const GROUP: &str = "::group:";

impl Group {
    pub fn key(&self) -> String {
        format!("{GROUP}{}", self.id)
    }
}

/// The id and name of a new group, unlike any of `groups`.
pub fn new_group(groups: &[Group]) -> (String, String) {
    let next = groups
        .iter()
        .filter_map(|g| g.id.parse::<u32>().ok())
        .max()
        .map_or(1, |n| n + 1);
    (next.to_string(), format!("Group {next}"))
}

/// How many recent apps the dock remembers, as on macOS.
pub const RECENT_MAX: usize = 3;

/// Puts `closed` apps at the front of `recent`, newest first, each once, keeping the newest
/// `RECENT_MAX`.
pub fn add_recent(recent: &mut Vec<Kept>, closed: Vec<Kept>, key: impl Fn(&Kept) -> String) {
    for app in closed {
        let k = key(&app);
        recent.retain(|r| key(r) != k);
        recent.insert(0, app);
    }
    recent.truncate(RECENT_MAX);
}

/// What the dock needs to show, launch and recognise an app that isn't pinned.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub name: String,
    /// What launching it opens: an executable path or a `shell:AppsFolder\<app id>` name.
    pub target: String,
    pub aumid: Option<String>,
    pub exe: Option<String>,
}

impl DockList {
    pub fn load() -> Self {
        path().map_or_else(Self::default, |path| Self::read_from(&path))
    }

    fn read_from(path: &std::path::Path) -> Self {
        match crate::files::read(path) {
            crate::files::Read::Text(text) => Self::parse(&text),
            crate::files::Read::Unreadable => Self {
                unreadable: true,
                ..Self::default()
            },
            crate::files::Read::Missing => Self::default(),
        }
    }

    pub fn save(&self) {
        if let Some(path) = path() {
            self.save_to(&path);
        }
    }

    /// Saves to `path`, unless the file there couldn't be read: this list is empty only for
    /// that, and would replace what the file holds.
    fn save_to(&self, path: &std::path::Path) {
        if !self.unreadable {
            let _ = crate::files::write(path, &self.to_text());
        }
    }

    fn parse(text: &str) -> Self {
        let mut list = Self::default();
        for line in text.lines() {
            let Some((kind, rest)) = line.split_once(' ') else {
                continue;
            };
            match kind {
                "order" if !rest.is_empty() => list.order.push(rest.to_owned()),
                "remove" if !rest.is_empty() => list.removed.push(rest.to_owned()),
                "keep" => list.kept.extend(Kept::parse(rest)),
                "recent" => list
                    .recent
                    .extend(Kept::parse(rest).filter(|k| !k.is_store_path())),
                "stack" if !rest.is_empty() => list.stacks.push(rest.to_owned()),
                "group" => list.groups.extend(Group::parse(rest)),
                _ => {}
            }
        }
        list
    }

    fn to_text(&self) -> String {
        let mut text = String::from("# Limani's dock: its order, kept apps and removed pins.\n");
        for key in &self.order {
            text += &format!("order {key}\n");
        }
        for app in &self.kept {
            text += &format!("keep {}\n", app.to_line());
        }
        for key in &self.removed {
            text += &format!("remove {key}\n");
        }
        for app in &self.recent {
            text += &format!("recent {}\n", app.to_line());
        }
        for folder in &self.stacks {
            text += &format!("stack {folder}\n");
        }
        for group in &self.groups {
            text += &format!("group {}\n", group.to_line());
        }
        text
    }
}

impl Group {
    /// Reads the tab-separated fields of a `group` line: its id, its name, then its apps.
    fn parse(fields: &str) -> Option<Self> {
        let mut fields = fields.split('\t');
        let id = fields.next().filter(|id| !id.is_empty())?;
        let name = fields.next()?;
        let members: Vec<String> = fields
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
            .collect();
        (!members.is_empty()).then(|| Group {
            id: id.to_owned(),
            name: name.to_owned(),
            members,
        })
    }

    fn to_line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut line = format!("{}\t{}", clean(&self.id), clean(&self.name));
        for member in &self.members {
            line += &format!("\t{}", clean(member));
        }
        line
    }
}

impl Kept {
    /// Reads the tab-separated fields of a `keep` or `recent` line.
    pub fn parse(fields: &str) -> Option<Self> {
        let fields: Vec<&str> = fields.split('\t').collect();
        let [name, target, aumid, exe] = fields[..] else {
            return None;
        };
        if target.is_empty() {
            return None;
        }
        let optional = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        Some(Kept {
            name: name.to_owned(),
            target: target.to_owned(),
            aumid: optional(aumid),
            exe: optional(exe),
        })
    }

    /// Whether it names a Store app by its program's path, as Limani up to 0.9.2 could: the
    /// name is the file's, and the path stops working when the app updates.
    pub fn is_store_path(&self) -> bool {
        self.aumid.is_none() && self.target.to_lowercase().contains(r"\windowsapps\")
    }

    pub fn to_line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        format!(
            "{}\t{}\t{}\t{}",
            clean(&self.name),
            clean(&self.target),
            clean(self.aumid.as_deref().unwrap_or("")),
            clean(self.exe.as_deref().unwrap_or(""))
        )
    }
}

/// The start of a spacer's key in the dock's order: a blank gap between icons.
pub const SPACER: &str = "::spacer-";
/// The start of a small spacer's key: a gap half as wide.
pub const SMALL_SPACER: &str = "::small-spacer-";

pub fn is_spacer(key: &str) -> bool {
    key.starts_with(SPACER) || key.starts_with(SMALL_SPACER)
}

pub fn is_small_spacer(key: &str) -> bool {
    key.starts_with(SMALL_SPACER)
}

/// A key for a new spacer (`small` or not), unlike any in `order`.
pub fn new_spacer(order: &[String], small: bool) -> String {
    let prefix = if small { SMALL_SPACER } else { SPACER };
    let next = order
        .iter()
        .filter_map(|k| k.strip_prefix(prefix)?.parse::<u32>().ok())
        .max()
        .map_or(1, |n| n + 1);
    format!("{prefix}{next}")
}

/// The dock's own apps in its order: the taskbar's pins and the kept apps, less the removed
/// pins, with a spacer (made by `spacer`) wherever the order has one.
pub fn docked<T>(
    pins: Vec<T>,
    kept: Vec<T>,
    list: &DockList,
    key: impl Fn(&T) -> String,
    spacer: impl Fn(&str) -> T,
) -> Vec<T> {
    let mut docked: Vec<T> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let gaps: Vec<T> = list
        .order
        .iter()
        .filter(|k| is_spacer(k))
        .map(|k| spacer(k))
        .collect();
    for app in pins.into_iter().chain(kept).chain(gaps) {
        let k = key(&app);
        if list.removed.contains(&k) || seen.contains(&k) {
            continue;
        }
        seen.push(k);
        docked.push(app);
    }
    docked.sort_by_key(|app| {
        let k = key(app);
        list.order
            .iter()
            .position(|o| *o == k)
            .unwrap_or(usize::MAX)
    });
    docked
}

fn path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Limani").join("dock.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("limani-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_saved_over_the_file() {
        let dir = folder("dock-unreadable");
        let file = dir.join("dock.txt");
        // A folder in the file's place: it is there and can't be read.
        std::fs::create_dir(&file).unwrap();
        let list = DockList::read_from(&file);
        assert!(list.unreadable);
        assert!(file.is_dir());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_list_that_could_not_be_read_does_not_save_over_the_file() {
        let dir = folder("dock-no-save");
        let file = dir.join("dock.txt");
        let mut list = DockList::default();
        list.order.push("a".to_owned());
        // Saved as usual when the file was read, or was not there.
        list.save_to(&file);
        assert_eq!(DockList::read_from(&file).order, ["a"]);
        // The same list, from a file that couldn't be read, leaves the file alone.
        std::fs::write(&file, "order kept\n").unwrap();
        let unreadable = DockList {
            unreadable: true,
            ..list
        };
        unreadable.save_to(&file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "order kept\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_list_saved_as_utf16_keeps_its_pins() {
        let dir = folder("dock-utf16");
        let file = dir.join("dock.txt");
        let text = "order Εικόνα\norder Notepad\n";
        let bytes: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        std::fs::write(&file, bytes).unwrap();
        let list = DockList::read_from(&file);
        assert!(!list.unreadable);
        assert_eq!(list.order, ["Εικόνα", "Notepad"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recent_store_apps_known_only_by_path_are_dropped() {
        let path = r"c:\program files\windowsapps\a.notepad_1.0_x64__b\notepad.exe";
        let id = r"shell:AppsFolder\a.notepad_b!app";
        let list = DockList::parse(&format!(
            "recent notepad\t{path}\t\t{path}\nrecent Notepad\t{id}\ta.notepad_b!app\t{path}\n"
        ));
        assert_eq!(list.recent.len(), 1);
        assert_eq!(list.recent[0].name, "Notepad");
    }

    fn keys(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn list(order: &[&str], removed: &[&str]) -> DockList {
        DockList {
            order: keys(order),
            kept: Vec::new(),
            removed: keys(removed),
            recent: Vec::new(),
            stacks: Vec::new(),
            groups: Vec::new(),
            unreadable: false,
        }
    }

    fn arrange(pins: &[&str], kept: &[&str], l: &DockList) -> Vec<String> {
        docked(keys(pins), keys(kept), l, |k| k.clone(), |k| k.to_owned())
    }

    #[test]
    fn spacers_sit_where_the_order_puts_them() {
        let l = list(&["a", "::spacer-1", "b"], &[]);
        assert_eq!(
            arrange(&["a", "b", "c"], &[], &l),
            keys(&["a", "::spacer-1", "b", "c"])
        );
        assert_eq!(new_spacer(&l.order, false), "::spacer-2");
        assert_eq!(new_spacer(&[], false), "::spacer-1");
        assert_eq!(new_spacer(&l.order, true), "::small-spacer-1");
        assert!(is_spacer("::small-spacer-1") && is_small_spacer("::small-spacer-1"));
        assert!(!is_small_spacer("::spacer-1"));
    }

    #[test]
    fn follows_the_taskbar_until_told_otherwise() {
        assert_eq!(
            arrange(&["a", "b", "c"], &[], &list(&[], &[])),
            keys(&["a", "b", "c"])
        );
    }

    #[test]
    fn keeps_its_own_order_and_puts_new_pins_last() {
        let l = list(&["c", "a", "b"], &[]);
        assert_eq!(
            arrange(&["a", "b", "c", "d"], &[], &l),
            keys(&["c", "a", "b", "d"])
        );
    }

    #[test]
    fn removed_pins_stay_out_and_kept_apps_join() {
        let l = list(&["k", "a"], &["b"]);
        assert_eq!(
            arrange(&["a", "b", "c"], &["k"], &l),
            keys(&["k", "a", "c"])
        );
    }

    #[test]
    fn a_kept_app_that_gets_pinned_shows_once() {
        assert_eq!(
            arrange(&["a", "k"], &["k"], &list(&[], &[])),
            keys(&["a", "k"])
        );
    }

    #[test]
    fn saved_list_reads_back_the_same() {
        let l = DockList {
            order: keys(&[
                r"c:\program files\app one\app.exe",
                "microsoft.windows.photos_x!app",
            ]),
            kept: vec![
                Kept {
                    name: "App One".into(),
                    target: r"C:\Program Files\App One\app.exe".into(),
                    aumid: None,
                    exe: Some(r"c:\program files\app one\app.exe".into()),
                },
                Kept {
                    name: "Photos".into(),
                    target: r"shell:AppsFolder\Microsoft.Windows.Photos_x!App".into(),
                    aumid: Some("microsoft.windows.photos_x!app".into()),
                    exe: None,
                },
            ],
            removed: keys(&["some app"]),
            recent: vec![Kept {
                name: "Paint".into(),
                target: r"shell:AppsFolder\Microsoft.Paint_x!App".into(),
                aumid: Some("microsoft.paint_x!app".into()),
                exe: None,
            }],
            stacks: vec![r"C:\Users\me\Documents".into()],
            groups: vec![Group {
                id: "2".into(),
                name: "Work".into(),
                members: keys(&["a", r"c:\program files\app one\app.exe"]),
            }],
            unreadable: false,
        };
        assert_eq!(DockList::parse(&l.to_text()), l);
    }

    fn kept(name: &str) -> Kept {
        Kept {
            name: name.into(),
            target: name.into(),
            aumid: None,
            exe: None,
        }
    }

    #[test]
    fn recent_apps_are_newest_first_each_once_and_three_at_most() {
        let key = |k: &Kept| k.name.clone();
        let mut recent = Vec::new();
        add_recent(&mut recent, vec![kept("a"), kept("b")], key);
        assert_eq!(recent, vec![kept("b"), kept("a")]);
        add_recent(&mut recent, vec![kept("a")], key);
        assert_eq!(recent, vec![kept("a"), kept("b")]);
        add_recent(&mut recent, vec![kept("c"), kept("d")], key);
        assert_eq!(recent, vec![kept("d"), kept("c"), kept("a")]);
    }

    #[test]
    fn a_new_group_gets_an_id_and_name_of_its_own() {
        assert_eq!(new_group(&[]), ("1".into(), "Group 1".into()));
        let groups = vec![Group {
            id: "4".into(),
            name: "Group 4".into(),
            members: keys(&["a"]),
        }];
        assert_eq!(new_group(&groups), ("5".into(), "Group 5".into()));
        assert_eq!(groups[0].key(), "::group:4");
    }

    #[test]
    fn a_group_with_no_apps_is_skipped() {
        let l = DockList::parse("group 1\tEmpty\ngroup \tNo id\ta\ngroup 2\tOne\ta\n");
        assert_eq!(l.groups.len(), 1);
        assert_eq!(l.groups[0].name, "One");
    }

    #[test]
    fn broken_lines_are_skipped() {
        let l = DockList::parse("order\nkeep only\tthree\tfields\nremove \nnonsense here\n");
        assert_eq!(l, DockList::default());
    }
}
