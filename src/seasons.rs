//! Season effects: snow drifts down over the Dock's screen and settles in drifts along the
//! tops of the windows and the Dock. By choice it only falls while the PC has been left alone
//! for a while, and is gone again at the first touch of the keyboard or mouse. Moving the
//! pointer quickly through a drift sweeps the snow away in a spray; a window that is moved,
//! closed or minimized drops its snow.
//!
//! Every flake is a small picture the desktop compositor moves on its own thread, at the
//! screen's refresh rate, so falling snow costs Limani next to nothing: it only starts each
//! flake's fall and is told when it ends. The drifts are strips of pictures that are drawn
//! again, a little at a time, only while snow lands on them or is swept off. Limani looks at
//! the pointer and the windows as often as the screen shows a frame while something is being
//! swept or dragged, and a few times a second otherwise.
//!
//! The snow lives in one see-through window that the pointer passes through and that
//! screenshots leave out. Nothing is kept while the effect is off, and everything is let go
//! once it has ended. It stays away while a full-screen app is in front, while the PC is
//! locked, and while Windows' battery saver is on.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Foundation::{Size, TimeSpan};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionGraphicsDevice, Compositor, ContainerVisual,
    SpriteVisual, VisualCollection,
};
use windows::Win32::Foundation::{COLORREF, HMODULE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetCursorPos, GetForegroundWindow, HWND_TOPMOST, IsIconic, LWA_ALPHA,
    PostMessageW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowPos, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT,
};
use windows::core::{HSTRING, Interface, h, w};
use windows_numerics::{Vector2, Vector3};

/// The effects, in the order of the `season` setting: 0 is off, 1 and up are these.
pub const NAMES: [&str; 1] = ["snow"];

/// The Dock is told to look at the snow: sent by the thread that waits for the screen's frames.
pub const WM_SEASON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 25;

/// How long the PC must be left alone before the effect starts.
const IDLE_AFTER: Duration = Duration::from_secs(120);
/// How long it takes to appear and to leave.
const FADE_IN: Duration = Duration::from_millis(1800);
const FADE_OUT: Duration = Duration::from_millis(600);
/// How often the Dock looks at how long the PC has been left alone, while nothing shows.
pub const WAITING_MS: u32 = 1000;
/// One flake for each this many pixels of the screen.
const AREA_PER_FLAKE: f32 = 8000.0;
/// The flakes' colour: a white with a touch of blue.
const COLOUR: [f32; 3] = [236.0, 244.0, 255.0];
/// The flake pictures: radii from 1 to 3 pixels, in this many steps.
const SIZES: usize = 5;

/// The key of the Dock's drift, in place of a window's handle.
const DOCK_KEY: isize = -1;
/// A drift is measured in columns this many pixels wide.
const COLUMN: i32 = 2;
/// How much higher than its neighbour a column of snow may stand before it slumps.
const SLOPE: f32 = 1.1;
/// How high a drift grows, in pixels, and how many rows its picture has.
const DRIFT_MAX: f32 = 16.0;
const ROWS: i32 = 18;
/// How many flakes a second fall onto each pixel of a window's top edge.
const LEDGE_RATE: f32 = 0.018;
/// A window narrower than this gets no snow.
const LEDGE_MIN: i32 = 140;
/// How often the list of windows is made again, besides when Windows says they changed.
const WINDOWS_EVERY: Duration = Duration::from_millis(1500);
/// The most flakes and sparks alive at once.
const MOST_FLAKES: usize = 1600;
/// The pointer must move this fast, in pixels a second, to sweep snow away.
const SWEEP_SPEED: f32 = 140.0;
/// How long the Dock's frame thread waits between looks while nothing is happening.
const CALM_EVERY: Duration = Duration::from_millis(100);
/// How long after the last sign of activity the looks keep up with the screen.
const STAY_ACTIVE: Duration = Duration::from_millis(250);

static DOCK: AtomicIsize = AtomicIsize::new(0);
/// The frame thread is running, and a look it asked for hasn't been taken yet.
static PUMPING: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);
/// Cleared to make the frame thread end.
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Something is being swept or dragged: look at every frame of the screen.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Windows opened, closed, moved in the stack or were minimized since the last list.
static WINDOWS_CHANGED: AtomicBool = AtomicBool::new(false);

/// The windows changed: the snow makes its list again at its next look.
pub fn windows_changed() {
    WINDOWS_CHANGED.store(true, Ordering::Relaxed);
}

/// Asks the Dock to look at the snow, at every frame of the screen while `ACTIVE` and a few
/// times a second otherwise, until `RUNNING` is cleared.
fn pump() {
    RUNNING.store(true, Ordering::Relaxed);
    if PUMPING.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("season-frames".into())
        .spawn(|| {
            while RUNNING.load(Ordering::Relaxed) {
                if ACTIVE.load(Ordering::Relaxed) {
                    if unsafe { DwmFlush() }.is_err() {
                        std::thread::sleep(Duration::from_millis(7));
                    }
                } else {
                    std::thread::sleep(CALM_EVERY);
                }
                if !PENDING.swap(true, Ordering::Relaxed) {
                    let dock = HWND(DOCK.load(Ordering::Relaxed) as *mut _);
                    unsafe {
                        let _ = PostMessageW(Some(dock), WM_SEASON, WPARAM(0), LPARAM(0));
                    }
                }
            }
            PUMPING.store(false, Ordering::Relaxed);
        });
}

/// A look the thread asked for has been taken.
pub fn frame_taken() {
    PENDING.store(false, Ordering::Relaxed);
}

/// How long nothing has been typed or clicked or moved.
fn idle() -> Duration {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return Duration::ZERO;
    }
    let now = unsafe { GetTickCount() };
    Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime)))
}

/// Windows' battery saver is on.
fn battery_saver() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.SystemStatusFlag == 1
}

/// The PC is locked (or no window is in front at all): the lock screen is another desktop,
/// and nothing there has the focus on this one.
fn locked() -> bool {
    unsafe { GetForegroundWindow() }.is_invalid()
}

/// A number from 0 up to 1.
fn random(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed >> 8) as f32 / (1u32 << 24) as f32
}

/// A window's frame as seen, or None if it can't be found, is minimized or is gone.
fn frame_of(hwnd: isize) -> Option<RECT> {
    let hwnd = HWND(hwnd as *mut _);
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    let mut frame = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    Some(frame)
}

