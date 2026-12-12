//! The menu bar's timer: one countdown, which can be paused. It lasts as long as Limani
//! runs.

use std::time::{Duration, Instant};

/// The lengths the menu offers, in minutes, and their names.
pub const LENGTHS: [(u64, &str); 6] = [
    (1, "1 Minute"),
    (5, "5 Minutes"),
    (10, "10 Minutes"),
    (15, "15 Minutes"),
    (30, "30 Minutes"),
    (60, "1 Hour"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Timer {
    #[default]
    Idle,
    /// Counting down to `end`.
    Running { end: Instant },
    /// Stopped with this much to go.
    Paused { left: Duration },
}

impl Timer {
    pub fn start(length: Duration, now: Instant) -> Timer {
        Timer::Running { end: now + length }
    }

    /// Time to go; None while there's no timer.
    pub fn left(self, now: Instant) -> Option<Duration> {
        match self {
            Timer::Idle => None,
            Timer::Running { end } => Some(end.saturating_duration_since(now)),
            Timer::Paused { left } => Some(left),
        }
    }

    pub fn paused(self) -> bool {
        matches!(self, Timer::Paused { .. })
    }

    /// Pauses a running timer, or carries on a paused one.
    pub fn toggle(self, now: Instant) -> Timer {
        match self {
            Timer::Running { .. } => Timer::Paused {
                left: self.left(now).unwrap_or_default(),
            },
            Timer::Paused { left } => Timer::start(left, now),
            Timer::Idle => Timer::Idle,
        }
    }

    /// Whether it has just run out.
    pub fn done(self, now: Instant) -> bool {
        matches!(self, Timer::Running { end } if now >= end)
    }
}

/// Time to go as the bar writes it, "4:59" or "1:00:00", a started second counting whole.
pub fn text(left: Duration) -> String {
    let seconds = left.as_millis().div_ceil(1000) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_counts_down_pauses_and_runs_out() {
        let now = Instant::now();
        let second = Duration::from_secs(1);
        let timer = Timer::start(60 * second, now);
        assert_eq!(timer.left(now + 10 * second), Some(50 * second));
        let paused = timer.toggle(now + 10 * second);
        assert!(paused.paused());
        assert_eq!(paused.left(now + 500 * second), Some(50 * second));
        let going = paused.toggle(now + 500 * second);
        assert!(!going.done(now + 549 * second));
        assert!(going.done(now + 550 * second));
        assert_eq!(Timer::Idle.left(now), None);
    }

    #[test]
    fn the_time_left_reads_as_a_clock() {
        assert_eq!(text(Duration::from_secs(60)), "1:00");
        assert_eq!(text(Duration::from_millis(299_100)), "5:00");
        assert_eq!(text(Duration::from_secs(5)), "0:05");
        assert_eq!(text(Duration::from_secs(3600)), "1:00:00");
    }
}
