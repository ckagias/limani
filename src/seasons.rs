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
//! locked, and while Windows' battery saver is on, and by choice while windows fill the Dock's
//! screen (see `allowed`).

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
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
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

/// The choices of the `season` setting after off, which is 0: auto, which follows the
/// calendar, and the four seasons.
pub const NAMES: [&str; 5] = ["auto", "spring", "summer", "autumn", "winter"];

/// The Dock is told to look at the snow: sent by the thread that waits for the screen's frames.
pub const WM_SEASON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 25;

/// How long the PC must be left alone before the effect starts.
const IDLE_AFTER: Duration = Duration::from_secs(120);
/// How long it takes to appear and to leave.
const FADE_IN: Duration = Duration::from_millis(1800);
const FADE_OUT: Duration = Duration::from_millis(600);
/// How often the Dock looks at how long the PC has been left alone, while nothing shows.
pub const WAITING_MS: u32 = 1000;

/// Whether the effect may show over what is on the screens. Never while a full-screen app is
/// in front. With `desktop_only` it also goes while `filled`, windows filling the Dock's
/// screen, so it falls over the desktop and smaller windows only; that choice doesn't count
/// with `idle_only`, when nobody is there to be snowed on.
pub fn allowed(fullscreen: bool, filled: bool, desktop_only: bool, idle_only: bool) -> bool {
    !fullscreen && (idle_only || !desktop_only || !filled)
}

/// The flakes' colour: a white with a touch of blue.
const COLOUR: [f32; 3] = [236.0, 244.0, 255.0];
/// The flake pictures: radii from 1 to 3 pixels, in this many steps.
const SIZES: usize = 5;

/// What falls.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Effect {
    Snow,
    Leaves,
    Petals,
    Fireflies,
}

/// The colours of the leaves: orange, red, yellow, brown, amber and olive.
const LEAF_COLOURS: [[f32; 3]; 6] = [
    [214.0, 84.0, 28.0],
    [178.0, 34.0, 34.0],
    [232.0, 168.0, 36.0],
    [140.0, 84.0, 32.0],
    [200.0, 122.0, 40.0],
    [128.0, 104.0, 32.0],
];

/// The colours of the blossom petals, from nearly white to rose.
const PETAL_COLOURS: [[f32; 3]; 4] = [
    [255.0, 222.0, 232.0],
    [255.0, 196.0, 214.0],
    [248.0, 168.0, 196.0],
    [255.0, 240.0, 244.0],
];

/// A firefly's light: the hot middle and the glow around it.
const GLOW_CORE: [f32; 3] = [255.0, 250.0, 186.0];
const GLOW_HALO: [f32; 3] = [198.0, 232.0, 72.0];

impl Effect {
    /// The effect the setting asks for in month `month` (1 to 12), if any.
    fn from_setting(setting: u8, month: u16) -> Option<Effect> {
        match setting {
            1 => Some(Effect::of_month(month)),
            2 => Some(Effect::Petals),
            3 => Some(Effect::Fireflies),
            4 => Some(Effect::Leaves),
            5 => Some(Effect::Snow),
            _ => None,
        }
    }

    /// What auto shows: petals from March, fireflies from June, leaves from September and
    /// snow from December to the end of February.
    fn of_month(month: u16) -> Effect {
        match month {
            3..=5 => Effect::Petals,
            6..=8 => Effect::Fireflies,
            9..=11 => Effect::Leaves,
            _ => Effect::Snow,
        }
    }

    /// How many pictures of each size there are: leaves come in several colours.
    fn variants(self) -> usize {
        match self {
            Effect::Snow | Effect::Fireflies => 1,
            Effect::Leaves => LEAF_COLOURS.len(),
            Effect::Petals => PETAL_COLOURS.len(),
        }
    }

    /// One flake for each this many pixels of the screen.
    fn area_per_flake(self) -> f32 {
        match self {
            Effect::Snow => 8000.0,
            Effect::Leaves => 42000.0,
            Effect::Petals => 30000.0,
            Effect::Fireflies => 55000.0,
        }
    }

    /// The radius of flakes of size `size`, in pixels.
    fn radius(self, size: usize, scale: f32) -> f32 {
        let along = size as f32 / (SIZES - 1) as f32;
        match self {
            Effect::Snow => (1.0 + 2.0 * along) * scale,
            Effect::Leaves => (6.0 + 4.0 * along) * scale,
            Effect::Petals => (4.0 + 3.0 * along) * scale,
            // The whole of the glow; the light itself is the small middle of it.
            Effect::Fireflies => (7.0 + 5.0 * along) * scale,
        }
    }

    /// How fast a flake of `depth` (0 far, 1 near) falls, in pixels a second.
    fn speed(self, depth: f32) -> f32 {
        match self {
            Effect::Snow => 28.0 + 70.0 * depth,
            Effect::Leaves => 34.0 + 34.0 * depth,
            Effect::Petals => 24.0 + 30.0 * depth,
            Effect::Fireflies => 16.0 + 22.0 * depth,
        }
    }

    /// How far a flake sways to each side, a little and a lot, before scaling.
    fn sway(self) -> (f32, f32) {
        match self {
            Effect::Snow => (6.0, 20.0),
            Effect::Leaves => (14.0, 38.0),
            Effect::Petals => (18.0, 48.0),
            Effect::Fireflies => (0.0, 0.0),
        }
    }

    /// Flakes a second onto each pixel of a window's top edge.
    fn ledge_rate(self) -> f32 {
        match self {
            Effect::Snow => 0.018,
            Effect::Leaves => 0.0035,
            Effect::Petals => 0.0045,
            Effect::Fireflies => 0.0,
        }
    }

    /// How high a drift grows, in pixels.
    fn drift_max(self) -> f32 {
        match self {
            Effect::Snow => 16.0,
            Effect::Leaves => 9.0,
            Effect::Petals => 7.0,
            Effect::Fireflies => 0.0,
        }
    }

    /// How much higher than its neighbour a column may stand before it slumps.
    fn slope(self) -> f32 {
        match self {
            Effect::Snow => 1.1,
            Effect::Leaves => 2.2,
            Effect::Petals => 1.8,
            Effect::Fireflies => 0.0,
        }
    }

    /// How much a flake that lands adds to its drift, by its radius.
    fn deposit(self, radius: f32) -> f32 {
        match self {
            Effect::Snow => radius,
            Effect::Leaves => radius * 0.55,
            Effect::Petals => radius * 0.5,
            Effect::Fireflies => 0.0,
        }
    }