/// The window the snow is drawn on, with what the compositor needs to draw it.
struct Stage {
    hwnd: HWND,
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    context: ID3D11DeviceContext,
    root: ContainerVisual,
    /// The drifts, under the flakes.
    drifts: VisualCollection,
    flakes: VisualCollection,
    /// A picture of a flake of each size, and its side in pixels.
    sprites: Vec<(CompositionDrawingSurface, f32)>,
    /// Flakes that have finished, ready to be sent again, of each size.
    spare: Vec<Vec<SpriteVisual>>,
    _target: DesktopWindowTarget,
}

impl Stage {
    fn new(area: RECT, scale: f32) -> windows::core::Result<Self> {
        unsafe {
            let compositor = crate::compositor::get()?;
            // Only to hand pictures over, so Windows' own software device does.
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let missing = || windows::core::Error::from(windows::Win32::Foundation::E_POINTER);
            let device = device.ok_or_else(missing)?;
            let graphics = compositor
                .cast::<ICompositorInterop>()?
                .CreateGraphicsDevice(&device)?;
            // A layered window, so that the pointer and clicks pass through it to the apps
            // below; the compositor draws it, so it has no surface of its own.
            let hwnd = crate::win::popup(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_NOREDIRECTIONBITMAP,
                w!("LimaniSeason"),
                w!("Limani"),
            )?;
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            let target = compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(hwnd, true)?;
            let root = compositor.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
            root.SetOpacity(0.0)?;
            target.SetRoot(&root)?;
            let drifts_layer = compositor.CreateContainerVisual()?;
            let flakes_layer = compositor.CreateContainerVisual()?;
            let layers = root.Children()?;
            layers.InsertAtTop(&drifts_layer)?;
            layers.InsertAtTop(&flakes_layer)?;
            let mut stage = Self {
                hwnd,
                compositor,
                graphics,
                context: context.ok_or_else(missing)?,
                root,
                drifts: drifts_layer.Children()?,
                flakes: flakes_layer.Children()?,
                sprites: Vec::new(),
                spare: vec![Vec::new(); SIZES],
                _target: target,
            };
            for size in 0..SIZES {
                let (side, bytes) = disc(radius_of(size, scale));
                let surface = stage.surface(side, side, &bytes)?;
                stage.sprites.push((surface, side as f32));
            }
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            Ok(stage)
        }
    }

