//! The report Settings copies for someone who is asking for help: which Limani and Windows,
//! how many screens, and the settings. Nothing else of the PC, and the user's name and
//! profile folder are never in it.

use crate::settings::Settings;

/// The report for `settings`.
pub fn report(settings: Settings) -> String {
    let mut text = format!(
        "Limani {}\n{}\n",
        env!("CARGO_PKG_VERSION"),
        crate::about::windows_version()
    );
    let screens = crate::shell::screens();
    let sizes: Vec<String> = screens
        .iter()
        .map(|s| {
            format!(
                "{}x{}",
                s.monitor.right - s.monitor.left,
                s.monitor.bottom - s.monitor.top
            )
        })
        .collect();
    text.push_str(&format!(
        "Screens: {} ({})\nDark mode: {}\n\nSettings:\n",
        screens.len(),
        sizes.join(", "),
        crate::theme::dark()
    ));
    for line in settings.to_text().lines() {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            text.push_str(line);
            text.push('\n');
        }
    }
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let user = std::env::var("USERNAME").unwrap_or_default();
    redact(&text, &profile, &user)
}

/// `text` with the profile folder as `%USERPROFILE%` and the user's name as `<user>`, whatever
/// the case it was written in.
fn redact(text: &str, profile: &str, user: &str) -> String {
    let mut text = text.to_owned();
    for (secret, stand_in) in [(profile, "%USERPROFILE%"), (user, "<user>")] {
        // A name too short would take letters out of other words.
        if secret.chars().count() < 3 {
            continue;
        }
        let lower = text.to_lowercase();
        let secret = secret.to_lowercase();
        // Lowercasing can change a text's length, and then the places found aren't its own.
        if lower.len() != text.len() {
            text = text.replace(&secret, stand_in);
            continue;
        }
        let mut done = String::new();
        let mut from = 0;
        while let Some(at) = lower[from..].find(&secret) {
            done.push_str(&text[from..from + at]);
            done.push_str(stand_in);
            from += at + secret.len();
        }
        done.push_str(&text[from..]);
        text = done;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_folder_and_the_user_name_are_left_out_in_any_case() {
        let text = r"in C:\Users\Alexandra Doe\Pictures, Alexandra's: c:\users\alexandra doe\x";
        let said = redact(text, r"C:\Users\Alexandra Doe", "Alexandra");
        assert!(!said.to_lowercase().contains("alexandra"), "{said}");
        assert_eq!(said.matches("%USERPROFILE%").count(), 2);
        // A short name is not worth cutting out of other words.
        assert_eq!(redact("an Al in a Hall", "", "Al"), "an Al in a Hall");
    }

    #[test]
    fn the_report_names_the_version_and_the_settings_and_nothing_personal() {
        let report = report(Settings::default());
        assert!(report.starts_with(&format!("Limani {}", env!("CARGO_PKG_VERSION"))));
        assert!(report.contains("icon_size = "));
        assert!(report.contains("Screens: "));
        // Windows' own version text starts with the name already.
        let second = report.lines().nth(1).unwrap_or_default();
        assert!(second.starts_with("Windows") && !second.starts_with("Windows Windows"));
        assert!(!report.contains('#'));
        for secret in [
            std::env::var("USERPROFILE").unwrap_or_default(),
            std::env::var("USERNAME").unwrap_or_default(),
        ] {
            if secret.chars().count() >= 3 {
                assert!(!report.to_lowercase().contains(&secret.to_lowercase()));
            }
        }
    }
}