    /// Whether the flakes turn as they fall.
    fn turns(self) -> bool {
        matches!(self, Effect::Leaves | Effect::Petals)
    }

    /// How solid a flake of `depth` (0 far, 1 near) looks.
    fn opacity(self, depth: f32) -> f32 {
        match self {
            Effect::Snow => 0.45 + 0.5 * depth,
            Effect::Leaves => 0.8 + 0.2 * depth,
            Effect::Petals => 0.75 + 0.2 * depth,
            Effect::Fireflies => 1.0,
        }
    }

    /// The colours its drifts are speckled with.
    fn colours(self) -> &'static [[f32; 3]] {
        match self {
            Effect::Snow => &[COLOUR],
            Effect::Leaves => &LEAF_COLOURS,
            Effect::Petals => &PETAL_COLOURS,
            Effect::Fireflies => &[GLOW_HALO],
        }
    }
}

/// The key of the Dock's drift, in place of a window's handle.
const DOCK_KEY: isize = -1;
/// A drift is measured in columns this many pixels wide.
const COLUMN: i32 = 2;
/// How many rows a drift's picture has.
const ROWS: i32 = 18;
/// A window narrower than this gets no snow.
const LEDGE_MIN: i32 = 140;
/// How often the list of windows is made again, besides when Windows says they changed.
const WINDOWS_EVERY: Duration = Duration::from_millis(1500);
/// The most flakes and sparks alive at once.
const MOST_FLAKES: usize = 1600;
/// As many as a season starts with, however large the screen: the rest of `MOST_FLAKES` is left
/// for what falls on the windows and flies off them.
const MOST_AMBIENT: usize = 1000;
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

/// How long no window has to be in front before the PC counts as locked: Windows has none
/// for a moment while one app hands over to another.
const LOCKED_AFTER: Duration = Duration::from_secs(1);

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
    /// First, so the window goes before what draws into it.
    _window: Window,
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    context: ID3D11DeviceContext,
    root: ContainerVisual,
    /// The drifts, under the flakes.
    drifts: VisualCollection,
    flakes: VisualCollection,
    /// A picture of a flake of each size, and its side in pixels.
    sprites: Vec<(CompositionDrawingSurface, f32)>,
    /// Flakes that have finished, ready to be sent again, of each size and colour.
    spare: Vec<Vec<SpriteVisual>>,
    effect: Effect,
    _target: DesktopWindowTarget,
}

impl Stage {
    fn new(area: RECT, scale: f32, effect: Effect) -> windows::core::Result<Self> {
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
            let window = Window(hwnd);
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
                _window: window,
                compositor,
                graphics,
                context: context.ok_or_else(missing)?,
                root,
                drifts: drifts_layer.Children()?,
                flakes: flakes_layer.Children()?,
                sprites: Vec::new(),
                spare: vec![Vec::new(); SIZES * effect.variants()],
                effect,
                _target: target,
            };
            for size in 0..SIZES {
                for variant in 0..effect.variants() {
                    let (side, bytes) = picture(effect, effect.radius(size, scale), variant, scale);
                    let surface = stage.surface(side, side, &bytes)?;
                    stage.sprites.push((surface, side as f32));
                }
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
    fn sprite(&mut self, size: usize, variant: usize) -> windows::core::Result<SpriteVisual> {
        let index = size * self.effect.variants() + variant;
        if let Some(visual) = self.spare[index].pop() {
            return Ok(visual);
        }
        let (surface, side) = &self.sprites[index];
        let brush = self.compositor.CreateSurfaceBrushWithSurface(surface)?;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { x: *side, y: *side })?;
        visual.SetBrush(&brush)?;
        // A leaf turns about its middle.
        visual.SetCenterPoint(Vector3 {
            x: side / 2.0,
            y: side / 2.0,
            z: 0.0,
        })?;
        self.flakes.InsertAtTop(&visual)?;
        Ok(visual)
    }

