//! Which controls Control Center shows and in what order, as Edit Controls arranges them.
//! The controls fill a grid four round buttons wide, each in the first place it fits.

/// Something Control Center can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wifi,
    Music,
    Bluetooth,
    Nearby,
    TaskView,
    Mirroring,
    DarkMode,
    Screenshot,
    Focus,
    Display,
    Sound,
    QuickSettings,
}

/// Every control, in the order they're offered for adding.
pub const ALL: [Kind; 12] = [
    Kind::Wifi,
    Kind::Music,
    Kind::Bluetooth,
    Kind::Nearby,
    Kind::TaskView,
    Kind::Mirroring,
    Kind::DarkMode,
    Kind::Screenshot,
    Kind::Focus,
    Kind::Display,
    Kind::Sound,
    Kind::QuickSettings,
];

/// How many columns the grid has.
pub const COLUMNS: usize = 4;

impl Kind {
    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Wifi => "wifi",
            Kind::Music => "now_playing",
            Kind::Bluetooth => "bluetooth",
            Kind::Nearby => "nearby_sharing",
            Kind::TaskView => "task_view",
            Kind::Mirroring => "screen_mirroring",
            Kind::DarkMode => "dark_mode",
            Kind::Screenshot => "screenshot",
            Kind::Focus => "do_not_disturb",
            Kind::Display => "display",
            Kind::Sound => "sound",
            Kind::QuickSettings => "quick_settings",
        }
    }

    /// Its name where it's offered for adding.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Wifi => "Wi-Fi",
            Kind::Music => "Now Playing",
            Kind::Bluetooth => "Bluetooth",
            Kind::Nearby => "Nearby",
            Kind::TaskView => "Task View",
            Kind::Mirroring => "Mirroring",
            Kind::DarkMode => "Dark Mode",
            Kind::Screenshot => "Screenshot",
            Kind::Focus => "Do Not Disturb",
            Kind::Display => "Display",
            Kind::Sound => "Sound",
            Kind::QuickSettings => "Quick Settings",
        }
    }

    /// How many columns and rows of the grid it takes; a display's slider takes one row for
    /// each screen.
    pub fn span(self) -> (usize, usize) {
        match self {
            Kind::Wifi | Kind::Bluetooth | Kind::Nearby | Kind::Focus => (2, 1),
            Kind::Music => (2, 2),
            Kind::Display | Kind::Sound => (COLUMNS, 1),
            _ => (1, 1),
        }
    }
}

/// The controls shown, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrangement {
    /// The first `len` are the ones shown; the rest are never looked at.
    items: [Kind; ALL.len()],
    len: usize,
}

impl Default for Arrangement {
    /// Everything but Windows' Quick Settings, laid out as macOS Tahoe's.
    fn default() -> Self {
        Self::of(&ALL[..ALL.len() - 1])
    }
}

impl Arrangement {
    fn of(kinds: &[Kind]) -> Self {
        let mut arrangement = Self { items: ALL, len: 0 };
        for &kind in kinds {
            arrangement.add(kind);
        }
        // So that two with the same controls are equal.
        arrangement.clear_rest();
        arrangement
    }

    fn clear_rest(&mut self) {
        self.items[self.len..].fill(Kind::Wifi);
    }

    pub fn shown(&self) -> &[Kind] {
        &self.items[..self.len]
    }

    /// The ones that can be added.
    pub fn hidden(&self) -> Vec<Kind> {
        ALL.into_iter()
            .filter(|kind| !self.shown().contains(kind))
            .collect()
    }

    /// Puts `kind` at the end, unless it's shown already.
    pub fn add(&mut self, kind: Kind) {
        if !self.shown().contains(&kind) {
            self.items[self.len] = kind;
            self.len += 1;
        }
    }

    pub fn remove(&mut self, kind: Kind) {
        if let Some(at) = self.shown().iter().position(|&k| k == kind) {
            self.items.copy_within(at + 1..self.len, at);
            self.len -= 1;
            self.clear_rest();
        }
    }

    /// Moves `kind` to where `to` is: after it when it came from before it, and before it
    /// when it came from after.
    pub fn move_to(&mut self, kind: Kind, to: Kind) {
        let at = |k| self.shown().iter().position(|&other| other == k);
        let (Some(from), Some(to)) = (at(kind), at(to)) else {
            return;
        };
        if from < to {
            self.items[from..=to].rotate_left(1);
        } else {
            self.items[to..=from].rotate_right(1);
        }
    }