    /// Hands a picture to the compositor: blue, green, red and alpha, already multiplied.
    fn surface(
        &self,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> windows::core::Result<CompositionDrawingSurface> {
        let surface = self.graphics.CreateDrawingSurface(
            Size {
                Width: width as f32,
                Height: height as f32,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        self.paint(&surface, width, height, bytes)?;
        Ok(surface)
    }

    /// Draws `bytes` over the whole of `surface`.
    fn paint(
        &self,
        surface: &CompositionDrawingSurface,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> windows::core::Result<()> {
        let drawing: ICompositionDrawingSurfaceInterop = surface.cast()?;
        unsafe {
            // The texture is shared with other pictures: this one's corner is at `at`.
            let mut at = POINT::default();
            let texture: ID3D11Texture2D = drawing.BeginDraw(None, &mut at)?;
            let area = D3D11_BOX {
                left: at.x as u32,
                top: at.y as u32,
                front: 0,
                right: at.x as u32 + width,
                bottom: at.y as u32 + height,
                back: 1,
            };
            self.context.UpdateSubresource(
                &texture,
                0,
                Some(&area),
                bytes.as_ptr().cast(),
                width * 4,
                0,
            );
            drawing.EndDraw()?;
        }
        Ok(())
    }

    /// A flake of size `size`, not yet moving: one that has finished, or a new one.
    fn sprite(&mut self, size: usize) -> windows::core::Result<SpriteVisual> {
        if let Some(visual) = self.spare[size].pop() {
            return Ok(visual);
        }
        let (surface, side) = &self.sprites[size];
        let brush = self.compositor.CreateSurfaceBrushWithSurface(surface)?;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { x: *side, y: *side })?;
        visual.SetBrush(&brush)?;
        self.flakes.InsertAtTop(&visual)?;
        Ok(visual)
    }

    /// Puts a flake that has finished away, out of sight, to be sent again.
    fn put_away(&mut self, size: usize, visual: SpriteVisual) {
        let _ = visual.SetOpacity(0.0);
        self.spare[size].push(visual);
    }

    /// Makes `visual`'s `property` go through `keys` (how far along, from 0 to 1, and the
    /// value then) in `seconds`.
    fn animate(
        &self,
        visual: &SpriteVisual,
        property: &HSTRING,
        seconds: f32,
        keys: &[(f32, f32)],
    ) -> windows::core::Result<()> {
        let animation = self.compositor.CreateScalarKeyFrameAnimation()?;
        animation.SetDuration(TimeSpan {
            duration: (seconds.max(0.05) * 1e7) as i64,
        })?;
        for &(at, value) in keys {
            animation.InsertKeyFrame(at, value)?;
        }
        visual.StartAnimation(property, &animation)
    }

    /// Fades the whole of the snow to `to` (0 or 1) in `seconds`.
    fn fade(&self, to: f32, seconds: f32) {
        let fade = || -> windows::core::Result<()> {
            let animation = self.compositor.CreateScalarKeyFrameAnimation()?;
            animation.SetDuration(TimeSpan {
                duration: (seconds * 1e7) as i64,
            })?;
            animation.InsertKeyFrame(1.0, to)?;
            self.root.StartAnimation(h!("Opacity"), &animation)
        };
        let _ = fade();
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The radius of flakes of size `size`, in pixels.
fn radius_of(size: usize, scale: f32) -> f32 {
    (1.0 + 2.0 * size as f32 / (SIZES - 1) as f32) * scale
}

/// A picture of a flake of `radius`: a round, soft-edged dot, its side and its pixels.
fn disc(radius: f32) -> (u32, Vec<u8>) {
    let side = (radius * 2.0).ceil() as u32 + 2;
    let middle = side as f32 / 2.0;
    let mut bytes = vec![0u8; (side * side * 4) as usize];
    for row in 0..side {
        for column in 0..side {
            let distance = ((column as f32 + 0.5 - middle).powi(2)
                + (row as f32 + 0.5 - middle).powi(2))
            .sqrt();
            // A soft edge one pixel wide.
            let alpha = (radius + 0.5 - distance).clamp(0.0, 1.0);
            let at = ((row * side + column) * 4) as usize;
            bytes[at] = (COLOUR[2] * alpha) as u8;
            bytes[at + 1] = (COLOUR[1] * alpha) as u8;
            bytes[at + 2] = (COLOUR[0] * alpha) as u8;
            bytes[at + 3] = (255.0 * alpha) as u8;
        }
    }
    (side, bytes)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Falls over the whole screen and starts again at the top.
    Ambient,
    /// Falls onto the top edge of the window with this key and joins its drift at a column.
    Ledge {
        key: isize,
        column: usize,
        amount: f32,
    },
    /// A piece of snow thrown up, which falls and fades.
    Spray,
}

/// A flake: the compositor moves it, and this says when its fall ends.
struct Flake {
    visual: SpriteVisual,
    size: usize,
    kind: Kind,
    ends: Instant,
}

/// The snow along the top edge of a window.
struct Drift {
    hwnd: isize,
    /// The window's frame, in the snow window's own coordinates.
    frame: RECT,
    /// Where the window is in the stack of windows, 0 the front one.
    z: usize,
    /// How high the snow stands in each column along the top edge.
    height: Vec<f32>,
    /// Flakes owed to it: the part of a flake not yet sent.
    owed: f32,
    /// Its picture, `ROWS` tall and as wide as the window, and what shows it.
    bytes: Vec<u8>,
    surface: Option<CompositionDrawingSurface>,
    visual: Option<SpriteVisual>,
    /// The part of the picture, from and to a pixel across, that has to be drawn again.
    dirty: Option<(i32, i32)>,
    /// The windows in front that hide part of it, as last drawn.
    hidden_by: Vec<RECT>,
}

/// What is showing.
struct Show {
    stage: Stage,
    /// The screen it is for, and the part of it the window covers.
    screen: RECT,
    area: RECT,
    scale: f32,
    flakes: Vec<Flake>,
    drifts: Vec<Drift>,
    /// Every app window's frame, front to back, in the snow window's coordinates; the Dock's
    /// bar is the first when it has snow.
    frames: Vec<RECT>,
    /// The Dock's bar on screen, where snow may settle on it.
    dock: Option<RECT>,
    last: Instant,
    next_look: Instant,
    /// When it started to leave.
    leaving: Option<Instant>,
    /// Where the pointer was the last look.
    pointer: Option<(f32, f32)>,
    /// When something was last being swept or dragged.
    busy_at: Option<Instant>,
    seed: u32,
}

pub struct Seasons {
    show: Option<Show>,
    /// The pace of the Dock's timer for this, in milliseconds.
    timer_ms: u32,
}

impl Seasons {
    pub fn new(dock: HWND) -> Self {
        DOCK.store(dock.0 as isize, Ordering::Relaxed);
        Self {
            show: None,
            timer_ms: WAITING_MS,
        }
    }

    /// Starts, looks after or ends the effect as things are now: `effect` is the setting (0
    /// is off), `idle_only` that it only shows while the PC is left alone, `area` the screen it
    /// covers, `allowed` false while a full-screen app is in front, and `dock` the Dock's bar
    /// on that screen, if snow may settle on it. Returns the pace the Dock's timer should now
    /// keep, if it changed.
    pub fn update(
        &mut self,
        effect: u8,
        idle_only: bool,
        area: RECT,
        allowed: bool,
        scale: f32,
        dock: Option<RECT>,
    ) -> Option<u32> {
        let now = Instant::now();
        let wanted = effect > 0 && allowed && !locked() && !battery_saver();
        match &mut self.show {
            None => {
                if wanted && (!idle_only || idle() >= IDLE_AFTER) {
                    self.begin(area, scale, now, dock);
                }
            }
            Some(show) => {
                show.dock = dock;
                // With the choice made, anything done at the PC ends it; so does anything that
                // keeps it away.
                let moved = (show.screen.left, show.screen.top) != (area.left, area.top);
                let busy = idle_only && idle() < IDLE_AFTER;
                if show.leaving.is_none() && (!wanted || busy || moved) {
                    show.leaving = Some(now);
                    show.stage.fade(0.0, FADE_OUT.as_secs_f32());
                }
            }
        }
        self.look(now);
        let ms = if self.show.is_some() { 250 } else { WAITING_MS };
        (std::mem::replace(&mut self.timer_ms, ms) != ms).then_some(ms)
    }

    fn begin(&mut self, screen: RECT, scale: f32, now: Instant, dock: Option<RECT>) {
        // One pixel short of the screen's edges all round: a window that covers the whole
        // screen is taken by Windows for a full-screen app, and the Dock would hide.
        let area = RECT {
            left: screen.left + 1,
            top: screen.top + 1,
            right: screen.right - 1,
            bottom: screen.bottom - 1,
        };
        let Ok(stage) = Stage::new(area, scale) else {
            return;
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
            | 0x9E37_79B9;
        let mut show = Show {
            stage,
            screen,
            area,
            scale,
            flakes: Vec::new(),
            drifts: Vec::new(),
            frames: Vec::new(),
            dock,
            last: now,
            next_look: now,
            leaving: None,
            pointer: None,
            busy_at: None,
            seed,
        };
        let (width, height) = show.size();
        let count = (width * height / (AREA_PER_FLAKE * scale * scale)) as usize;
        for _ in 0..count {
            show.start_ambient(None, now, true);
        }
        show.stage.fade(1.0, FADE_IN.as_secs_f32());
        self.show = Some(show);
        pump();
    }

    /// Looks at the pointer and the windows, and sees to the flakes whose fall has ended.
    fn look(&mut self, now: Instant) {
        let Some(show) = &mut self.show else { return };
        if let Some(since) = show.leaving
            && now - since >= FADE_OUT
        {
            self.end();
            return;
        }
        let dt = (now - show.last).as_secs_f32().min(0.1);
        show.last = now;
        let leaving = show.leaving.is_some();
        let mut busy = show.follow_windows();
        if now >= show.next_look || WINDOWS_CHANGED.swap(false, Ordering::Relaxed) {
            show.next_look = now + WINDOWS_EVERY;
            show.look_at_windows();
        }
        if !leaving {
            busy |= show.sweep(dt);
            show.send_flakes(dt);
        }
        busy |= show.land(now, leaving);
        show.redraw_drifts();
        if busy {
            show.busy_at = Some(now);
        }
        ACTIVE.store(
            show.busy_at.is_some_and(|at| now - at < STAY_ACTIVE),
            Ordering::Relaxed,
        );
    }

    /// Hides the window and lets go of everything.
    fn end(&mut self) {
        RUNNING.store(false, Ordering::Relaxed);
        ACTIVE.store(false, Ordering::Relaxed);
        self.show = None;
    }
}

impl Show {
    fn size(&self) -> (f32, f32) {
        (
            (self.area.right - self.area.left) as f32,
            (self.area.bottom - self.area.top) as f32,
        )
    }

    /// Sends a flake that falls over the whole screen: `flake` again from the top, or a new
    /// one; at the beginning flakes are spread over the whole height.
    fn start_ambient(&mut self, flake: Option<Flake>, now: Instant, at_start: bool) {
        let (width, height) = self.size();
        let scale = self.scale;
        let seed = &mut self.seed;
        // Near flakes are big, fast and bright; far ones small, slow and faint.
        let size = flake.as_ref().map_or_else(
            || (random(seed) * SIZES as f32) as usize % SIZES,
            |f| f.size,
        );
        let depth = size as f32 / (SIZES - 1) as f32;
        let radius = radius_of(size, scale);
        let side = radius * 2.0 + 2.0;
        let speed = (28.0 + 70.0 * depth) * scale * (0.85 + 0.3 * random(seed));
        let from = if at_start {
            -side + random(seed) * (height + side)
        } else {
            -side
        };
        let to = height + side;
        let seconds = (to - from) / speed;
        // It sways from side to side as it falls.
        let rate = 0.6 + 1.4 * random(seed);
        let sway = (6.0 + 14.0 * random(seed)) * scale / rate;
        let phase = random(seed) * std::f32::consts::TAU;
        let x = random(seed) * width;
        let cycles = (seconds * rate / std::f32::consts::TAU).max(0.5);
        let steps = ((cycles * 8.0).ceil() as usize).clamp(4, 80);
        let sideways: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                let along = i as f32 / steps as f32;
                (
                    along,
                    x - side / 2.0 + sway * (phase + along * cycles * std::f32::consts::TAU).sin(),
                )
            })
            .collect();
        let visual = match flake {
            Some(f) => f.visual,
            None => match self.stage.sprite(size) {
                Ok(visual) => visual,
                Err(_) => return,
            },
        };
        let _ = visual.SetOpacity(0.45 + 0.5 * depth);
        let _ = visual.SetOffset(Vector3 {
            x: x - side / 2.0,
            y: from,
            z: 0.0,
        });
        let _ = self
            .stage
            .animate(&visual, h!("Offset.X"), seconds, &sideways);
        let _ = self
            .stage
            .animate(&visual, h!("Offset.Y"), seconds, &[(0.0, from), (1.0, to)]);
        self.flakes.push(Flake {
            visual,
            size,
            kind: Kind::Ambient,
            ends: now + Duration::from_secs_f32(seconds),
        });
    }

    /// Sends a flake from `from` down to `to`, onto the drift `key`'s column.
    fn start_ledge(
        &mut self,
        key: isize,
        column: usize,
        from: (f32, f32),
        to: (f32, f32),
        now: Instant,
    ) {
        let scale = self.scale;
        let size = (random(&mut self.seed) * SIZES as f32) as usize % SIZES;
        let depth = size as f32 / (SIZES - 1) as f32;
        let radius = radius_of(size, scale);
        let half = radius + 1.0;
        let speed = (28.0 + 70.0 * depth) * scale;
        let seconds = ((to.1 - from.1) / speed).max(0.05);
        let Ok(visual) = self.stage.sprite(size) else {
            return;
        };
        let _ = visual.SetOpacity(0.45 + 0.5 * depth);
        let _ = visual.SetOffset(Vector3 {
            x: from.0 - half,
            y: from.1 - half,
            z: 0.0,
        });
        let _ = self.stage.animate(
            &visual,
            h!("Offset.X"),
            seconds,
            &[(0.0, from.0 - half), (1.0, to.0 - half)],
        );
        let _ = self.stage.animate(
            &visual,
            h!("Offset.Y"),
            seconds,
            &[(0.0, from.1 - half), (1.0, to.1 - half)],
        );
        self.flakes.push(Flake {
            visual,
            size,
            kind: Kind::Ledge {
                key,
                column,
                amount: radius,
            },
            ends: now + Duration::from_secs_f32(seconds),
        });
    }

    /// Throws a piece of snow from `at`, with the speed `velocity` pixels a second, which falls
    /// and fades in `life` seconds.
    fn start_spray(
        &mut self,
        at: (f32, f32),
        velocity: (f32, f32),
        size: usize,
        life: f32,
        now: Instant,
    ) {
        if self.flakes.len() >= MOST_FLAKES {
            return;
        }
        let Ok(visual) = self.stage.sprite(size) else {
            return;
        };
        let radius = radius_of(size, self.scale);
        let half = radius + 1.0;
        let gravity = 420.0 * self.scale;
        let steps = 6;
        let at_time = |i: usize| life * i as f32 / steps as f32;
        let across: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                (
                    i as f32 / steps as f32,
                    at.0 - half + velocity.0 * at_time(i),
                )
            })
            .collect();
        let down: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                let t = at_time(i);
                (
                    i as f32 / steps as f32,
                    at.1 - half + velocity.1 * t + 0.5 * gravity * t * t,
                )
            })
            .collect();
        let _ = visual.SetOpacity(0.95);
        let _ = visual.SetOffset(Vector3 {
            x: at.0 - half,
            y: at.1 - half,
            z: 0.0,
        });
        let _ = self.stage.animate(&visual, h!("Offset.X"), life, &across);
        let _ = self.stage.animate(&visual, h!("Offset.Y"), life, &down);
        let _ = self
            .stage
            .animate(&visual, h!("Opacity"), life, &[(0.0, 0.95), (1.0, 0.0)]);
        self.flakes.push(Flake {
            visual,
            size,
            kind: Kind::Spray,
            ends: now + Duration::from_secs_f32(life),
        });
    }

