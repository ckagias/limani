//! The bars of the music visualizer: how loud each stretch of pitch is in what the PC is
//! playing. A thread listens to the default output through Windows' loopback (a copy of what
//! goes to the speakers, kept in this process and never stored or sent), turns the latest
//! stretch of it into bars with a Fourier transform, and keeps the latest bars for the panel
//! to draw. It runs only while the panel that shows it is open.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, DEVICE_STATE_ACTIVE,
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};

/// How many bars there are.
pub const BARS: usize = 28;
/// How many samples each transform looks at.
const WINDOW: usize = 1024;
/// A new look is taken after this many new samples.
const HOP: usize = 512;
/// The lowest and highest pitch shown, in hertz.
const LOW: f32 = 50.0;
const HIGH: f32 = 14_000.0;
/// What a bar shows at its lowest and highest, in decibels below a full-scale tone.
const FLOOR_DB: f32 = -66.0;
/// Quiet at the high end is boosted, as music's loudness falls with pitch: decibels for each
/// doubling of the pitch.
const TILT_DB: f32 = 3.0;
/// How much of the way a bar that falls goes down at each look.
const FALL: f32 = 0.25;

pub struct Tap {
    stop: Arc<AtomicBool>,
    bars: Arc<Mutex<[f32; BARS]>>,
    thread: Option<JoinHandle<()>>,
}

impl Tap {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let bars = Arc::new(Mutex::new([0.0; BARS]));
        let thread = {
            let (stop, bars) = (stop.clone(), bars.clone());
            std::thread::Builder::new()
                .name("visualizer".into())
                .spawn(move || listen(&stop, &bars))
                .ok()
        };
        Self { stop, bars, thread }
    }

    /// How high each bar is, from 0 to 1.
    pub fn bars(&self) -> [f32; BARS] {
        self.bars.lock().map_or([0.0; BARS], |bars| *bars)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the samples of the output are made of.
#[derive(Clone, Copy)]
enum Samples {
    Float,
    Short,
}

/// How often it looks for the output the sound is on, in the 20 ms steps of its listening.
const LOOK_EVERY: u32 = 15;
/// An output whose own meter reads more than this has sound on it.
const QUIET: f32 = 0.0005;

fn listen(stop: &AtomicBool, bars: &Mutex<[f32; BARS]>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    // It listens to the output in use, and starts again on the new one when that changes (the
    // headphones unplugged, the sound moved to a TV) or when Windows cuts the stream off.
    while !stop.load(Ordering::Relaxed) {
        let _ = capture(stop, bars);
        if let Ok(mut bars) = bars.lock() {
            *bars = [0.0; BARS];
        }
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    unsafe { CoUninitialize() };
}

/// The id Windows files an output under.
fn id_of(device: &IMMDevice) -> Option<String> {
    unsafe {
        let id = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0.cast()));
        text
    }
}

/// The outputs' own meters, kept between looks: finding them again each time costs more than
/// reading them.
struct Meters {
    list: Vec<(String, IMMDevice, Option<IAudioMeterInformation>)>,
    /// Looks since the list of outputs was made.
    age: u32,
}

/// The list of outputs is made again after this many looks, to notice one plugged in.
const LIST_EVERY: u32 = 10;

/// The output the sound is on. Windows lets each app play on its own output, so this is not
/// always the one it calls the default: it is `current` while that has sound on it, else the
/// loudest of the outputs that do, else `current`, else the default for music.
fn sounding(
    devices: &IMMDeviceEnumerator,
    meters: &mut Meters,
    current: Option<&str>,
) -> Option<IMMDevice> {
    unsafe {
        if meters.list.is_empty() || meters.age >= LIST_EVERY {
            meters.age = 0;
            meters.list.clear();
            if let Ok(all) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                for i in 0..all.GetCount().unwrap_or(0) {
                    let Ok(device) = all.Item(i) else { continue };
                    let Some(id) = id_of(&device) else { continue };
                    let meter = device.Activate(CLSCTX_ALL, None).ok();
                    meters.list.push((id, device, meter));
                }
            }
        }
        meters.age += 1;
        let mut best: Option<(f32, &IMMDevice)> = None;
        let mut kept = None;
        for (id, device, meter) in &meters.list {
            let peak = meter
                .as_ref()
                .and_then(|m| m.GetPeakValue().ok())
                .unwrap_or(0.0);
            if current == Some(id.as_str()) {
                if peak > QUIET {
                    return Some(device.clone());
                }
                kept = Some(device);
            } else if peak > QUIET && best.is_none_or(|(loudest, _)| peak > loudest) {
                best = Some((peak, device));
            }
        }
        best.map(|(_, device)| device)
            .or(kept)
            .cloned()
            .or_else(|| devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok())
    }
}

