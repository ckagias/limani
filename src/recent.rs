//! The system menu's Recent Items, as on macOS: the apps opened lately, newest first, and the
//! documents Windows lists in its Recent folder. The apps are noted by Limani itself and kept
//! in `%APPDATA%\Limani\recent-items.txt`; "Clear Menu" only hides what came before it, so
//! File Explorer's own recent files stay as they are.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::dock_list::Kept;

/// The most apps and documents kept to list; the menu shows as many as the setting says.
pub const MAX: usize = 20;

#[derive(Default)]
pub struct Recent {
    /// Apps opened lately, newest first.
    pub apps: Vec<Kept>,
    /// When "Clear Menu" was last chosen, in seconds since 1970: documents opened before it
    /// aren't listed.
    cleared: u64,
    /// The file was there but couldn't be read, so this is empty and mustn't replace it.
    unreadable: bool,
}

impl Recent {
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

    fn save(&self) {
        if let Some(path) = path() {
            self.save_to(&path);
        }
    }

    /// Saves to `path`, unless the file there couldn't be read: this is empty only for that,
    /// and would replace what the file holds.
    fn save_to(&self, path: &Path) {
        if !self.unreadable {
            let _ = crate::files::write(path, &self.to_text());
        }
    }

    fn parse(text: &str) -> Self {
        let mut recent = Self::default();
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("app", rest)) => recent
                    .apps
                    .extend(Kept::parse(rest).filter(|k| !k.is_store_path())),
                Some(("cleared", at)) => recent.cleared = at.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
        recent.apps.truncate(MAX);
        recent
    }

    fn to_text(&self) -> String {
        let mut text = String::from("# Limani's Recent Items: apps opened lately, newest first.\n");
        text += &format!("cleared {}\n", self.cleared);
        for app in &self.apps {
            text += &format!("app {}\n", app.to_line());
        }
        text
    }

    /// Puts apps just opened at the front, each once, and saves if anything changed.
    pub fn note_opened(&mut self, opened: Vec<Kept>) {
        if opened.is_empty() {
            return;
        }
        let before = self.apps.clone();
        for app in opened {
            self.apps.retain(|a| a.target != app.target);
            self.apps.insert(0, app);
        }
        self.apps.truncate(MAX);
        if self.apps != before {
            self.save();
        }
    }

    /// Empties the menu: no apps, and no documents opened before now.
    pub fn clear(&mut self) {
        self.apps.clear();
        self.cleared = now();
        self.save();
    }

    /// The documents opened lately, newest first: Windows' Recent folder holds a shortcut to
    /// each file and folder opened, named after it. Folders (names without an extension) are
    /// left out, as macOS lists them apart.
    pub fn documents(&self) -> Vec<PathBuf> {
        let Some(folder) =
            std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Recent"))
        else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut found: Vec<(u64, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let opened = entry.metadata().ok()?.modified().ok()?;
                let opened = opened.duration_since(UNIX_EPOCH).ok()?.as_secs();
                (is_document_link(&path) && opened >= self.cleared).then_some((opened, path))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        found.into_iter().take(MAX).map(|(_, path)| path).collect()
    }
}

/// Whether `path` is a shortcut in the Recent folder to a file, judged by its name: "Notes.txt.lnk".
fn is_document_link(path: &Path) -> bool {
    let is_link = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    let inner = path.file_stem().map(Path::new);
    is_link && inner.and_then(Path::extension).is_some()
}

/// The name a Recent folder shortcut stands for: "Notes.txt.lnk" is "Notes.txt".
pub fn document_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn path() -> Option<PathBuf> {
    Some(crate::settings::path()?.with_file_name("recent-items.txt"))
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
    fn a_menu_that_could_not_be_read_does_not_save_over_the_file() {
        let dir = folder("recent-no-save");
        let file = dir.join("recent-items.txt");
        let mut recent = Recent::default();
        recent.cleared = 7;
        recent.save_to(&file);
        assert_eq!(Recent::read_from(&file).cleared, 7);
        std::fs::write(&file, "cleared 99\n").unwrap();
        recent.unreadable = true;
        recent.save_to(&file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "cleared 99\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_menu_that_cannot_be_read_is_not_saved_over_the_file() {
        let dir = folder("recent-unreadable");
        let file = dir.join("recent-items.txt");
        std::fs::create_dir(&file).unwrap();
        let recent = Recent::read_from(&file);
        assert!(recent.unreadable);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn app(name: &str) -> Kept {
        Kept {
            name: name.to_owned(),
            target: format!(r"C:\{name}.exe"),
            aumid: None,
            exe: None,
        }
    }

    #[test]
    fn the_file_keeps_apps_in_order_and_the_clear_time() {
        let recent = Recent {
            apps: vec![app("A"), app("B")],
            cleared: 42,
            unreadable: false,
        };
        let back = Recent::parse(&recent.to_text());
        assert_eq!(back.apps, recent.apps);
        assert_eq!(back.cleared, 42);
    }

    #[test]
    fn only_shortcuts_to_files_count_as_documents() {
        assert!(is_document_link(Path::new(r"C:\R\Notes.txt.lnk")));
        assert!(!is_document_link(Path::new(r"C:\R\Downloads.lnk")));
        assert!(!is_document_link(Path::new(r"C:\R\Notes.txt")));
        assert_eq!(document_name(Path::new(r"C:\R\Notes.txt.lnk")), "Notes.txt");
    }
}