    /// Takes care of the flakes whose fall has ended: one that fell over the screen starts again
    /// at the top, one that landed joins its drift, a spray goes. Returns whether any spray is
    /// still flying.
    fn land(&mut self, now: Instant, leaving: bool) -> bool {
        let mut flying = false;
        let mut done = Vec::new();
        let mut index = 0;
        while index < self.flakes.len() {
            if self.flakes[index].ends > now {
                flying |= self.flakes[index].kind == Kind::Spray;
                index += 1;
                continue;
            }
            done.push(self.flakes.swap_remove(index));
        }
        for flake in done {
            match flake.kind {
                Kind::Ambient if !leaving => self.start_ambient(Some(flake), now, false),
                Kind::Ledge {
                    key,
                    column,
                    amount,
                } => {
                    if let Some(drift) = self.drifts.iter_mut().find(|d| d.hwnd == key)
                        && column < drift.height.len()
                    {
                        drift.add(column, amount * self.scale.max(1.0));
                    }
                    self.stage.put_away(flake.size, flake.visual);
                }
                _ => self.stage.put_away(flake.size, flake.visual),
            }
        }
        flying
    }

    /// Notices a window that has been moved or resized since the last look, and gives it a new
    /// drift. Returns whether one was.
    fn follow_windows(&mut self) -> bool {
        let (dx, dy) = (-self.area.left, -self.area.top);
        let mut moved = Vec::new();
        for (index, drift) in self.drifts.iter().enumerate() {
            if drift.hwnd == DOCK_KEY {
                continue;
            }
            if let Some(frame) = frame_of(drift.hwnd) {
                let frame = RECT {
                    left: frame.left + dx,
                    top: frame.top + dy,
                    right: frame.right + dx,
                    bottom: frame.bottom + dy,
                };
                if !same_place(&drift.frame, &frame) {
                    moved.push((index, frame));
                }
            }
        }
        let any = !moved.is_empty();
        for (index, frame) in moved {
            let z = self.drifts[index].z;
            let key = self.drifts[index].hwnd;
            if let Some(slot) = self.frames.get_mut(z) {
                *slot = frame;
            }
            let old = std::mem::replace(&mut self.drifts[index], Drift::new(key, frame, z));
            self.drop_snow(old);
            self.attach(index);
        }
        any
    }