/// Listens until `stop`, or until the sound is on another output or the stream gives out;
/// None if the output can't be listened to.
fn capture(stop: &AtomicBool, bars: &Mutex<[f32; BARS]>) -> Option<()> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let mut meters = Meters {
            list: Vec::new(),
            age: 0,
        };
        let device = sounding(&devices, &mut meters, None)?;
        let listening_to = id_of(&device)?;
        let mut looked = 0;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
        let format = client.GetMixFormat().ok()?;
        let layout = layout_of(format);
        let started = match layout {
            Some(_) => client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    2_000_000,
                    0,
                    format,
                    None,
                )
                .is_ok(),
            None => false,
        };
        CoTaskMemFree(Some(format.cast()));
        let (kind, channels, rate) = layout.filter(|_| started)?;
        let capture: IAudioCaptureClient = client.GetService().ok()?;
        client.Start().ok()?;
        let mut samples: Vec<f32> = Vec::with_capacity(WINDOW * 2);
        let mut fresh = 0;
        let mut shown = [0.0f32; BARS];
        let reach = reach(rate);
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
            looked += 1;
            if looked >= LOOK_EVERY {
                looked = 0;
                let now = sounding(&devices, &mut meters, Some(&listening_to))?;
                if id_of(&now)? != listening_to {
                    break;
                }
            }
            let mut heard = false;
            while capture.GetNextPacketSize().ok()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .ok()?;
                // Flag 2 is silence: the buffer holds nothing worth reading.
                let silent = flags & 2 != 0 || data.is_null();
                for frame in 0..frames as usize {
                    let level = if silent {
                        0.0
                    } else {
                        mono(data, frame, kind, channels)
                    };
                    samples.push(level);
                }
                fresh += frames as usize;
                heard = true;
                capture.ReleaseBuffer(frames).ok()?;
            }
            if samples.len() > WINDOW {
                samples.drain(..samples.len() - WINDOW);
            }
            if samples.len() == WINDOW && fresh >= HOP {
                fresh = 0;
                let now = analyse(&samples, &reach);
                follow(&mut shown, &now);
            } else if !heard {
                // Nothing is playing: the bars settle.
                follow(&mut shown, &[0.0; BARS]);
            }
            if let Ok(mut bars) = bars.lock() {
                *bars = shown;
            }
        }
        let _ = client.Stop();
    }
    Some(())
}

/// The sample type, channel count and rate of the output's format.
unsafe fn layout_of(format: *const WAVEFORMATEX) -> Option<(Samples, usize, u32)> {
    if format.is_null() {
        return None;
    }
    // The structure is packed, so each field is read out where it lies.
    let (bits, channels, rate) = unsafe {
        (
            std::ptr::addr_of!((*format).wBitsPerSample).read_unaligned(),
            std::ptr::addr_of!((*format).nChannels).read_unaligned(),
            std::ptr::addr_of!((*format).nSamplesPerSec).read_unaligned(),
        )
    };
    let kind = match bits {
        32 => Samples::Float,
        16 => Samples::Short,
        _ => return None,
    };
    (channels > 0).then_some((kind, usize::from(channels), rate))
}

/// Frame `frame` of the buffer, its channels averaged.
unsafe fn mono(data: *const u8, frame: usize, kind: Samples, channels: usize) -> f32 {
    let mut sum = 0.0;
    for channel in 0..channels {
        let at = frame * channels + channel;
        sum += unsafe {
            match kind {
                Samples::Float => data.cast::<f32>().add(at).read_unaligned(),
                Samples::Short => f32::from(data.cast::<i16>().add(at).read_unaligned()) / 32768.0,
            }
        };
    }
    sum / channels as f32
}

/// Each bar rises to a louder look at once and falls from it a little at a time.
fn follow(shown: &mut [f32; BARS], now: &[f32; BARS]) {
    for (shown, now) in shown.iter_mut().zip(now) {
        *shown = if now > shown {
            *shown + (now - *shown) * 0.7
        } else {
            *shown - (*shown - now) * FALL
        };
    }
}

/// The 28 bars gathered into four, from bass to treble, each in whole steps from 0 to `steps`.
pub fn four(bars: &[f32; BARS], steps: u8) -> [u8; 4] {
    // Where each of the four starts: the bass and the lower middle take fewer of the bars, as
    // they are the ones that carry the beat.
    const EDGES: [usize; 5] = [0, 5, 12, 20, BARS];
    let mut four = [0; 4];
    for (i, out) in four.iter_mut().enumerate() {
        let part = &bars[EDGES[i]..EDGES[i + 1]];
        let level = part.iter().sum::<f32>() / part.len() as f32;
        *out = (level.clamp(0.0, 1.0) * f32::from(steps)).round() as u8;
    }
    four
}

