//! What's playing, for the menu bar's Now Playing item: the song or video an app reports to
//! Windows' media controls (the ones the volume flyout shows), and buttons to control it.
//! A background thread listens for changes, so nothing is polled.
//! It also keeps the song's position, for the Now Playing panel's progress bar.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use tiny_skia::Pixmap;

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    /// The app playing it, by its app ID.
    pub app: String,
    pub playing: bool,
    /// The track's picture, `ART` pixels square, if the app gives one.
    pub art: Option<Arc<Pixmap>>,
}

/// The side of a track's picture, in pixels.
const ART: u32 = 128;

/// What a click on a player's button asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
}

static NOW: Mutex<Option<NowPlaying>> = Mutex::new(None);

/// What's playing, as of the last change.
pub fn now_playing() -> Option<NowPlaying> {
    NOW.lock().ok()?.clone()
}

/// Windows' times count tenths of a microsecond.
const TICKS: f64 = 10_000_000.0;

/// How far along the song is, as the app last reported it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    /// Where the song starts, and how long it is, in seconds.
    start: f64,
    pub length: f64,
    /// Seconds into the song when it was reported, and when that was, in Windows' ticks.
    position: f64,
    updated: i64,
    /// Seconds of song to a second, while it plays.
    rate: f64,
    playing: bool,
    /// The app lets the position be set.
    pub can_seek: bool,
}

impl Timeline {
    /// Seconds into the song at `now`, in Windows' ticks: it has moved on since the report
    /// if it's playing.
    pub fn position_at(&self, now: i64) -> f64 {
        let since = if self.playing && self.updated > 0 {
            (now - self.updated).max(0) as f64 / TICKS
        } else {
            0.0
        };
        (self.position + since * self.rate).clamp(0.0, self.length)
    }
}

static TIMELINE: Mutex<Option<Timeline>> = Mutex::new(None);

/// `read`, unless it was reported before the place already known for the same song, as one
/// from before a seek is: the song stays where it was taken to.
fn latest(known: Option<Timeline>, read: Option<Timeline>) -> Option<Timeline> {
    match (known, read) {
        (Some(known), Some(read))
            if read.updated < known.updated && read.length == known.length =>
        {
            Some(Timeline {
                position: known.position,
                updated: known.updated,
                ..read
            })
        }
        (_, read) => read,
    }
}

/// How far along what's playing is; None if the app doesn't say.
pub fn timeline() -> Option<Timeline> {
    *TIMELINE.lock().ok()?
}

/// The time now, in Windows' ticks.
pub fn ticks() -> i64 {
    let time = unsafe { GetSystemTimeAsFileTime() };
    (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime)
}

enum Event {
    /// Another app's session became the current one.
    SessionChanged,
    /// The title or playback state changed.
    Changed,
    /// The position moved.
    Moved,
}

/// Starts listening, posting `message` to `notify` whenever what's playing changes.
pub fn start(notify: HWND, message: u32) {
    let notify = notify.0 as usize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(manager) = Manager::RequestAsync().and_then(|op| op.join()) else {
            return;
        };
        let (events, received) = channel::<Event>();
        let on_session = events.clone();
        let _ = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = on_session.send(Event::SessionChanged);
            Ok(())
        }));
        let mut watched: Option<(Session, [i64; 3])> = None;
        let mut event = Event::SessionChanged;
        // When the song was last seen to start playing again, in ticks.
        let mut resumed = 0;
        let mut was_playing = None;
        loop {
            if let Event::SessionChanged = event {
                if let Some((session, [properties, playback, moved])) = watched.take() {
                    let _ = session.RemoveMediaPropertiesChanged(properties);
                    let _ = session.RemovePlaybackInfoChanged(playback);
                    let _ = session.RemoveTimelinePropertiesChanged(moved);
                }
                watched = manager
                    .GetCurrentSession()
                    .ok()
                    .and_then(|session| watch(&session, &events).map(|t| (session, t)));
                was_playing = None;
                resumed = 0;
            }
            let session = watched.as_ref().map(|(session, _)| session);
            let mut timeline = session.and_then(read_timeline);
            if let Some(timeline) = &mut timeline {
                // An app may not report afresh when it carries on, and the time it was
                // paused would then count as played.
                if was_playing == Some(false) && timeline.playing {
                    resumed = ticks();
                }
                was_playing = Some(timeline.playing);
                if timeline.updated > 0 {
                    timeline.updated = timeline.updated.max(resumed);
                }
            }
            if let Ok(mut current) = TIMELINE.lock() {
                *current = latest(*current, timeline);
            }
            // A moved position says nothing new about the song, whose picture would be
            // decoded again for nothing.
            if !matches!(event, Event::Moved) {
                let now = session.and_then(read);
                let changed = NOW
                    .lock()
                    .map(|mut current| std::mem::replace(&mut *current, now.clone()) != now)
                    .unwrap_or(false);
                if changed {
                    let hwnd = HWND(notify as *mut _);
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
                    }
                }
            }
            match received.recv() {
                Ok(next) => event = next,
                Err(_) => return,
            }
        }
    });
}

/// Listens to `session`'s title, playback and position changes; returns the tokens to stop.
fn watch(session: &Session, events: &Sender<Event>) -> Option<[i64; 3]> {
    let (a, b, c) = (events.clone(), events.clone(), events.clone());
    let properties = session
        .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = a.send(Event::Changed);
            Ok(())
        }))
        .ok()?;
    let playback = session
        .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = b.send(Event::Changed);
            Ok(())
        }))
        .ok()?;
    let moved = session
        .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = c.send(Event::Moved);
            Ok(())
        }))
        .ok()?;
    Some([properties, playback, moved])
}