    /// Looks at the windows again: each one that has a bare top edge gets a drift, and a
    /// window that has been closed or minimized drops its snow.
    fn look_at_windows(&mut self) {
        let found = crate::running::app_frames(self.screen);
        let (dx, dy) = (-self.area.left, -self.area.top);
        let (_, height) = self.size();
        let scale = self.scale;
        let shift = |r: &RECT| RECT {
            left: r.left + dx,
            top: r.top + dy,
            right: r.right + dx,
            bottom: r.bottom + dy,
        };
        // The Dock's bar first: it is in front of every window.
        let mut keys = Vec::new();
        self.frames.clear();
        if let Some(dock) = &self.dock {
            keys.push(DOCK_KEY);
            self.frames.push(shift(dock));
        }
        for (hwnd, frame) in &found {
            keys.push(hwnd.0 as isize);
            self.frames.push(shift(frame));
        }
        let mut old = std::mem::take(&mut self.drifts);
        for (z, key) in keys.into_iter().enumerate() {
            let frame = self.frames[z];
            let kept = old.iter().position(|d| d.hwnd == key);
            let fits = frame.top > 4
                && (frame.bottom as f32) < height + 1.0
                && frame.right - frame.left >= (LEDGE_MIN as f32 * scale) as i32;
            let drift = kept.map(|i| old.swap_remove(i));
            let at = self.drifts.len();
            match (drift, fits) {
                (Some(mut drift), true) if same_place(&drift.frame, &frame) => {
                    drift.z = z;
                    self.drifts.push(drift);
                }
                // The Dock's bar grows and shrinks as icons come and go and the pointer
                // passes: the snow stays where it lies, under a picture of the new width.
                (Some(mut drift), true) if key == DOCK_KEY && drift.frame.top == frame.top => {
                    if let Some(visual) = drift.visual.take() {
                        let _ = self.stage.drifts.Remove(&visual);
                    }
                    drift.refit(frame);
                    drift.z = z;
                    self.drifts.push(drift);
                    self.attach(at);
                }
                (Some(drift), true) => {
                    self.drop_snow(drift);
                    self.drifts.push(Drift::new(key, frame, z));
                    self.attach(at);
                }
                (Some(drift), false) => self.drop_snow(drift),
                (None, true) => {
                    self.drifts.push(Drift::new(key, frame, z));
                    self.attach(at);
                }
                (None, false) => {}
            }
        }
        for drift in old {
            self.drop_snow(drift);
        }
        // What hides each drift has changed, perhaps.
        for index in 0..self.drifts.len() {
            let hidden_by = hiding(&self.frames, &self.drifts[index]);
            let drift = &mut self.drifts[index];
            if drift.hidden_by != hidden_by {
                drift.hidden_by = hidden_by;
                drift.mark(0, drift.width());
            }
        }
    }

    /// Gives drift `index` its picture, which the compositor shows over its window's top edge.
    fn attach(&mut self, index: usize) {
        let drift = &mut self.drifts[index];
        let (width, rows) = (drift.width() as u32, ROWS as u32);
        if width == 0 {
            return;
        }
        let Ok(surface) = self.stage.surface(width, rows, &drift.bytes) else {
            return;
        };
        let compositor = &self.stage.compositor;
        let Ok(brush) = compositor.CreateSurfaceBrushWithSurface(&surface) else {
            return;
        };
        let Ok(visual) = compositor.CreateSpriteVisual() else {
            return;
        };
        let _ = visual.SetSize(Vector2 {
            x: width as f32,
            y: rows as f32,
        });
        let _ = visual.SetOffset(Vector3 {
            x: drift.frame.left as f32,
            y: (drift.frame.top - ROWS) as f32,
            z: 0.0,
        });
        let _ = visual.SetBrush(&brush);
        let _ = self.stage.drifts.InsertAtTop(&visual);
        drift.surface = Some(surface);
        drift.visual = Some(visual);
        drift.hidden_by = hiding(&self.frames, drift);
        drift.mark(0, drift.width());
    }

