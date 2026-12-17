//! What the menu bar's readout of the computer shows: how busy the processor is, how much
//! memory is in use and how fast the network moves. Nothing is read unless the bar asks.

use std::collections::HashMap;
use std::time::Instant;

use windows::Win32::Foundation::{FILETIME, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

/// What one look found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// How busy the processor has been since the last look, from 0 to 100.
    pub cpu: u8,
    /// Bytes of memory in use, and how many there are.
    pub used: u64,
    pub total: u64,
    /// Bytes a second since the last look.
    pub down: u64,
    pub up: u64,
}

impl Usage {
    /// The share of memory in use, from 0 to 100.
    pub fn memory(&self) -> u8 {
        percent(self.used, self.total)
    }
}

/// The counters Windows only ever adds to, as they stood at one look.
struct Counters {
    at: Instant,
    idle: u64,
    /// Kernel and user time together; the idle time is part of the kernel's.
    spent: u64,
    /// Bytes received and sent by each network adapter.
    adapters: HashMap<u64, (u64, u64)>,
}

/// Looks at the computer, telling what happened since the look before.
#[derive(Default)]
pub struct Sampler {
    last: Option<Counters>,
}

impl Sampler {
    /// Takes a look. The first one has nothing to compare with, so it says the processor and
    /// network are still.
    pub fn read(&mut self) -> Usage {
        let now = counters();
        let (used, total) = memory();
        let mut usage = Usage {
            used,
            total,
            ..Usage::default()
        };
        if let Some(last) = &self.last {
            usage.cpu = busy(
                now.idle.saturating_sub(last.idle),
                now.spent.saturating_sub(last.spent),
            );
            let seconds = now.at.duration_since(last.at).as_secs_f64();
            (usage.down, usage.up) = speeds(&last.adapters, &now.adapters, seconds);
        }
        self.last = Some(now);
        usage
    }

    /// Forgets the last look, so that the next one starts afresh.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

fn percent(part: u64, whole: u64) -> u8 {
    if whole == 0 {
        return 0;
    }
    ((part as f64 / whole as f64 * 100.0).round() as u8).min(100)
}

/// The share of `spent` processor time that wasn't `idle`.
fn busy(idle: u64, spent: u64) -> u8 {
    percent(spent.saturating_sub(idle), spent)
}

/// Bytes a second received and sent over `seconds`. An adapter that wasn't there at both looks
/// is left out, as its whole count would read as one burst.
fn speeds(
    before: &HashMap<u64, (u64, u64)>,
    after: &HashMap<u64, (u64, u64)>,
    seconds: f64,
) -> (u64, u64) {
    if seconds <= 0.0 {
        return (0, 0);
    }
    let (mut down, mut up) = (0u64, 0u64);
    for (adapter, &(received, sent)) in after {
        if let Some(&(was_received, was_sent)) = before.get(adapter) {
            down += received.saturating_sub(was_received);
            up += sent.saturating_sub(was_sent);
        }
    }
    (
        (down as f64 / seconds).round() as u64,
        (up as f64 / seconds).round() as u64,
    )
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

fn counters() -> Counters {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    Counters {
        at: Instant::now(),
        idle: ticks(idle),
        spent: ticks(kernel) + ticks(user),
        adapters: adapters(),
    }
}

/// Bytes of memory in use and in all, as Task Manager counts them.
fn memory() -> (u64, u64) {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() {
        return (0, 0);
    }
    (
        status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        status.ullTotalPhys,
    )
}

/// The bytes each real network adapter has received and sent. Virtual adapters and Windows'
/// filter layers are left out, as they count the same traffic again.
fn adapters() -> HashMap<u64, (u64, u64)> {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    let mut found = HashMap::new();
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table) != NO_ERROR || table.is_null() {
            return found;
        }
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for row in rows {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if flags & HARDWARE != 0 && flags & FILTER == 0 {
                found.insert(row.InterfaceLuid.Value, (row.InOctets, row.OutOctets));
            }
        }
        FreeMibTable(table as *const _);
    }
    found
}

/// A speed in three figures or fewer, as "0 KB/s", "12 KB/s" or "1.4 MB/s".
pub fn speed_text(bytes: u64) -> String {
    let mut value = bytes as f64 / 1000.0;
    let mut unit = "KB/s";
    for next in ["MB/s", "GB/s"] {
        if value < 999.5 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    if unit != "KB/s" && value < 9.95 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// An amount of memory in gigabytes of 1024 cubed bytes, as Windows counts them.
pub fn size_text(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / f64::from(1u32 << 30))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_is_the_time_not_idle() {
        assert_eq!(busy(75, 100), 25);
        assert_eq!(busy(0, 100), 100);
        assert_eq!(busy(100, 100), 0);
        assert_eq!(busy(0, 0), 0);
    }

    #[test]
    fn speeds_add_up_the_adapters_seen_twice() {
        let before = HashMap::from([(1, (1000, 500)), (2, (0, 0))]);
        let after = HashMap::from([(1, (5000, 1500)), (3, (900_000, 900_000))]);
        assert_eq!(speeds(&before, &after, 2.0), (2000, 500));
        assert_eq!(speeds(&before, &after, 0.0), (0, 0));
    }

    #[test]
    fn a_counter_that_starts_over_reads_as_still() {
        let before = HashMap::from([(1, (5000, 5000))]);
        let after = HashMap::from([(1, (10, 10))]);
        assert_eq!(speeds(&before, &after, 1.0), (0, 0));
    }

    #[test]
    fn speeds_read_short() {
        assert_eq!(speed_text(0), "0 KB/s");
        assert_eq!(speed_text(12_300), "12 KB/s");
        assert_eq!(speed_text(999_400), "999 KB/s");
        assert_eq!(speed_text(999_600), "1.0 MB/s");
        assert_eq!(speed_text(1_440_000), "1.4 MB/s");
        assert_eq!(speed_text(125_000_000), "125 MB/s");
        assert_eq!(speed_text(1_200_000_000), "1.2 GB/s");
    }

    #[test]
    fn memory_reads_in_gigabytes() {
        assert_eq!(size_text(16 << 30), "16.0 GB");
        let usage = Usage {
            used: 8,
            total: 32,
            ..Usage::default()
        };
        assert_eq!(usage.memory(), 25);
    }
}