/// The stretch of transform results each bar looks at, from its first result to just past its
/// last, for output played at `rate` samples a second.
pub fn reach(rate: u32) -> [(usize, usize); BARS] {
    let width = rate as f32 / WINDOW as f32;
    let top = WINDOW / 2 - 1;
    let mut reach = [(0, 0); BARS];
    let mut from = 1;
    for (i, bar) in reach.iter_mut().enumerate() {
        let edge = |n: usize| LOW * (HIGH / LOW).powf(n as f32 / BARS as f32);
        let low = ((edge(i) / width).round() as usize).max(from).min(top);
        let high = ((edge(i + 1) / width).round() as usize).clamp(low + 1, top + 1);
        *bar = (low, high);
        from = high.min(top);
    }
    reach
}

/// How high each bar is for `samples`, which are `WINDOW` of them: from 0 to 1.
pub fn analyse(samples: &[f32], reach: &[(usize, usize); BARS]) -> [f32; BARS] {
    let mut re = [0.0f32; WINDOW];
    let mut im = [0.0f32; WINDOW];
    for (i, (re, sample)) in re.iter_mut().zip(samples).enumerate() {
        // A Hann window, so the ends of the stretch don't smear into every bar.
        let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos();
        *re = sample * hann;
    }
    transform(&mut re, &mut im);
    let mut bars = [0.0; BARS];
    for (i, (bar, &(low, high))) in bars.iter_mut().zip(reach).enumerate() {
        // A tone as loud as can be reads 1 here.
        let loudest = (low..high)
            .map(|n| re[n].hypot(im[n]) / (WINDOW as f32 / 4.0))
            .fold(0.0, f32::max);
        let pitch = LOW * (HIGH / LOW).powf((i as f32 + 0.5) / BARS as f32);
        let db = 20.0 * loudest.max(1e-6).log10() + TILT_DB * (pitch / 100.0).log2();
        *bar = ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0);
    }
    bars
}

