//! What's playing, for the menu bar's Now Playing item: the song or video an app reports to
//! Windows' media controls (the ones the volume flyout shows), and buttons to control it.
//! A background thread listens for changes, so nothing is polled.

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
const ART: u32 = 80;

/// What a click in the Now Playing menu asks for.
#[derive(Clone, Copy)]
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

enum Event {
    /// Another app's session became the current one.
    SessionChanged,
    /// The title or playback state changed.
    Changed,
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
        let mut watched: Option<(Session, i64, i64)> = None;
        let mut event = Event::SessionChanged;
        loop {
            if let Event::SessionChanged = event {
                if let Some((session, properties, playback)) = watched.take() {
                    let _ = session.RemoveMediaPropertiesChanged(properties);
                    let _ = session.RemovePlaybackInfoChanged(playback);
                }
                watched = manager
                    .GetCurrentSession()
                    .ok()
                    .and_then(|session| watch(&session, &events).map(|(a, b)| (session, a, b)));
            }
            let now = watched.as_ref().and_then(|(session, _, _)| read(session));
            let changed = NOW
                .lock()
                .map(|mut current| std::mem::replace(&mut *current, now.clone()) != now)
                .unwrap_or(false);
            if changed {
                unsafe {
                    let _ =
                        PostMessageW(Some(HWND(notify as *mut _)), message, WPARAM(0), LPARAM(0));
                }
            }
            match received.recv() {
                Ok(next) => event = next,
                Err(_) => return,
            }
        }
    });
}

/// Listens to `session`'s title and playback changes; returns the tokens to stop.
fn watch(session: &Session, events: &Sender<Event>) -> Option<(i64, i64)> {
    let (a, b) = (events.clone(), events.clone());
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
    Some((properties, playback))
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