    /// A drift that has lost its window: its snow falls as lumps, and its picture goes.
    fn drop_snow(&mut self, drift: Drift) {
        if let Some(visual) = &drift.visual {
            let _ = self.stage.drifts.Remove(visual);
        }
        let now = Instant::now();
        let top = drift.frame.top as f32;
        let mut pieces = 0;
        for (i, height) in drift.height.iter().enumerate() {
            if *height < 0.6 || pieces >= 70 {
                continue;
            }
            if random(&mut self.seed) > 0.35 {
                continue;
            }
            pieces += 1;
            let life = 0.9 + 0.7 * random(&mut self.seed);
            let size = (random(&mut self.seed) * 3.0) as usize;
            let velocity = (
                (random(&mut self.seed) - 0.5) * 50.0,
                (random(&mut self.seed) - 0.3) * 40.0,
            );
            self.start_spray(
                ((drift.frame.left + i as i32 * COLUMN) as f32, top - height),
                velocity,
                size,
                life,
                now,
            );
        }
    }

    /// Draws again what has changed of each drift's picture and gives it to the compositor.
    fn redraw_drifts(&mut self) {
        for index in 0..self.drifts.len() {
            let Some((from, to)) = self.drifts[index].dirty.take() else {
                continue;
            };
            let drift = &mut self.drifts[index];
            let in_front = drift.hidden_by.clone();
            paint_drift(drift, &in_front, from, to);
            if let Some(surface) = &drift.surface {
                let _ = self
                    .stage
                    .paint(surface, drift.width() as u32, ROWS as u32, &drift.bytes);
            }
        }
    }

    /// Lets flakes start falling toward the top edge of each window that has one.
    fn send_flakes(&mut self, dt: f32) {
        let now = Instant::now();
        let scale = self.scale;
        for index in 0..self.drifts.len() {
            let (left, right, top, z, key) = {
                let d = &self.drifts[index];
                (d.frame.left, d.frame.right, d.frame.top, d.z, d.hwnd)
            };
            let width = (right - left) as f32;
            self.drifts[index].owed += LEDGE_RATE * width * dt;
            while self.drifts[index].owed >= 1.0 {
                self.drifts[index].owed -= 1.0;
                if self.flakes.len() >= MOST_FLAKES {
                    continue;
                }
                let inset = 8.0 * scale;
                let x = left as f32 + inset + random(&mut self.seed) * (width - 2.0 * inset);
                let end = x + (random(&mut self.seed) - 0.5) * 16.0 * scale;
                let y = top as f32 - (20.0 + 90.0 * random(&mut self.seed)) * scale;
                // Not onto a place a window in front covers.
                if covered(
                    &self.frames[..z.min(self.frames.len())],
                    end as i32,
                    top - 1,
                ) {
                    continue;
                }
                let column = ((end - left as f32) / COLUMN as f32).floor();
                let drift = &self.drifts[index];
                if column < 0.0 || column as usize >= drift.height.len() {
                    continue;
                }
                let column = column as usize;
                let land = top as f32 - drift.height[column];
                if land <= y {
                    continue;
                }
                self.start_ledge(key, column, (x, y), (end, land), now);
            }
        }
    }

    /// Looks at the pointer, and sweeps snow from the drifts it moves fast through. Returns
    /// whether the pointer is moving near snow.
    fn sweep(&mut self, dt: f32) -> bool {
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            return false;
        }
        let scale = self.scale;
        let here = (
            (point.x - self.area.left) as f32,
            (point.y - self.area.top) as f32,
        );
        let before = self.pointer.replace(here);
        let Some(before) = before else { return false };
        if dt <= 0.0 {
            return false;
        }
        let (mx, my) = (here.0 - before.0, here.1 - before.1);
        let speed = (mx * mx + my * my).sqrt() / dt;
        let reach = 16.0 * scale;
        let mut near_snow = false;
        let mut thrown = 0.0;
        let mut at = Vec::new();
        for drift in &mut self.drifts {
            let top = drift.frame.top as f32;
            if here.0 < drift.frame.left as f32 - reach
                || here.0 > drift.frame.right as f32 + reach
                || here.1 < top - DRIFT_MAX - 60.0 * scale
                || here.1 > top + 40.0 * scale
            {
                continue;
            }
            let first = (((here.0 - reach) - drift.frame.left as f32) / COLUMN as f32).floor();
            let last = (((here.0 + reach) - drift.frame.left as f32) / COLUMN as f32).ceil();
            let (first, last) = (
                first.max(0.0) as usize,
                (last.max(0.0) as usize).min(drift.height.len()),
            );
            // Only snow the pointer is near is worth looking at every frame.
            if first >= last || !drift.height[first..last].iter().any(|h| *h > 0.3) {
                continue;
            }
            near_snow = true;
            if speed < SWEEP_SPEED * scale {
                continue;
            }
            for i in first..last {
                let column = drift.frame.left as f32 + (i as i32 * COLUMN) as f32;
                let near = 1.0 - ((column - here.0).abs() / reach).min(1.0);
                let surface = top - drift.height[i];
                // The pointer has to be in the snow, between its surface and the window's edge.
                if near <= 0.0 || here.1 < surface - 4.0 * scale || here.1 > top + 10.0 * scale {
                    continue;
                }
                let take = (speed * dt * 0.12 * near + 0.6 * near).min(drift.height[i]);
                drift.height[i] -= take;
                thrown += take;
                if take > 0.2 {
                    at.push((column, surface));
                }
            }
            if first < last {
                drift.mark(first as i32 * COLUMN, last as i32 * COLUMN + COLUMN);
            }
        }
        // Part of what is swept off flies up and away along the pointer's way.
        let pieces = ((thrown * 0.9) as usize).min(14);
        let now = Instant::now();
        for k in 0..pieces {
            if at.is_empty() {
                break;
            }
            let (x, y) = at[(k * 7 + (random(&mut self.seed) * 97.0) as usize) % at.len()];
            let life = 0.6 + 0.6 * random(&mut self.seed);
            let push = 0.35;
            let size = (random(&mut self.seed) * 3.0) as usize;
            let velocity = (
                (mx / dt) * push + (random(&mut self.seed) - 0.5) * 120.0 * scale,
                (my / dt) * push - (70.0 + 150.0 * random(&mut self.seed)) * scale,
            );
            self.start_spray((x, y - 1.0), velocity, size, life, now);
        }
        near_snow && speed > 20.0 * scale
    }
}