    pub fn move_to_end(&mut self, kind: Kind) {
        if self.shown().contains(&kind) {
            self.remove(kind);
            self.add(kind);
        }
    }

    /// Swaps one control for another in the same place.
    pub fn replace(&mut self, old: Kind, new: Kind) {
        if !self.shown().contains(&new)
            && let Some(at) = self.shown().iter().position(|&k| k == old)
        {
            self.items[at] = new;
        }
    }

    /// As the settings file has it: the names, comma-separated.
    pub fn to_text(self) -> String {
        let names: Vec<&str> = self.shown().iter().map(|k| k.key()).collect();
        names.join(", ")
    }

    /// Reads `to_text`'s names, passing over unknown and repeated ones.
    pub fn parse(text: &str) -> Self {
        let kinds: Vec<Kind> = text
            .split(',')
            .filter_map(|name| ALL.into_iter().find(|k| k.key() == name.trim()))
            .collect();
        Self::of(&kinds)
    }
}

/// Where each of `spans` (columns, rows) goes in the grid, as (column, row): in turn, the
/// first place from the top left that is free.
pub fn pack(spans: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut taken: Vec<[bool; COLUMNS]> = Vec::new();
    spans
        .iter()
        .map(|&(wide, tall)| {
            let free = |taken: &[[bool; COLUMNS]], column: usize, row: usize| {
                (row..row + tall).all(|r| {
                    taken
                        .get(r)
                        .is_none_or(|cells| !cells[column..column + wide].contains(&true))
                })
            };
            let (column, row) = (0..)
                .flat_map(|row| (0..=COLUMNS - wide).map(move |column| (column, row)))
                .find(|&(column, row)| free(&taken, column, row))
                .unwrap_or_default();
            if taken.len() < row + tall {
                taken.resize(row + tall, [false; COLUMNS]);
            }
            for cells in &mut taken[row..row + tall] {
                cells[column..column + wide].fill(true);
            }
            (column, row)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_packs_as_macos_has_it() {
        let shown = Arrangement::default();
        // Without the sliders, which have rows to themselves.
        let spans: Vec<_> = shown.shown()[..9].iter().map(|k| k.span()).collect();
        assert_eq!(
            pack(&spans),
            [
                (0, 0),
                (2, 0),
                (0, 1),
                (0, 2),
                (2, 2),
                (3, 2),
                (0, 3),
                (1, 3),
                (2, 3)
            ]
        );
        assert_eq!(shown.hidden(), [Kind::QuickSettings]);
    }

    #[test]
    fn controls_are_removed_added_and_moved() {
        let mut shown = Arrangement::parse("wifi, sound, dark_mode");
        shown.remove(Kind::Sound);
        assert_eq!(shown.shown(), [Kind::Wifi, Kind::DarkMode]);
        shown.add(Kind::Sound);
        shown.add(Kind::Sound);
        assert_eq!(shown.shown(), [Kind::Wifi, Kind::DarkMode, Kind::Sound]);
        shown.move_to(Kind::Sound, Kind::Wifi);
        assert_eq!(shown.shown(), [Kind::Sound, Kind::Wifi, Kind::DarkMode]);
        shown.move_to(Kind::Sound, Kind::DarkMode);
        assert_eq!(shown.shown(), [Kind::Wifi, Kind::DarkMode, Kind::Sound]);
        shown.move_to_end(Kind::Wifi);
        assert_eq!(shown.shown(), [Kind::DarkMode, Kind::Sound, Kind::Wifi]);
        shown.replace(Kind::Sound, Kind::Focus);
        assert_eq!(shown.shown(), [Kind::DarkMode, Kind::Focus, Kind::Wifi]);
    }

    #[test]
    fn the_saved_list_reads_back_and_skips_what_it_does_not_know() {
        let mut shown = Arrangement::default();
        shown.remove(Kind::Music);
        assert_eq!(Arrangement::parse(&shown.to_text()), shown);
        assert_eq!(
            Arrangement::parse("wifi, teapot, wifi").shown(),
            [Kind::Wifi]
        );
        assert!(Arrangement::parse("").shown().is_empty());
    }
}