    /// Puts a flake that has finished away, out of sight, to be sent again.
    fn put_away(&mut self, size: usize, variant: usize, visual: SpriteVisual) {
        let _ = visual.SetOpacity(0.0);
        self.spare[size * self.effect.variants() + variant].push(visual);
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

/// The effect's window, destroyed with this, also when the rest of a stage fails to be made.
struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

/// A picture of a flake of `radius`, its side and its pixels: a round, soft-edged dot of
/// snow, or a leaf of colour number `variant`.
fn picture(effect: Effect, radius: f32, variant: usize, scale: f32) -> (u32, Vec<u8>) {
    match effect {
        Effect::Snow => disc(radius),
        Effect::Leaves => leaf(radius, variant, scale),
        Effect::Petals => petal(radius, variant),
        Effect::Fireflies => glow(radius),
    }
}

/// The sky behind each season's small picture, at the top and at the bottom.
fn sky(effect: Effect) -> ([f32; 3], [f32; 3]) {
    match effect {
        Effect::Petals => ([150.0, 196.0, 240.0], [222.0, 214.0, 236.0]),
        Effect::Fireflies => ([24.0, 30.0, 66.0], [52.0, 74.0, 78.0]),
        Effect::Leaves => ([112.0, 92.0, 108.0], [214.0, 164.0, 116.0]),
        Effect::Snow => ([42.0, 62.0, 112.0], [108.0, 140.0, 190.0]),
    }
}

/// Where the few flakes of a small picture lie, as parts of its width and height.
const PREVIEW_PLACES: [(f32, f32); 7] = [
    (0.18, 0.24),
    (0.52, 0.14),
    (0.82, 0.32),
    (0.34, 0.54),
    (0.68, 0.60),
    (0.14, 0.80),
    (0.86, 0.84),
];

/// The small picture of choice `choice` of the setting for Settings, `width` by `height`
/// pixels with rounded corners: blue, green, red and alpha, already multiplied. Off is a
/// struck-through square, auto the four seasons side by side.
pub fn preview(choice: u8, width: u32, height: u32, scale: f32) -> Vec<u8> {
    const YEAR: [Effect; 4] = [
        Effect::Petals,
        Effect::Fireflies,
        Effect::Leaves,
        Effect::Snow,
    ];
    let mut bytes = vec![0u8; (width * height * 4) as usize];
    let effect = match choice {
        2..=5 => Some(YEAR[usize::from(choice) - 2]),
        _ => None,
    };
    for y in 0..height {
        let down = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let across = (x as f32 + 0.5) / width as f32;
            let shown = effect.or((choice == 1).then(|| YEAR[((across * 4.0) as usize).min(3)]));
            let (colour, alpha) = match shown {
                Some(effect) => {
                    let (top, bottom) = sky(effect);
                    let mix = |k: usize| top[k] + (bottom[k] - top[k]) * down;
                    ([mix(0), mix(1), mix(2)], 1.0)
                }
                // Off: a faint square with a slash from the lower left to the upper right.
                None => {
                    let (w, h) = (width as f32, height as f32);
                    let (px, py) = (x as f32 + 0.5 - w / 2.0, y as f32 + 0.5 - h / 2.0);
                    let slash = px.abs() < h * 0.22
                        && ((px + py).abs() / std::f32::consts::SQRT_2) < 0.9 * scale;
                    ([128.0, 128.0, 132.0], if slash { 0.8 } else { 0.14 })
                }
            };
            let at = ((y * width + x) * 4) as usize;
            bytes[at] = (colour[2] * alpha) as u8;
            bytes[at + 1] = (colour[1] * alpha) as u8;
            bytes[at + 2] = (colour[0] * alpha) as u8;
            bytes[at + 3] = (255.0 * alpha) as u8;
        }
    }
    for (i, &(px, py)) in PREVIEW_PLACES.iter().enumerate() {
        // Auto has one in each of its four strips.
        let (effect, px, py) = match (effect, choice) {
            (Some(effect), _) => (effect, px, py),
            (None, 1) if i < 4 => (
                YEAR[i],
                (i as f32 + 0.5) / 4.0,
                if i % 2 == 0 { 0.34 } else { 0.66 },
            ),
            _ => continue,
        };
        let radius = scale
            * match effect {
                Effect::Snow => 1.2 + (i % 3) as f32 * 0.6,
                Effect::Leaves => 4.5 + (i % 3) as f32,
                Effect::Petals => 3.5 + (i % 3) as f32 * 0.8,
                Effect::Fireflies => 5.0 + (i % 3) as f32 * 1.5,
            };
        let (side, flake) = picture(effect, radius, i % effect.variants(), scale);
        let left = (px * width as f32) as i32 - side as i32 / 2;
        let top = (py * height as f32) as i32 - side as i32 / 2;
        lay(&mut bytes, width, height, &flake, side, (left, top));
    }
    round(&mut bytes, width, height, 6.0 * scale);
    bytes
}

/// Lays the square picture `top` of side `side` over `under` with its corner at `at`.
fn lay(under: &mut [u8], width: u32, height: u32, top: &[u8], side: u32, at: (i32, i32)) {
    for row in 0..side as i32 {
        for column in 0..side as i32 {
            let (x, y) = (at.0 + column, at.1 + row);
            if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                continue;
            }
            let from = ((row * side as i32 + column) * 4) as usize;
            let to = ((y * width as i32 + x) * 4) as usize;
            let keep = 255 - u32::from(top[from + 3]);
            for k in 0..4 {
                let mixed = u32::from(top[from + k]) + u32::from(under[to + k]) * keep / 255;
                under[to + k] = mixed.min(255) as u8;
            }
        }
    }
}

/// Rounds the corners of a picture off.
fn round(bytes: &mut [u8], width: u32, height: u32, radius: f32) {
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (radius - px).max(px - (width as f32 - radius)).max(0.0);
            let dy = (radius - py).max(py - (height as f32 - radius)).max(0.0);
            let cover = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            if cover < 1.0 {
                let at = ((y * width + x) * 4) as usize;
                for part in &mut bytes[at..at + 4] {
                    *part = (f32::from(*part) * cover) as u8;
                }
            }
        }
    }
}

/// A picture of a firefly `radius` across its glow: a small bright light in a soft halo.
fn glow(radius: f32) -> (u32, Vec<u8>) {
    let side = (radius * 2.0).ceil() as u32 + 2;
    let middle = side as f32 / 2.0;
    let mut bytes = vec![0u8; (side * side * 4) as usize];
    for row in 0..side {
        for column in 0..side {
            let distance = ((column as f32 + 0.5 - middle).powi(2)
                + (row as f32 + 0.5 - middle).powi(2))
            .sqrt();
            let core = (radius * 0.24 + 0.5 - distance).clamp(0.0, 1.0);
            let halo = (1.0 - distance / radius).max(0.0).powi(2) * 0.85;
            let alpha = core.max(halo);
            let at = ((row * side + column) * 4) as usize;
            for (k, channel) in [2, 1, 0].into_iter().enumerate() {
                let part = GLOW_HALO[channel] + (GLOW_CORE[channel] - GLOW_HALO[channel]) * core;
                bytes[at + k] = (part * alpha) as u8;
            }
            bytes[at + 3] = (255.0 * alpha) as u8;
        }
    }
    (side, bytes)
}

/// A firefly's way from one place to another, bending toward `via`.
#[derive(Clone, Copy, PartialEq)]
struct Path {
    from: (f32, f32),
    via: (f32, f32),
    to: (f32, f32),
    began: Instant,
    seconds: f32,
    /// It is darting away from the pointer.
    fleeing: bool,
}

impl Path {
    /// Where it is `along` the way, from 0 to 1.
    fn at(&self, along: f32) -> (f32, f32) {
        let t = along.clamp(0.0, 1.0);
        let mix = |a: f32, b: f32, c: f32| {
            (1.0 - t) * (1.0 - t) * a + 2.0 * (1.0 - t) * t * b + t * t * c
        };
        (
            mix(self.from.0, self.via.0, self.to.0),
            mix(self.from.1, self.via.1, self.to.1),
        )
    }

    fn now(&self, now: Instant) -> (f32, f32) {
        self.at((now - self.began).as_secs_f32() / self.seconds)
    }
}