fn read_timeline(session: &Session) -> Option<Timeline> {
    let times = session.GetTimelineProperties().ok()?;
    let seconds = |ticks: i64| ticks as f64 / TICKS;
    let start = seconds(times.StartTime().ok()?.duration);
    let length = seconds(times.EndTime().ok()?.duration) - start;
    // An app that keeps no position reports an empty song.
    if length <= 0.0 {
        return None;
    }
    let info = session.GetPlaybackInfo().ok()?;
    Some(Timeline {
        start,
        length,
        position: seconds(times.Position().ok()?.duration) - start,
        updated: times.LastUpdatedTime().map_or(0, |t| t.universal_time),
        rate: info
            .PlaybackRate()
            .and_then(|rate| rate.Value())
            .unwrap_or(1.0),
        playing: info.PlaybackStatus().is_ok_and(|s| s == Status::Playing),
        can_seek: info
            .Controls()
            .and_then(|c| c.IsPlaybackPositionEnabled())
            .unwrap_or(false),
    })
}

/// Asks the app to go to `seconds` into the song. The panel shows it there straight away.
pub fn seek(seconds: f64) {
    let Ok(mut current) = TIMELINE.lock() else {
        return;
    };
    let Some(timeline) = current.as_mut() else {
        return;
    };
    let seconds = seconds.clamp(0.0, timeline.length);
    (timeline.position, timeline.updated) = (seconds, ticks());
    let ticks = ((timeline.start + seconds) * TICKS) as i64;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(session) = Manager::RequestAsync()
            .and_then(|op| op.join())
            .and_then(|manager| manager.GetCurrentSession())
        else {
            return;
        };
        let _ = session
            .TryChangePlaybackPositionAsync(ticks)
            .and_then(|op| op.join());
    });
}

fn read(session: &Session) -> Option<NowPlaying> {
    let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = properties.Title().ok()?.to_string_lossy();
    if title.trim().is_empty() {
        return None;
    }
    let playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .is_ok_and(|status| status == Status::Playing);
    Some(NowPlaying {
        title,
        artist: properties
            .Artist()
            .map(|a| a.to_string_lossy())
            .unwrap_or_default(),
        app: session
            .SourceAppUserModelId()
            .map(|a| a.to_string_lossy())
            .unwrap_or_default(),
        playing,
        art: art(&properties),
    })
}

/// The picture the app gives for the track, cut to a square from its middle.
fn art(properties: &Properties) -> Option<Arc<Pixmap>> {
    let stream = properties.Thumbnail().ok()?.OpenReadAsync().ok()?;
    let stream = stream.join().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
    let (width, height) = (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
    let scale = ART as f32 / width.min(height).max(1) as f32;
    let width = ((width as f32 * scale).round() as u32).max(ART);
    let height = ((height as f32 * scale).round() as u32).max(ART);
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(width).ok()?;
    transform.SetScaledHeight(height).ok()?;
    transform
        .SetBounds(BitmapBounds {
            X: (width - ART) / 2,
            Y: (height - ART) / 2,
            Width: ART,
            Height: ART,
        })
        .ok()?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .join()
        .ok()?
        .DetachPixelData()
        .ok()?;
    let mut picture = Pixmap::new(ART, ART)?;
    (pixels.len() == picture.data().len()).then(|| {
        picture.data_mut().copy_from_slice(&pixels);
        Arc::new(picture)
    })
}

/// Asks the app that's playing to play, pause or skip. Done on its own thread, since the
/// app may take a moment to answer.
pub fn send(command: Command) {
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(session) = Manager::RequestAsync()
            .and_then(|op| op.join())
            .and_then(|manager| manager.GetCurrentSession())
        else {
            return;
        };
        let asked = match command {
            Command::PlayPause => session.TryTogglePlayPauseAsync(),
            Command::Next => session.TrySkipNextAsync(),
            Command::Previous => session.TrySkipPreviousAsync(),
        };
        let _ = asked.and_then(|op| op.join());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_moves_on_only_while_playing() {
        let mut timeline = Timeline {
            start: 0.0,
            length: 200.0,
            position: 60.0,
            updated: 1_000 * TICKS as i64,
            rate: 1.0,
            playing: true,
            can_seek: true,
        };
        let later = |seconds: i64| (1_000 + seconds) * TICKS as i64;
        assert_eq!(timeline.position_at(later(5)), 65.0);
        assert_eq!(
            timeline.position_at(later(500)),
            200.0,
            "no further than its end"
        );
        assert_eq!(timeline.position_at(later(-5)), 60.0);
        timeline.playing = false;
        assert_eq!(timeline.position_at(later(5)), 60.0);
        // Without a time for the report there's nothing to count from.
        timeline = Timeline {
            playing: true,
            updated: 0,
            ..timeline
        };
        assert_eq!(timeline.position_at(later(5)), 60.0);
    }

    #[test]
    fn a_report_from_before_a_seek_does_not_put_the_song_back() {
        let at = |position, updated, length| {
            Some(Timeline {
                start: 0.0,
                length,
                position,
                updated,
                rate: 1.0,
                playing: true,
                can_seek: true,
            })
        };
        let sought = at(90.0, 200, 180.0);
        assert_eq!(latest(sought, at(10.0, 100, 180.0)), sought);
        let newer = at(91.0, 300, 180.0);
        assert_eq!(latest(sought, newer), newer);
        let another = at(0.0, 100, 240.0);
        assert_eq!(latest(sought, another), another);
    }
}
