//! Icons the user picked for Dock apps in place of their own, as macOS lets you paste one over
//! an app's icon. Each picture is copied into `%APPDATA%\Limani\icons`, so moving or deleting
//! the original changes nothing, and `icons.txt` there names the copy for each app key.

use std::path::{Path, PathBuf};

use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};
use windows::Win32::UI::Shell::{ExtractIconExW, IShellItem, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::HSTRING;

/// The kinds of file the picker offers: pictures, icons, and programs to take the icon of.
pub const PICKABLE: &str = "*.png;*.ico;*.jpg;*.jpeg;*.bmp;*.gif;*.webp;*.exe;*.dll";

/// What the menu bar's own picture is kept under, beside the apps'.
pub const MENU_BAR_MARK: &str = "limani:menu-bar-mark";

fn dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Limani").join("icons"))
}

fn list_path() -> Option<PathBuf> {
    dir().map(|dir| dir.join("icons.txt"))
}

/// `key<TAB>file name` lines, the file inside the icons folder.
fn parse(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(key, file)| !key.is_empty() && !file.is_empty())
        .map(|(key, file)| (key.to_string(), file.to_string()))
        .collect()
}

fn to_text(list: &[(String, String)]) -> String {
    list.iter()
        .map(|(key, file)| format!("{key}\t{file}\n"))
        .collect()
}

/// The list as saved; None while the file is there but can't be read, when nothing may be
/// saved over it.
fn read() -> Option<Vec<(String, String)>> {
    match crate::files::read(&list_path()?) {
        crate::files::Read::Text(text) => Some(parse(&text)),
        crate::files::Read::Missing => Some(Vec::new()),
        crate::files::Read::Unreadable => None,
    }
}

fn write(list: &[(String, String)]) {
    let Some(path) = list_path() else { return };
    let _ = crate::files::write(&path, &to_text(list));
}

/// The picture chosen for the app with `key`, if there is one and it's still there.
pub fn file(key: &str) -> Option<PathBuf> {
    let name = read()?.into_iter().find(|(k, _)| k == key)?.1;
    let path = dir()?.join(name);
    path.is_file().then_some(path)
}

pub fn has(key: &str) -> bool {
    file(key).is_some()
}

/// A file name for `key`'s picture that no other app's uses: the key's hash and a count,
/// so picking a new picture never overwrites one being drawn.
fn file_name(key: &str, extension: &str, taken: &[(String, String)]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    let stem = format!("{:016x}", hasher.finish());
    (0u32..)
        .map(|n| format!("{stem}-{n}.{extension}"))
        .find(|name| taken.iter().all(|(_, file)| file != name))
        .unwrap_or_default()
}

fn shell_item(path: &Path) -> Option<IShellItem> {
    let name = HSTRING::from(path.as_os_str());
    unsafe { SHCreateItemFromParsingName(&name, None) }.ok()
}

/// Whether there's a picture to be had from the file: an icon inside it, or one Windows can
/// draw from what it holds. A damaged file, or one of another kind, would only get the blank
/// page or whatever else stands for its kind.
fn has_picture(path: &Path) -> bool {
    let name = HSTRING::from(path.as_os_str());
    let mut icon = HICON::default();
    let found = unsafe { ExtractIconExW(&name, 0, Some(&mut icon), None, 1) };
    if !icon.is_invalid() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
        return found > 0;
    }
    shell_item(path).is_some_and(|item| crate::icons::has_thumbnail(&item))
}

/// Copies `picture` in and uses it for the app with `key` from now on. Returns whether it
/// worked; a file with no picture in it changes nothing.
pub fn set(key: &str, picture: &Path) -> bool {
    if !has_picture(picture) {
        return false;
    }
    let Some(dir) = dir() else { return false };
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let extension = picture
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "png".into());
    let Some(mut list) = read() else { return false };
    let name = file_name(key, &extension, &list);
    if std::fs::copy(picture, dir.join(&name)).is_err() {
        return false;
    }
    let old = list
        .iter()
        .position(|(k, _)| k == key)
        .map(|at| list.remove(at).1);
    list.push((key.to_string(), name));
    write(&list);
    if let Some(old) = old {
        let _ = std::fs::remove_file(dir.join(old));
    }
    true
}

/// Goes back to the app's own icon.
pub fn clear(key: &str) {
    let Some(dir) = dir() else { return };
    let Some(mut list) = read() else { return };
    let Some(at) = list.iter().position(|(k, _)| k == key) else {
        return;
    };
    let (_, name) = list.remove(at);
    write(&list);
    let _ = std::fs::remove_file(dir.join(name));
}

/// The app's chosen picture at `size` by `size`, scaled to fit and centred.
pub fn load(key: &str, size: u32) -> Option<Pixmap> {
    let item = shell_item(&file(key)?)?;
    // A program's own icon; for a picture, the picture itself.
    let picture = crate::icons::thumbnail(&item, size)?;
    fit(&picture, size)
}

/// `picture` scaled to fit a `size`-pixel square, keeping its shape.
fn fit(picture: &Pixmap, size: u32) -> Option<Pixmap> {
    let (w, h) = (picture.width() as f32, picture.height() as f32);
    if picture.width() == size && picture.height() == size {
        return Some(picture.clone());
    }
    let mut square = Pixmap::new(size.max(1), size.max(1))?;
    let scale = size as f32 / w.max(h);
    let (x, y) = (
        (size as f32 - w * scale) / 2.0,
        (size as f32 - h * scale) / 2.0,
    );
    square.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        },
        Transform::from_scale(scale, scale).post_translate(x, y),
        None,
    );
    Some(square)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_with_a_picture_in_it_is_taken() {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let folder = std::env::temp_dir().join(format!("limani-picture-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let mut square = Pixmap::new(32, 32).unwrap();
        square.fill(tiny_skia::Color::from_rgba8(200, 30, 30, 255));
        let png = square.encode_png().unwrap();
        for (name, bytes) in [
            ("good.png", png.as_slice()),
            (
                "good.ico",
                include_bytes!("../assets/limani.ico").as_slice(),
            ),
        ] {
            assert!(has_picture(&write(name, bytes)), "{name}");
        }
        let junk = b"this is not a picture at all".repeat(8);
        for name in [
            "broken.ico",
            "broken.png",
            "broken.jpg",
            "notes.txt",
            "broken.exe",
        ] {
            assert!(!has_picture(&write(name, &junk)), "{name}");
        }
        assert!(has_picture(Path::new(r"C:\Windows\explorer.exe")));
        assert!(!has_picture(&folder.join("missing.png")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn list_round_trips() {
        let list = vec![
            (
                "Microsoft.Windows.Explorer".to_string(),
                "a-0.png".to_string(),
            ),
            (r"c:\apps\tool.exe".to_string(), "b-0.ico".to_string()),
        ];
        assert_eq!(parse(&to_text(&list)), list);
        assert!(parse("no tab here\n\tempty key\n").is_empty());
    }

    #[test]
    fn new_names_never_clash() {
        let first = file_name("app", "png", &[]);
        let taken = vec![("app".to_string(), first.clone())];
        let second = file_name("app", "png", &taken);
        assert_ne!(first, second);
        assert!(second.ends_with(".png"));
    }

    #[test]
    fn fits_any_shape_into_a_square() {
        let wide = Pixmap::new(40, 20).unwrap();
        let fitted = fit(&wide, 32).unwrap();
        assert_eq!((fitted.width(), fitted.height()), (32, 32));
    }
}