/// A Fourier transform in place; the length is a power of two.
fn transform(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        let (step_re, step_im) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let t_re = re[b] * w_re - im[b] * w_im;
                let t_im = re[b] * w_im + im[b] * w_re;
                re[b] = re[a] - t_re;
                im[b] = im[a] - t_im;
                re[a] += t_re;
                im[a] += t_im;
                let next = w_re * step_re - w_im * step_im;
                w_im = w_re * step_im + w_im * step_re;
                w_re = next;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, rate: f32, loudness: f32) -> Vec<f32> {
        (0..WINDOW)
            .map(|i| loudness * (std::f32::consts::TAU * hertz * i as f32 / rate).sin())
            .collect()
    }

    /// Listens for three seconds to whatever the PC plays and says how high the bars got.
    #[test]
    #[ignore]
    fn listens_to_the_output() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let cpu = || {
            let (mut c, mut e, mut k, mut u) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            unsafe {
                let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
            }
            let ticks =
                |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            (ticks(k) + ticks(u)) as f64 / 10_000.0
        };
        let tap = Tap::start();
        let before = cpu();
        let mut highest = [0.0f32; BARS];
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(33));
            for (high, bar) in highest.iter_mut().zip(tap.bars()) {
                *high = high.max(bar);
            }
        }
        println!("highest of each bar: {highest:.2?}");
        println!(
            "tap CPU: {:.2}% of one core over 10 s",
            (cpu() - before) / 10000.0 * 100.0
        );
    }

    /// Says what each output of this PC plays in, and whether it can be listened to.
    #[test]
    #[ignore]
    fn lists_the_outputs() {
        use windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let all = devices
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .unwrap();
            for i in 0..all.GetCount().unwrap() {
                let device = all.Item(i).unwrap();
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
                let format = client.GetMixFormat().unwrap();
                let (tag, bits, channels, rate, size) = (
                    std::ptr::addr_of!((*format).wFormatTag).read_unaligned(),
                    std::ptr::addr_of!((*format).wBitsPerSample).read_unaligned(),
                    std::ptr::addr_of!((*format).nChannels).read_unaligned(),
                    std::ptr::addr_of!((*format).nSamplesPerSec).read_unaligned(),
                    std::ptr::addr_of!((*format).cbSize).read_unaligned(),
                );
                let sub = if tag == 0xFFFE && size >= 22 {
                    format.cast::<u8>().add(24).cast::<u32>().read_unaligned()
                } else {
                    0
                };
                let started = client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK,
                        2_000_000,
                        0,
                        format,
                        None,
                    )
                    .map(|_| "ok".to_string())
                    .unwrap_or_else(|e| format!("{e}"));
                println!(
                    "output {i}: tag {tag:#x} subformat {sub} bits {bits} channels {channels} rate {rate} -> loopback {started}; layout {}",
                    layout_of(format).is_some()
                );
                CoTaskMemFree(Some(format.cast()));
            }
        }
    }

    /// For two seconds, what each output's own meter says and what listening to it gets.
    #[test]
    #[ignore]
    fn compares_meter_and_loopback() {
        use windows::Win32::Media::Audio::DEVICE_STATE_ACTIVE;
        use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let default = devices
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()
                .and_then(|d| id_of(&d));
            let all = devices
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .unwrap();
            let mut rows = Vec::new();
            for i in 0..all.GetCount().unwrap() {
                let device = all.Item(i).unwrap();
                let meter: Option<IAudioMeterInformation> = device.Activate(CLSCTX_ALL, None).ok();
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
                let format = client.GetMixFormat().unwrap();
                let (_, channels, _) = layout_of(format).unwrap();
                let _ = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    2_000_000,
                    0,
                    format,
                    None,
                );
                CoTaskMemFree(Some(format.cast()));
                let capture: Option<IAudioCaptureClient> = client.GetService().ok();
                let started = client.Start().is_ok();
                let is_default = id_of(&device) == default;
                rows.push((
                    i, is_default, meter, client, capture, started, channels, 0usize, 0usize,
                    0.0f32, 0.0f32,
                ));
            }
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(20));
                for row in rows.iter_mut() {
                    if let Some(meter) = &row.2 {
                        row.10 = row.10.max(meter.GetPeakValue().unwrap_or(0.0));
                    }
                    let Some(capture) = &row.4 else { continue };
                    while capture.GetNextPacketSize().unwrap_or(0) > 0 {
                        let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                        if capture
                            .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                            .is_err()
                        {
                            break;
                        }
                        row.7 += frames as usize;
                        if flags & 2 != 0 {
                            row.8 += frames as usize;
                        } else if !data.is_null() {
                            for f in 0..frames as usize {
                                row.9 = row.9.max(mono(data, f, Samples::Float, row.6).abs());
                            }
                        }
                        let _ = capture.ReleaseBuffer(frames);
                    }
                }
            }
            for row in &rows {
                println!(
                    "output {}{}: meter peak {:.4}; loopback started {} frames {} of them flagged silent {} loudest sample {:.4}",
                    row.0,
                    if row.1 { " (default for music)" } else { "" },
                    row.10,
                    row.5,
                    row.7,
                    row.8,
                    row.9
                );
                let _ = row.3.Stop();
            }
        }
    }

    #[test]
    fn silence_shows_nothing() {
        let bars = analyse(&vec![0.0; WINDOW], &reach(48_000));
        assert!(bars.iter().all(|&bar| bar == 0.0));
    }

    #[test]
    fn a_tone_lifts_the_bar_of_its_pitch_above_the_others() {
        let reach = reach(48_000);
        for hertz in [110.0, 440.0, 1760.0, 7040.0] {
            let bars = analyse(&tone(hertz, 48_000.0, 0.5), &reach);
            let top = bars
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(i, _)| i)
                .unwrap();
            let bin = (hertz / (48_000.0 / WINDOW as f32)).round() as usize;
            let (low, high) = reach[top];
            assert!(
                (low.saturating_sub(1)..=high).contains(&bin),
                "{hertz} Hz lit bar {top}, which looks at {low}..{high}, not bin {bin}"
            );
            assert!(bars[top] > 0.6, "{hertz} Hz only reached {}", bars[top]);
        }
    }

    #[test]
    fn louder_music_makes_taller_bars() {
        let reach = reach(48_000);
        let quiet = analyse(&tone(440.0, 48_000.0, 0.02), &reach);
        let loud = analyse(&tone(440.0, 48_000.0, 0.5), &reach);
        assert!(loud.iter().sum::<f32>() > quiet.iter().sum::<f32>());
    }

    #[test]
    fn every_bar_looks_at_something_and_they_run_in_order() {
        for rate in [44_100, 48_000, 96_000] {
            let reach = reach(rate);
            for pair in reach.windows(2) {
                assert!(pair[0].0 < pair[0].1, "an empty bar at {rate}");
                assert!(pair[0].0 <= pair[1].0, "bars out of order at {rate}");
            }
            assert!(reach[BARS - 1].1 <= WINDOW / 2);
        }
    }

    #[test]
    fn four_bars_cover_all_28_in_whole_steps() {
        assert_eq!(four(&[0.0; BARS], 12), [0; 4]);
        assert_eq!(four(&[1.0; BARS], 12), [12; 4]);
        let mut bars = [0.0; BARS];
        bars[..5].fill(1.0);
        assert_eq!(four(&bars, 12), [12, 0, 0, 0]);
    }

    #[test]
    fn a_bar_rises_fast_and_falls_slowly() {
        let mut shown = [0.0; BARS];
        follow(&mut shown, &[1.0; BARS]);
        assert!(shown[0] > 0.6);
        let high = shown[0];
        follow(&mut shown, &[0.0; BARS]);
        assert!(shown[0] < high && shown[0] > high * 0.5);
    }
}
