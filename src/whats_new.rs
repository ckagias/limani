//! What's new: the card Limani Settings shows once after an update, the next time it's opened.

use std::path::{Path, PathBuf};

use crate::files::Read;
use crate::update::Version;

/// The version the highlights are of; a version without its own shows no card. At a release,
/// both change together.
pub const VERSION: &str = "0.9.21";
pub const HIGHLIGHTS: [&str; 4] = [
    "Spotlight's calculator gets more sums right, and search finds Greek names without accents.",
    "The Dock and menu bar follow a change of display scale, and music no longer hides tray icons.",
    "Quick Look opens desktop files with Space, and wraps long lines of text.",
    "Uninstalling asks whether to keep your settings or remove everything.",
];

/// The release's page, with everything that changed.
pub fn page() -> String {
    format!("{}/releases/tag/v{VERSION}", env!("CARGO_PKG_REPOSITORY"))
}

/// Where the last version whose news was seen is kept: a file of its own beside the settings,
/// so that restoring or importing settings doesn't bring the card back.
fn record() -> Option<PathBuf> {
    crate::settings::path().map(|settings| settings.with_file_name("version.txt"))
}

/// Records a new install, which has nothing to catch up on. To be called before the settings
/// are first read, as reading them writes them where there are none.
pub fn note_install() {
    if let (Some(settings), Some(record)) = (crate::settings::path(), record()) {
        note_install_at(&settings, &record);
    }
}

fn note_install_at(settings: &Path, record: &Path) {
    let missing = |path: &Path| matches!(path.try_exists(), Ok(false));
    if missing(settings) && missing(record) {
        let _ = crate::files::write(record, env!("CARGO_PKG_VERSION"));
    }
}

/// Whether the card is due. Asking records it as seen, so it's due only once.
pub fn take() -> bool {
    record().is_some_and(|record| take_at(&record, env!("CARGO_PKG_VERSION"), VERSION))
}

/// `own` is the version running, `news` the one the highlights are of.
fn take_at(record: &Path, own: &str, news: &str) -> bool {
    if own != news {
        return false;
    }
    let seen = match crate::files::read(record) {
        Read::Text(text) => Version::parse(text.trim()),
        // Versions before the card recorded nothing.
        Read::Missing => None,
        Read::Unreadable => return false,
    };
    // Shown only if it can be recorded, or it would come back every time.
    seen < Version::parse(own) && crate::files::write(record, own).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("limani-news-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_update_shows_the_card_once() {
        let dir = folder("update");
        let record = dir.join("version.txt");
        // From a version that recorded nothing.
        assert!(take_at(&record, "0.9.21", "0.9.21"));
        assert!(!take_at(&record, "0.9.21", "0.9.21"));
        // And from one that did.
        assert!(take_at(&record, "0.9.22", "0.9.22"));
        // Going back to an older one shows nothing.
        assert!(!take_at(&record, "0.9.21", "0.9.21"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_version_without_highlights_shows_no_card() {
        let dir = folder("none");
        let record = dir.join("version.txt");
        assert!(!take_at(&record, "0.9.22", "0.9.21"));
        assert!(!record.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_install_has_nothing_to_catch_up_on() {
        let dir = folder("install");
        let (settings, record) = (dir.join("settings.ini"), dir.join("version.txt"));
        note_install_at(&settings, &record);
        assert!(!take_at(
            &record,
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION")
        ));
        // Settings already there make it an update, which is left to the card.
        std::fs::remove_file(&record).unwrap();
        std::fs::write(&settings, "").unwrap();
        note_install_at(&settings, &record);
        assert!(!record.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_highlights_are_not_of_an_older_version() {
        assert!(Version::parse(VERSION) >= Version::parse(env!("CARGO_PKG_VERSION")));
    }
}
