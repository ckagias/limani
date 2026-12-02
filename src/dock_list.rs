//! The dock's own changes to the taskbar's pins: its order, the apps kept in it that aren't
//! pinned, and the pins taken out of it. Kept in `%APPDATA%\Limani\dock.txt`, one entry per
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
        path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.to_text());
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
                "keep" => {
                    let fields: Vec<&str> = rest.split('\t').collect();
                    let [name, target, aumid, exe] = fields[..] else {
                        continue;
                    };
                    if target.is_empty() {
                        continue;
                    }
                    let optional = |s: &str| (!s.is_empty()).then(|| s.to_owned());
                    list.kept.push(Kept {
                        name: name.to_owned(),
                        target: target.to_owned(),
                        aumid: optional(aumid),
                        exe: optional(exe),
                    });
                }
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
            let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
            text += &format!(
                "keep {}\t{}\t{}\t{}\n",
                clean(&app.name),
                clean(&app.target),
                clean(app.aumid.as_deref().unwrap_or("")),
                clean(app.exe.as_deref().unwrap_or(""))
            );
        }
        for key in &self.removed {
            text += &format!("remove {key}\n");
        }
        text
    }
}

/// The apps the dock keeps: the taskbar's pins without the ones taken out, then the kept
/// apps that aren't pinned, all in the dock's order. Apps the order doesn't mention follow in
/// the order they came, so a new pin lands at the end as it does on the taskbar.
pub fn docked<T>(
    pins: Vec<T>,
    kept: Vec<T>,
    list: &DockList,
    key: impl Fn(&T) -> String,
) -> Vec<T> {
    let mut docked: Vec<T> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for app in pins.into_iter().chain(kept) {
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

    fn keys(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn list(order: &[&str], removed: &[&str]) -> DockList {
        DockList {
            order: keys(order),
            kept: Vec::new(),
            removed: keys(removed),
        }
    }

    fn arrange(pins: &[&str], kept: &[&str], l: &DockList) -> Vec<String> {
        docked(keys(pins), keys(kept), l, |k| k.clone())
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
        };
        assert_eq!(DockList::parse(&l.to_text()), l);
    }

    #[test]
    fn broken_lines_are_skipped() {
        let l = DockList::parse("order\nkeep only\tthree\tfields\nremove \nnonsense here\n");
        assert_eq!(l, DockList::default());
    }
}