/// A picture of a blossom petal as long as `radius` is wide: narrow where it grew, broad and
/// notched at the far end, paler toward the stem, in the colour number `variant`.
fn petal(radius: f32, variant: usize) -> (u32, Vec<u8>) {
    let side = (radius * 2.0).ceil() as u32 + 2;
    let middle = side as f32 / 2.0;
    let colour = PETAL_COLOURS[variant % PETAL_COLOURS.len()];
    let (sin, cos) = (-0.6_f32).sin_cos();
    let mut bytes = vec![0u8; (side * side * 4) as usize];
    for row in 0..side {
        for column in 0..side {
            let (dx, dy) = (column as f32 + 0.5 - middle, row as f32 + 0.5 - middle);
            let along = (dx * cos - dy * sin) / radius;
            let across = dx * sin + dy * cos;
            if along.abs() > 1.0 {
                continue;
            }
            // Wider toward the far end.
            let half = 0.72 * radius * (1.0 - along * along).sqrt() * (0.7 + 0.3 * along);
            let inside = (half - across.abs() + 0.5).clamp(0.0, 1.0);
            // The notch: a small wedge out of the far end.
            let notch = ((along - 0.68) * radius * 0.9 - across.abs() + 0.5).clamp(0.0, 1.0);
            let ends = ((1.0 - along.abs()) * radius + 0.5).clamp(0.0, 1.0);
            let alpha = inside * ends * (1.0 - notch);
            if alpha <= 0.0 {
                continue;
            }
            let pale = (-along).max(0.0) * 0.6;
            let shade = if across < 0.0 { 1.03 } else { 0.94 };
            let at = ((row * side + column) * 4) as usize;
            for (k, part) in [colour[2], colour[1], colour[0]].into_iter().enumerate() {
                let part = ((part + (255.0 - part) * pale) * shade).min(255.0);
                bytes[at + k] = (part * alpha) as u8;
            }
            bytes[at + 3] = (255.0 * alpha) as u8;
        }
    }
    (side, bytes)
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

/// A picture of a leaf as long as `radius` is wide, pointed at both ends and tilted a little,
/// with a darker rib along it, lit from one side, in the colour number `variant`.
fn leaf(radius: f32, variant: usize, scale: f32) -> (u32, Vec<u8>) {
    let side = (radius * 2.0).ceil() as u32 + 2;
    let middle = side as f32 / 2.0;
    let colour = LEAF_COLOURS[variant % LEAF_COLOURS.len()];
    let tilt = -0.45_f32;
    let (sin, cos) = tilt.sin_cos();
    let mut bytes = vec![0u8; (side * side * 4) as usize];
    for row in 0..side {
        for column in 0..side {
            let (dx, dy) = (column as f32 + 0.5 - middle, row as f32 + 0.5 - middle);
            // Along the leaf, from -1 at the stalk to 1 at the tip, and across it in pixels.
            let along = (dx * cos - dy * sin) / radius;
            let across = dx * sin + dy * cos;
            if along.abs() > 1.0 + 0.6 / radius {
                continue;
            }
            let half = 0.55 * radius * (1.0 - along * along).max(0.0).powf(0.8);
            let inside = (half - across.abs() + 0.5).clamp(0.0, 1.0);
            // The ends are cut off softly too.
            let ends = ((1.0 - along.abs()) * radius + 0.5).clamp(0.0, 1.0);
            let alpha = inside * ends;
            if alpha <= 0.0 {
                continue;
            }
            let mut shade = if across < 0.0 { 1.1 } else { 0.9 };
            if across.abs() < 0.55 * scale.max(1.0) && along > -0.8 && along < 0.9 {
                shade *= 0.72;
            }
            let at = ((row * side + column) * 4) as usize;
            bytes[at] = (colour[2] * shade).min(255.0) as u8;
            bytes[at + 1] = (colour[1] * shade).min(255.0) as u8;
            bytes[at + 2] = (colour[0] * shade).min(255.0) as u8;
            bytes[at] = (f32::from(bytes[at]) * alpha) as u8;
            bytes[at + 1] = (f32::from(bytes[at + 1]) * alpha) as u8;
            bytes[at + 2] = (f32::from(bytes[at + 2]) * alpha) as u8;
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
    /// A firefly, wandering.
    Glow(Path),
}

/// A flake: the compositor moves it, and this says when its fall ends.
struct Flake {
    visual: SpriteVisual,
    size: usize,
    variant: usize,
    kind: Kind,
    ends: Instant,
}

/// The snow along the top edge of a window.
struct Drift {
    effect: Effect,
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
    effect: Effect,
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
    /// Since when no window has been in front.
    no_front_since: Option<Instant>,
}

impl Seasons {
    pub fn new(dock: HWND) -> Self {
        DOCK.store(dock.0 as isize, Ordering::Relaxed);
        Self {
            show: None,
            timer_ms: WAITING_MS,
            no_front_since: None,
        }
    }

    /// Starts, looks after or ends the effect as things are now: `effect` is the setting (0
    /// is off), `idle_only` that it only shows while the PC is left alone, `area` the screen it
    /// covers, `allowed` false while what's on screen keeps it away, and `dock` the Dock's bar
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
        let month = unsafe { GetLocalTime() }.wMonth;
        let kind = Effect::from_setting(effect, month);
        let wanted = kind.is_some() && allowed && !self.locked(now) && !battery_saver();
        match (&mut self.show, kind) {
            (None, Some(kind)) => {
                if wanted && (!idle_only || idle() >= IDLE_AFTER) {
                    self.begin(kind, area, scale, now, dock);
                }
            }
            (None, None) => {}
            (Some(show), kind) => {
                // The Dock slid away, came back or moved: its snow is looked at now.
                if show.dock != dock {
                    show.next_look = now;
                }
                show.dock = dock;
                // With the choice made, anything done at the PC ends it; so does anything that
                // keeps it away.
                // Another screen, or this one at another resolution or turned.
                let moved = show.screen != area;
                let busy = idle_only && idle() < IDLE_AFTER;
                // Another season was picked.
                let changed = kind != Some(show.effect);
                if show.leaving.is_none() && (!wanted || busy || moved || changed) {
                    show.leaving = Some(now);
                    show.stage.fade(0.0, FADE_OUT.as_secs_f32());
                }
            }
        }
        self.look(now);
        let ms = if self.show.is_some() { 250 } else { WAITING_MS };
        (std::mem::replace(&mut self.timer_ms, ms) != ms).then_some(ms)
    }

    /// The PC is locked (no window has been in front for a while): the lock screen is another
    /// desktop, and nothing there has the focus on this one.
    fn locked(&mut self, now: Instant) -> bool {
        if !unsafe { GetForegroundWindow() }.is_invalid() {
            self.no_front_since = None;
            return false;
        }
        now.duration_since(*self.no_front_since.get_or_insert(now)) >= LOCKED_AFTER
    }

    fn begin(
        &mut self,
        effect: Effect,
        screen: RECT,
        scale: f32,
        now: Instant,
        dock: Option<RECT>,
    ) {
        // One pixel short of the screen's edges all round: a window that covers the whole
        // screen is taken by Windows for a full-screen app, and the Dock would hide.
        let area = RECT {
            left: screen.left + 1,
            top: screen.top + 1,
            right: screen.right - 1,
            bottom: screen.bottom - 1,
        };
        let Ok(stage) = Stage::new(area, scale, effect) else {
            return;
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
            | 0x9E37_79B9;
        let mut show = Show {
            effect,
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
        let count = (width * height / (effect.area_per_flake() * scale * scale)) as usize;
        let count = count.min(MOST_AMBIENT);
        for _ in 0..count {
            if effect == Effect::Fireflies {
                show.start_firefly(None, None, None, now);
            } else {
                show.start_ambient(None, now, true);
            }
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
        let effect = self.effect;
        let seed = &mut self.seed;
        // Near flakes are big, fast and bright; far ones small, slow and faint.
        let (size, variant) = match &flake {
            Some(f) => (f.size, f.variant),
            None => (
                (random(seed) * SIZES as f32) as usize % SIZES,
                (random(seed) * effect.variants() as f32) as usize % effect.variants(),
            ),
        };
        let depth = size as f32 / (SIZES - 1) as f32;
        let radius = effect.radius(size, scale);
        let side = radius * 2.0 + 2.0;
        let speed = effect.speed(depth) * scale * (0.85 + 0.3 * random(seed));
        let from = if at_start {
            -side + random(seed) * (height + side)
        } else {
            -side
        };
        let to = height + side;
        let seconds = (to - from) / speed;
        // It sways from side to side as it falls.
        let rate = match effect {
            Effect::Snow => 0.6 + 1.4 * random(seed),
            Effect::Leaves => 0.5 + 0.6 * random(seed),
            Effect::Petals => 0.6 + 0.8 * random(seed),
            Effect::Fireflies => 1.0,
        };
        let (least, most) = effect.sway();
        let sway = (least + (most - least) * random(seed)) * scale / rate;
        let phase = random(seed) * std::f32::consts::TAU;
        let x = random(seed) * width;
        let cycles = (seconds * rate / std::f32::consts::TAU).max(0.5);
        let steps = ((cycles * 8.0).ceil() as usize).clamp(4, 80);
        let wave = |along: f32| (phase + along * cycles * std::f32::consts::TAU).sin();
        let sideways: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                let along = i as f32 / steps as f32;
                (along, x - side / 2.0 + sway * wave(along))
            })
            .collect();
        // A leaf rocks with its sway and turns slowly as it comes down.
        let turning: Option<Vec<(f32, f32)>> = effect.turns().then(|| {
            let spin = (random(seed) - 0.5) * 2.0 * 360.0 * (0.3 + 0.7 * random(seed));
            let rock = 25.0 + 35.0 * random(seed);
            let base = random(seed) * 360.0;
            (0..=steps)
                .map(|i| {
                    let along = i as f32 / steps as f32;
                    (along, base + spin * along + rock * wave(along + 0.2))
                })
                .collect()
        });
        let visual = match flake {
            Some(f) => f.visual,
            None => match self.stage.sprite(size, variant) {
                Ok(visual) => visual,
                Err(_) => return,
            },
        };
        let opacity = effect.opacity(depth);
        let _ = visual.SetOpacity(opacity);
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
        if let Some(turning) = turning {
            let _ = self
                .stage
                .animate(&visual, h!("RotationAngleInDegrees"), seconds, &turning);
        }
        self.flakes.push(Flake {
            visual,
            size,
            variant,
            kind: Kind::Ambient,
            ends: now + Duration::from_secs_f32(seconds),
        });
    }

    /// Sends a firefly on its next stretch: `flake` on from `from`, or a new one anywhere.
    /// `away` sends it darting off in that direction instead of wandering.
    fn start_firefly(
        &mut self,
        flake: Option<Flake>,
        from: Option<(f32, f32)>,
        away: Option<(f32, f32)>,
        now: Instant,
    ) {
        let (width, height) = self.size();
        let scale = self.scale;
        let seed = &mut self.seed;
        let size = match &flake {
            Some(f) => f.size,
            None => (random(seed) * SIZES as f32) as usize % SIZES,
        };
        let depth = size as f32 / (SIZES - 1) as f32;
        // Fireflies keep to the lower part of the screen, more than the very top.
        let top = height * 0.12;
        let from = from.unwrap_or_else(|| {
            (
                random(seed) * width,
                top + random(seed).sqrt() * (height - top),
            )
        });
        let keep = |p: (f32, f32)| {
            (
                p.0.clamp(0.0, width),
                p.1.clamp(top, (height - 8.0).max(top)),
            )
        };
        let (via, to, seconds) = match away {
            Some((x, y)) => {
                let via = (from.0 + x * 110.0 * scale, from.1 + y * 110.0 * scale);
                let to = (
                    via.0 + (random(seed) - 0.5) * 70.0 * scale,
                    via.1 + (random(seed) - 0.5) * 70.0 * scale,
                );
                (keep(via), keep(to), 0.8)
            }
            None => {
                let to = keep((
                    from.0 + (random(seed) - 0.5) * 260.0 * scale,
                    from.1 + (random(seed) - 0.5) * 180.0 * scale,
                ));
                let via = keep((
                    (from.0 + to.0) / 2.0 + (random(seed) - 0.5) * 200.0 * scale,
                    (from.1 + to.1) / 2.0 + (random(seed) - 0.5) * 160.0 * scale,
                ));
                let way = (to.0 - from.0).hypot(to.1 - from.1);
                let speed = self.effect.speed(depth) * scale;
                (via, to, (way / speed).clamp(2.0, 7.0))
            }
        };
        let path = Path {
            from,
            via,
            to,
            began: now,
            seconds,
            fleeing: away.is_some(),
        };
        // Dim, a flash, dim again, and sometimes a second flash.
        let blink: [(f32, f32); 5] = if path.fleeing {
            [(0.0, 1.0), (0.25, 0.9), (0.5, 0.6), (0.75, 0.3), (1.0, 0.1)]
        } else {
            let first = 0.15 + 0.2 * random(seed);
            let dark = first + 0.2 + 0.2 * random(seed);
            let second = if random(seed) < 0.5 { 0.8 } else { 0.1 };
            [
                (0.0, 0.1),
                (first, 1.0),
                (dark, 0.1),
                (dark + 0.1, second),
                (1.0, 0.1),
            ]
        };
        let visual = match flake {
            Some(f) => f.visual,
            None => match self.stage.sprite(size, 0) {
                Ok(visual) => visual,
                Err(_) => return,
            },
        };
        let half = self.effect.radius(size, scale) + 1.0;
        const STEPS: usize = 10;
        let (mut across, mut down) = (Vec::new(), Vec::new());
        for i in 0..=STEPS {
            let along = i as f32 / STEPS as f32;
            let (x, y) = path.at(along);
            across.push((along, x - half));
            down.push((along, y - half));
        }
        let _ = visual.SetOffset(Vector3 {
            x: from.0 - half,
            y: from.1 - half,
            z: 0.0,
        });
        let _ = self
            .stage
            .animate(&visual, h!("Offset.X"), seconds, &across);
        let _ = self.stage.animate(&visual, h!("Offset.Y"), seconds, &down);
        let _ = self.stage.animate(&visual, h!("Opacity"), seconds, &blink);
        self.flakes.push(Flake {
            visual,
            size,
            variant: 0,
            kind: Kind::Glow(path),
            ends: now + Duration::from_secs_f32(seconds),
        });
    }

    /// Sends off the fireflies the pointer moves fast among. Returns whether it is moving
    /// near any.
    fn scatter(&mut self, here: (f32, f32), speed: f32, now: Instant) -> bool {
        let scale = self.scale;
        let mut near = false;
        let mut index = self.flakes.len();
        // Backwards: one that is sent off goes to the end of the list.
        while index > 0 {
            index -= 1;
            let Kind::Glow(path) = self.flakes[index].kind else {
                continue;
            };
            let at = path.now(now);
            let (dx, dy) = (at.0 - here.0, at.1 - here.1);
            let distance = dx.hypot(dy);
            near |= distance < 140.0 * scale;
            if distance < 70.0 * scale && speed >= SWEEP_SPEED * scale && !path.fleeing {
                let apart = distance.max(1.0);
                let flake = self.flakes.swap_remove(index);
                self.start_firefly(Some(flake), Some(at), Some((dx / apart, dy / apart)), now);
            }
        }
        near && speed > 20.0 * scale
    }

    /// A colour for a flake of a kind that comes in several.
    fn variant(&mut self) -> usize {
        (random(&mut self.seed) * self.effect.variants() as f32) as usize % self.effect.variants()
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
        let effect = self.effect;
        let size = (random(&mut self.seed) * SIZES as f32) as usize % SIZES;
        let variant = self.variant();
        let depth = size as f32 / (SIZES - 1) as f32;
        let radius = effect.radius(size, scale);
        let half = radius + 1.0;
        let speed = effect.speed(depth) * scale;
        let seconds = ((to.1 - from.1) / speed).max(0.05);
        let Ok(visual) = self.stage.sprite(size, variant) else {
            return;
        };
        let opacity = effect.opacity(depth);
        let _ = visual.SetOpacity(opacity);
        if effect.turns() {
            let start = random(&mut self.seed) * 360.0;
            let turn = (random(&mut self.seed) - 0.5) * 200.0;
            let _ = self.stage.animate(
                &visual,
                h!("RotationAngleInDegrees"),
                seconds,
                &[(0.0, start), (1.0, start + turn)],
            );
        }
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
            variant,
            kind: Kind::Ledge {
                key,
                column,
                amount: effect.deposit(radius),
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
        let variant = self.variant();
        let Ok(visual) = self.stage.sprite(size, variant) else {
            return;
        };
        if self.effect.turns() {
            let start = random(&mut self.seed) * 360.0;
            let turn = (random(&mut self.seed) - 0.5) * 2.0 * 720.0 * life;
            let _ = self.stage.animate(
                &visual,
                h!("RotationAngleInDegrees"),
                life,
                &[(0.0, start), (1.0, start + turn)],
            );
        }
        let radius = self.effect.radius(size, self.scale);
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
            variant,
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
                Kind::Glow(path) if !leaving => {
                    self.start_firefly(Some(flake), Some(path.to), None, now)
                }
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
                    self.stage.put_away(flake.size, flake.variant, flake.visual);
                }
                _ => self.stage.put_away(flake.size, flake.variant, flake.visual),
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
            let old = std::mem::replace(
                &mut self.drifts[index],
                Drift::new(self.effect, key, frame, z),
            );
            self.drop_snow(old);
            self.attach(index);
        }
        any
    }

    /// Looks at the windows again: each one that has a bare top edge gets a drift, and a
    /// window that has been closed or minimized drops its snow.
    fn look_at_windows(&mut self) {
        // Fireflies don't settle anywhere.
        if self.effect == Effect::Fireflies {
            return;
        }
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
                    self.drifts.push(Drift::new(self.effect, key, frame, z));
                    self.attach(at);
                }
                (Some(drift), false) => self.drop_snow(drift),
                (None, true) => {
                    self.drifts.push(Drift::new(self.effect, key, frame, z));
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
            self.drifts[index].owed += self.effect.ledge_rate() * width * dt;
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
        if self.effect == Effect::Fireflies {
            return self.scatter(here, speed, Instant::now());
        }
        let reach = 16.0 * scale;
        let mut near_snow = false;
        let mut thrown = 0.0;
        let mut at = Vec::new();
        for drift in &mut self.drifts {
            let top = drift.frame.top as f32;
            if here.0 < drift.frame.left as f32 - reach
                || here.0 > drift.frame.right as f32 + reach
                || here.1 < top - self.effect.drift_max() - 60.0 * scale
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
    fn new(effect: Effect, hwnd: isize, frame: RECT, z: usize) -> Self {
        let columns = ((frame.right - frame.left) / COLUMN + 1) as usize;
        let width = (frame.right - frame.left).clamp(0, 4096);
        Self {
            effect,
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
                *height = (*height + amount * share).min(self.effect.drift_max());
            }
        }
        let from = column.saturating_sub(18);
        let to = (column + 18).min(self.height.len());
        slump(&mut self.height, from, to, self.effect.slope());
        self.mark(from as i32 * COLUMN, to as i32 * COLUMN + COLUMN);
    }
}

/// The columns from `from` to `to` settle: a column standing more than `slope` higher than the
/// next gives half of the excess to it. Past the ends of the drift there's nothing, and what
/// slides over is lost.
fn slump(height: &mut [f32], from: usize, to: usize, slope: f32) {
    for _ in 0..3 {
        if from == 0 && height[0] > slope {
            height[0] -= (height[0] - slope) / 2.0;
        }
        let last = height.len() - 1;
        if to >= last && height[last] > slope {
            height[last] -= (height[last] - slope) / 2.0;
        }
        for i in from.saturating_sub(1)..to.min(height.len().saturating_sub(1)) {
            let difference = height[i] - height[i + 1];
            if difference.abs() > slope {
                let moved = (difference.abs() - slope) / 2.0;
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
        // Leaves lie in an uneven litter: its top is ragged, and each leaf is its own colour.
        let high = match drift.effect {
            Effect::Snow => high,
            Effect::Leaves | Effect::Petals | Effect::Fireflies => {
                high * (0.72 + 0.5 * unit(hash(x as u32 / 3, 7)))
            }
        };
        for k in 0..high.ceil() as i32 {
            let row = ROWS - 1 - k;
            if row < 0 {
                break;
            }
            let cover = (high - k as f32).clamp(0.0, 1.0);
            let depth = (high - 1.0 - k as f32).max(0.0);
            let (colour, alpha) = match drift.effect {
                // Bright at the surface, bluer lower down, darkest against the window's edge.
                Effect::Snow => {
                    let shade = (depth / 5.0).min(1.0);
                    let colour = if k == 0 {
                        [196.0, 212.0, 238.0]
                    } else {
                        [
                            250.0 - 34.0 * shade,
                            252.0 - 23.0 * shade,
                            255.0 - 8.0 * shade,
                        ]
                    };
                    (colour, 0.97 * cover)
                }
                Effect::Leaves | Effect::Petals | Effect::Fireflies => {
                    let colours = drift.effect.colours();
                    let one = colours[hash(x as u32 / 2, k as u32 + 11) as usize % colours.len()];
                    // Darker deeper down and against the window's edge; petals only a little.
                    let (edge, fall) = if drift.effect == Effect::Petals {
                        (0.8, 0.18)
                    } else {
                        (0.5, 0.5)
                    };
                    let shade = if k == 0 {
                        edge
                    } else {
                        (1.05 - fall * (depth / 9.0).min(1.0))
                            * (0.9 + 0.2 * unit(hash(x as u32, k as u32)))
                    };
                    ([one[0] * shade, one[1] * shade, one[2] * shade], cover)
                }
            };
            let index = ((row * width + x) * 4) as usize;
            drift.bytes[index] = (colour[2].min(255.0) * alpha) as u8;
            drift.bytes[index + 1] = (colour[1].min(255.0) * alpha) as u8;
            drift.bytes[index + 2] = (colour[0].min(255.0) * alpha) as u8;
            drift.bytes[index + 3] = (255.0 * alpha) as u8;
        }
    }
}

/// A number made from `a` and `b` that looks random but is always the same for them.
fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

/// A number from 0 up to 1 made from `h`.
fn unit(h: u32) -> f32 {
    (h & 0xFFFF) as f32 / 65535.0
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
        assert_eq!(Effect::Snow.radius(0, 1.0), 1.0);
        assert_eq!(Effect::Snow.radius(SIZES - 1, 1.0), 3.0);
        assert_eq!(Effect::Snow.radius(SIZES - 1, 2.0), 6.0);
        // Leaves are bigger.
        assert!(Effect::Leaves.radius(0, 1.0) >= 5.0);
    }

    #[test]
    fn snow_piles_up_in_the_middle_and_slumps_toward_the_ends() {
        let mut drift = Drift::new(Effect::Snow, 1, frame(100, 200, 500, 600), 0);
        for _ in 0..400 {
            drift.add(100, 2.5);
        }
        let middle = drift.height[100];
        assert!(middle > 5.0 && middle <= Effect::Snow.drift_max());
        // No column stands much higher than its neighbour.
        for pair in drift.height.windows(2) {
            assert!(
                (pair[0] - pair[1]).abs() <= Effect::Snow.slope() * 1.6,
                "{pair:?}"
            );
        }
        assert!(drift.height[100] > drift.height[60]);
    }

    #[test]
    fn a_refitted_drift_keeps_its_snow_where_it_lay() {
        let mut drift = Drift::new(Effect::Snow, DOCK_KEY, frame(100, 200, 500, 260), 0);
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
        let mut drift = Drift::new(Effect::Snow, 1, frame(0, 100, 100, 200), 0);
        for _ in 0..5000 {
            drift.add(25, 3.0);
        }
        assert!(
            drift
                .height
                .iter()
                .all(|h| *h <= Effect::Snow.drift_max() + 0.001)
        );
    }

    #[test]
    fn the_part_that_changed_is_what_is_marked() {
        let mut drift = Drift::new(Effect::Snow, 1, frame(0, 100, 400, 200), 0);
        assert_eq!(drift.dirty, None);
        drift.add(100, 2.0);
        let (from, to) = drift.dirty.unwrap();
        assert!(from <= 200 && to >= 200 && to - from < 100);
    }

    #[test]
    fn a_drift_is_drawn_above_its_windows_edge() {
        let mut drift = Drift::new(Effect::Snow, 1, frame(20, 60, 180, 110), 0);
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
        let mut drift = Drift::new(Effect::Snow, 1, frame(20, 60, 180, 110), 1);
        for _ in 0..100 {
            drift.add(40, 2.0);
        }
        // A window covering the heap's place (x = 100 on screen), in front.
        let front = [frame(0, 30, 120, 100)];
        let whole = drift.width();
        paint_drift(&mut drift, &front, 0, whole);
        assert_eq!(alpha(&drift, 80, 0), 0);
        let mut bare = Drift::new(Effect::Snow, 1, frame(20, 60, 180, 110), 1);
        for _ in 0..100 {
            bare.add(40, 2.0);
        }
        let whole = bare.width();
        paint_drift(&mut bare, &[], 0, whole);
        assert!(alpha(&bare, 80, 0) > 100);
    }

    #[test]
    fn a_leaf_picture_has_its_colour_and_fits_its_square() {
        for variant in 0..LEAF_COLOURS.len() {
            let (side, bytes) = leaf(8.0, variant, 1.0);
            assert_eq!(bytes.len(), (side * side * 4) as usize);
            let mut opaque = 0;
            for pixel in bytes.chunks_exact(4) {
                assert!(pixel[0] <= pixel[3] && pixel[1] <= pixel[3] && pixel[2] <= pixel[3]);
                opaque += usize::from(pixel[3] > 200);
            }
            // A leaf is a good part of its square but not all of it.
            let share = opaque as f32 / (side * side) as f32;
            assert!(share > 0.12 && share < 0.6, "{share}");
        }
        // The first colour is orange: more red than blue.
        let (side, bytes) = leaf(8.0, 0, 1.0);
        let (mut red, mut blue) = (0u32, 0u32);
        for pixel in bytes.chunks_exact(4) {
            blue += u32::from(pixel[0]);
            red += u32::from(pixel[2]);
        }
        assert!(red > blue * 2, "{side}");
    }

    #[test]
    fn leaves_lie_in_a_lower_ragged_litter_of_many_colours() {
        let mut drift = Drift::new(Effect::Leaves, 1, frame(0, 100, 400, 200), 0);
        for _ in 0..3000 {
            drift.add(100, 4.0);
        }
        assert!(
            drift
                .height
                .iter()
                .all(|h| *h <= Effect::Leaves.drift_max() + 0.001)
        );
        let whole = drift.width();
        paint_drift(&mut drift, &[], 0, whole);
        // Several different colours show along the heap.
        let mut colours = std::collections::HashSet::new();
        for x in 150..250 {
            let at = (((ROWS - 2) * whole + x) * 4) as usize;
            colours.insert((drift.bytes[at], drift.bytes[at + 1], drift.bytes[at + 2]));
        }
        assert!(colours.len() > 5, "{}", colours.len());
    }

    #[test]
    fn a_petal_picture_is_pink_and_notched() {
        for variant in 0..PETAL_COLOURS.len() {
            let (side, bytes) = petal(8.0, variant);
            assert_eq!(bytes.len(), (side * side * 4) as usize);
            let mut opaque = 0;
            for pixel in bytes.chunks_exact(4) {
                assert!(pixel[0] <= pixel[3] && pixel[1] <= pixel[3] && pixel[2] <= pixel[3]);
                assert!(pixel[2] >= pixel[1], "no greener than it is red");
                opaque += usize::from(pixel[3] > 200);
            }
            let share = opaque as f32 / (side * side) as f32;
            assert!(share > 0.15 && share < 0.7, "{share}");
        }
    }

    #[test]
    fn a_firefly_is_a_bright_middle_in_a_fading_glow() {
        let (side, bytes) = glow(10.0);
        let alpha = |x: u32| bytes[((side / 2 * side + x) * 4 + 3) as usize];
        assert_eq!(alpha(side / 2), 255);
        assert!(alpha(side / 2 + 5) > 20 && alpha(side / 2 + 5) < 120);
        assert_eq!(alpha(0), 0);
        for pixel in bytes.chunks_exact(4) {
            assert!(pixel[0] <= pixel[3] && pixel[1] <= pixel[3] && pixel[2] <= pixel[3]);
        }
    }

    #[test]
    fn a_fireflys_way_starts_and_ends_where_it_says() {
        let began = Instant::now();
        let path = Path {
            from: (10.0, 20.0),
            via: (60.0, 100.0),
            to: (110.0, 20.0),
            began,
            seconds: 4.0,
            fleeing: false,
        };
        assert_eq!(path.at(0.0), (10.0, 20.0));
        assert_eq!(path.at(1.0), (110.0, 20.0));
        assert_eq!(path.now(began + Duration::from_secs(2)), (60.0, 60.0));
        assert_eq!(path.now(began + Duration::from_secs(9)), (110.0, 20.0));
    }

    #[test]
    fn the_seasons_come_from_the_setting() {
        assert_eq!(Effect::from_setting(0, 12), None);
        assert_eq!(Effect::from_setting(2, 12), Some(Effect::Petals));
        assert_eq!(Effect::from_setting(3, 12), Some(Effect::Fireflies));
        assert_eq!(Effect::from_setting(4, 12), Some(Effect::Leaves));
        assert_eq!(Effect::from_setting(5, 6), Some(Effect::Snow));
        assert_eq!(NAMES.len(), 5);
    }

    #[test]
    fn filled_screens_keep_it_away_only_by_choice_and_while_in_use() {
        for desktop_only in [false, true] {
            for idle_only in [false, true] {
                // A full-screen app keeps it away whatever is chosen.
                for filled in [false, true] {
                    assert!(!allowed(true, filled, desktop_only, idle_only));
                }
                // Over the desktop and smaller windows it always shows.
                assert!(allowed(false, false, desktop_only, idle_only));
            }
        }
        assert!(!allowed(false, true, true, false));
        assert!(allowed(false, true, false, false));
        // Left for when the PC is alone, it shows as before.
        assert!(allowed(false, true, true, true));
        assert!(allowed(false, true, false, true));
    }

    #[test]
    fn auto_follows_the_calendar() {
        let auto = |month| Effect::from_setting(1, month).unwrap();
        for month in [3, 4, 5] {
            assert_eq!(auto(month), Effect::Petals);
        }
        for month in [6, 7, 8] {
            assert_eq!(auto(month), Effect::Fireflies);
        }
        for month in [9, 10, 11] {
            assert_eq!(auto(month), Effect::Leaves);
        }
        for month in [12, 1, 2] {
            assert_eq!(auto(month), Effect::Snow);
        }
    }

    #[test]
    fn each_choice_has_its_own_rounded_picture() {
        let all: Vec<Vec<u8>> = (0..=5).map(|c| preview(c, 56, 40, 1.0)).collect();
        for (i, picture) in all.iter().enumerate() {
            assert_eq!(picture.len(), 56 * 40 * 4);
            assert_eq!(picture[3], 0, "the corner is cut off");
            for pixel in picture.chunks_exact(4) {
                assert!(pixel[0] <= pixel[3] && pixel[1] <= pixel[3] && pixel[2] <= pixel[3]);
            }
            assert!(all[i + 1..].iter().all(|other| other != picture));
        }
    }

    #[test]
    fn only_windows_in_front_that_reach_the_edge_hide_a_drift() {
        let drift = Drift::new(Effect::Snow, 1, frame(20, 60, 180, 110), 3);
        let frames = [
            frame(0, 30, 120, 100),   // covers the row above the edge
            frame(0, 200, 120, 300),  // far below
            frame(300, 30, 400, 100), // to the side
            frame(20, 60, 180, 110),  // the window itself, not in front
        ];
        assert_eq!(hiding(&frames, &drift), vec![frames[0]]);
    }
}