impl Drift {
    fn new(hwnd: isize, frame: RECT, z: usize) -> Self {
        let columns = ((frame.right - frame.left) / COLUMN + 1) as usize;
        let width = (frame.right - frame.left).clamp(0, 4096);
        Self {
            hwnd,
            frame,
            z,
            height: vec![0.0; columns],
            owed: 0.0,
            bytes: vec![0; (width * ROWS * 4) as usize],
            surface: None,
            visual: None,
            dirty: None,
            hidden_by: Vec::new(),
        }
    }

    /// How wide its picture is, in pixels.
    fn width(&self) -> i32 {
        (self.frame.right - self.frame.left).clamp(0, 4096)
    }

    /// The picture has to be drawn again from pixel `from` to `to` across.
    fn mark(&mut self, from: i32, to: i32) {
        let (from, to) = (from.clamp(0, self.width()), to.clamp(0, self.width()));
        if from >= to {
            return;
        }
        self.dirty = Some(match self.dirty {
            Some((a, b)) => (a.min(from), b.max(to)),
            None => (from, to),
        });
    }

    /// Moves the drift to a frame of another width, keeping the snow where it lies on screen.
    /// Its picture is another size now, so it has none until it is given a new one.
    fn refit(&mut self, frame: RECT) {
        let columns = ((frame.right - frame.left) / COLUMN + 1) as usize;
        let mut height = vec![0.0; columns];
        for (i, slot) in height.iter_mut().enumerate() {
            let x = frame.left + i as i32 * COLUMN;
            let old = (x - self.frame.left).div_euclid(COLUMN);
            if old >= 0 && (old as usize) < self.height.len() {
                *slot = self.height[old as usize];
            }
        }
        self.height = height;
        self.frame = frame;
        let width = self.width();
        self.bytes = vec![0; (width * ROWS * 4) as usize];
        self.surface = None;
        self.visual = None;
        self.dirty = None;
        self.mark(0, width);
    }

    /// Adds snow that landed on `column`: it piles up there and in the columns beside it,
    /// then slumps down the sides of the heap, over the ends of the window's edge.
    fn add(&mut self, column: usize, amount: f32) {
        const SPREAD: [f32; 5] = [0.1, 0.2, 0.4, 0.2, 0.1];
        for (k, share) in SPREAD.iter().enumerate() {
            let at = column as isize + k as isize - 2;
            if at >= 0 && (at as usize) < self.height.len() {
                let height = &mut self.height[at as usize];
                *height = (*height + amount * share).min(DRIFT_MAX);
            }
        }
        let from = column.saturating_sub(18);
        let to = (column + 18).min(self.height.len());
        slump(&mut self.height, from, to);
        self.mark(from as i32 * COLUMN, to as i32 * COLUMN + COLUMN);
    }
}

/// The columns from `from` to `to` settle: a column standing more than `SLOPE` higher than the
/// next gives half of the excess to it. Past the ends of the drift there's nothing, and what
/// slides over is lost.
fn slump(height: &mut [f32], from: usize, to: usize) {
    for _ in 0..3 {
        if from == 0 && height[0] > SLOPE {
            height[0] -= (height[0] - SLOPE) / 2.0;
        }
        let last = height.len() - 1;
        if to >= last && height[last] > SLOPE {
            height[last] -= (height[last] - SLOPE) / 2.0;
        }
        for i in from.saturating_sub(1)..to.min(height.len().saturating_sub(1)) {
            let difference = height[i] - height[i + 1];
            if difference.abs() > SLOPE {
                let moved = (difference.abs() - SLOPE) / 2.0;
                let sign = difference.signum();
                height[i] -= moved * sign;
                height[i + 1] += moved * sign;
            }
        }
    }
}

fn same_place(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Whether the point is inside any of `frames`.
fn covered(frames: &[RECT], x: i32, y: i32) -> bool {
    frames
        .iter()
        .any(|f| x >= f.left && x < f.right && y >= f.top && y < f.bottom)
}

/// The windows in front of `drift` that cover part of the row just above its window's edge.
fn hiding(frames: &[RECT], drift: &Drift) -> Vec<RECT> {
    let y = drift.frame.top - 1;
    frames[..drift.z.min(frames.len())]
        .iter()
        .filter(|f| {
            y >= f.top && y < f.bottom && f.right > drift.frame.left && f.left < drift.frame.right
        })
        .copied()
        .collect()
}

/// Draws the part of `drift`'s picture from `from` to `to` pixels across, leaving out what the
/// windows `in_front` hide. The picture is `ROWS` tall with the window's edge at its bottom.
fn paint_drift(drift: &mut Drift, in_front: &[RECT], from: i32, to: i32) {
    let width = drift.width();
    let (from, to) = (from.clamp(0, width), to.clamp(0, width));
    for row in 0..ROWS {
        let start = ((row * width + from) * 4) as usize;
        let end = ((row * width + to) * 4) as usize;
        drift.bytes[start..end].fill(0);
    }
    let top = drift.frame.top;
    let at = |i: isize| -> f32 {
        if i < 0 || i as usize >= drift.height.len() {
            0.0
        } else {
            drift.height[i as usize]
        }
    };
    for x in from..to {
        // The height between the columns' middles, so the heap's outline is smooth.
        let place = x as f32 / COLUMN as f32 - 0.5;
        let low = place.floor();
        let share = place - low;
        let high = at(low as isize) * (1.0 - share) + at(low as isize + 1) * share;
        if high < 0.25 || covered(in_front, drift.frame.left + x, top - 1) {
            continue;
        }
        for k in 0..high.ceil() as i32 {
            let row = ROWS - 1 - k;
            if row < 0 {
                break;
            }
            let cover = (high - k as f32).clamp(0.0, 1.0);
            // Bright at the surface, bluer lower down, darkest against the window's edge.
            let depth = (high - 1.0 - k as f32).max(0.0);
            let shade = (depth / 5.0).min(1.0);
            let mut colour = [
                250.0 - 34.0 * shade,
                252.0 - 23.0 * shade,
                255.0 - 8.0 * shade,
            ];
            if k == 0 {
                colour = [196.0, 212.0, 238.0];
            }
            let alpha = 0.97 * cover;
            let index = ((row * width + x) * 4) as usize;
            drift.bytes[index] = (colour[2] * alpha) as u8;
            drift.bytes[index + 1] = (colour[1] * alpha) as u8;
            drift.bytes[index + 2] = (colour[0] * alpha) as u8;
            drift.bytes[index + 3] = (255.0 * alpha) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The alpha of the picture's pixel at column `x`, `above` rows above the window's edge.
    fn alpha(drift: &Drift, x: i32, above: i32) -> u8 {
        let row = ROWS - 1 - above;
        drift.bytes[((row * drift.width() + x) * 4 + 3) as usize]
    }

    #[test]
    fn a_flake_picture_is_round_and_its_colours_stay_multiplied_by_alpha() {
        let (side, bytes) = disc(2.0);
        assert!(side >= 6);
        let middle = ((side / 2 * side + side / 2) * 4 + 3) as usize;
        assert_eq!(bytes[middle], 255);
        assert_eq!(bytes[3], 0, "the corner is clear");
        for pixel in bytes.chunks_exact(4) {
            assert!(pixel[0] <= pixel[3] && pixel[1] <= pixel[3] && pixel[2] <= pixel[3]);
        }
    }

    #[test]
    fn flake_sizes_run_from_one_pixel_to_three() {
        assert_eq!(radius_of(0, 1.0), 1.0);
        assert_eq!(radius_of(SIZES - 1, 1.0), 3.0);
        assert_eq!(radius_of(SIZES - 1, 2.0), 6.0);
    }

    #[test]
    fn snow_piles_up_in_the_middle_and_slumps_toward_the_ends() {
        let mut drift = Drift::new(1, frame(100, 200, 500, 600), 0);
        for _ in 0..400 {
            drift.add(100, 2.5);
        }
        let middle = drift.height[100];
        assert!(middle > 5.0 && middle <= DRIFT_MAX);
        // No column stands much higher than its neighbour.
        for pair in drift.height.windows(2) {
            assert!((pair[0] - pair[1]).abs() <= SLOPE * 1.6, "{pair:?}");
        }
        assert!(drift.height[100] > drift.height[60]);
    }

    #[test]
    fn a_refitted_drift_keeps_its_snow_where_it_lay() {
        let mut drift = Drift::new(DOCK_KEY, frame(100, 200, 500, 260), 0);
        for _ in 0..200 {
            drift.add(100, 2.5);
        }
        // The snow is at x = 300; the bar grows 40 px to the left and 20 to the right.
        let before = drift.height[100];
        drift.refit(frame(60, 200, 520, 260));
        let at = ((300 - 60) / COLUMN) as usize;
        assert!((drift.height[at] - before).abs() < 0.01);
        assert_eq!(drift.height.len(), ((520 - 60) / COLUMN + 1) as usize);
        assert_eq!(drift.height[0], 0.0);
        assert_eq!(drift.bytes.len(), (460 * ROWS * 4) as usize);
        assert_eq!(drift.dirty, Some((0, 460)));
    }

    #[test]
    fn a_drift_stops_growing_at_its_limit() {
        let mut drift = Drift::new(1, frame(0, 100, 100, 200), 0);
        for _ in 0..5000 {
            drift.add(25, 3.0);
        }
        assert!(drift.height.iter().all(|h| *h <= DRIFT_MAX + 0.001));
    }

    #[test]
    fn the_part_that_changed_is_what_is_marked() {
        let mut drift = Drift::new(1, frame(0, 100, 400, 200), 0);
        assert_eq!(drift.dirty, None);
        drift.add(100, 2.0);
        let (from, to) = drift.dirty.unwrap();
        assert!(from <= 200 && to >= 200 && to - from < 100);
    }

    #[test]
    fn a_drift_is_drawn_above_its_windows_edge() {
        let mut drift = Drift::new(1, frame(20, 60, 180, 110), 0);
        for _ in 0..100 {
            drift.add(20, 2.0);
        }
        let whole = drift.width();
        paint_drift(&mut drift, &[], 0, whole);
        // Column 20 of the heap is 40 pixels from the window's left side.
        assert!(alpha(&drift, 40, 0) > 100, "snow against the edge");
        assert!(alpha(&drift, 40, 1) > 100, "and above it");
        assert_eq!(alpha(&drift, 40, ROWS - 1), 0, "none higher than the heap");
        assert_eq!(alpha(&drift, 150, 0), 0, "none far from the heap");
        // Drawing the same part again after the snow is gone leaves it clear.
        drift.height.fill(0.0);
        let whole = drift.width();
        paint_drift(&mut drift, &[], 0, whole);
        assert!(drift.bytes.iter().all(|b| *b == 0));
    }

    #[test]
    fn a_window_in_front_hides_the_snow_behind_it() {
        let mut drift = Drift::new(1, frame(20, 60, 180, 110), 1);
        for _ in 0..100 {
            drift.add(40, 2.0);
        }
        // A window covering the heap's place (x = 100 on screen), in front.
        let front = [frame(0, 30, 120, 100)];
        let whole = drift.width();
        paint_drift(&mut drift, &front, 0, whole);
        assert_eq!(alpha(&drift, 80, 0), 0);
        let mut bare = Drift::new(1, frame(20, 60, 180, 110), 1);
        for _ in 0..100 {
            bare.add(40, 2.0);
        }
        let whole = bare.width();
        paint_drift(&mut bare, &[], 0, whole);
        assert!(alpha(&bare, 80, 0) > 100);
    }

    #[test]
    fn only_windows_in_front_that_reach_the_edge_hide_a_drift() {
        let drift = Drift::new(1, frame(20, 60, 180, 110), 3);
        let frames = [
            frame(0, 30, 120, 100),   // covers the row above the edge
            frame(0, 200, 120, 300),  // far below
            frame(300, 30, 400, 100), // to the side
            frame(20, 60, 180, 110),  // the window itself, not in front
        ];
        assert_eq!(hiding(&frames, &drift), vec![frames[0]]);
    }
}
