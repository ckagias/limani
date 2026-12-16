//! The genie effect, as macOS minimizes windows: the window bends into a funnel and pours down
//! it into its Dock icon. Restoring a window from the Dock plays it backwards.
//!
//! Windows can't bend another app's window, so a picture of it is cut into thin strips, and
//! the compositor moves them, on its own thread and at the screen's refresh rate: Limani only
//! starts them. The picture is copied from the screen, which takes a few frames; meanwhile the
//! window's live thumbnail stands where the window was. The picture is kept, packed small,
//! while the window is minimized, as a minimized window can't be copied, to pour it out again.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tiny_skia::{IntSize, Pixmap};
use windows::Foundation::{Size, TimeSpan};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionGraphicsDevice, CompositionPropertySet,
    CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmFlush, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CAPTUREBLT, GetDC, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromRect, ReleaseDC, SRCCOPY,
};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, IsIconic, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowDisplayAffinity,
    SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{HSTRING, Interface, h, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::settings::DockSide;
use crate::surface::Surface;

/// Roughly how tall each strip is on screen, in pixels, and how many there may be.
const STRIP: f32 = 3.0;
const STRIPS: (usize, usize) = (20, 400);
/// How many points of its curves the compositor is given, to fill in between.
const STEPS: u32 = 30;
/// Rows of the next strip that each one draws too, so no gap shows between them.
const OVERLAP: f32 = 1.0;
/// Frames the strips cover the live thumbnail before it goes: they come a little after it's
/// asked for, and it goes at once.
const HANDOVER: u32 = 3;
/// How long a copy of the screen may take.
const PATIENCE: Duration = Duration::from_millis(750);
/// How long the picture stays over a window being restored: some are still blank 150 ms in.
const SETTLE: Duration = Duration::from_millis(250);
/// How much memory the packed pictures of minimized windows may take. Past that the oldest
/// go, and those windows come back without the genie.
const KEPT_BYTES: usize = 32 << 20;

pub struct Genie {
    /// Holds the live thumbnail.
    stand: HWND,
    /// What draws the strips; made the first time it's needed.
    stage: Option<Stage>,
    run: Option<Run>,
    /// A window whose picture has flowed out of its icon, to be restored now.
    restore: Option<HWND>,
    /// Pictures of the windows minimized with the genie, oldest first.
    kept: Vec<Kept>,
    /// How long a window takes to pour into its icon, or out of it.
    pub seconds: f32,
    /// The screen edge the Dock is along, which the window pours towards.
    pub side: DockSide,
}

struct Kept {
    window: HWND,
    picture: Packed,
    /// Where it was on screen.
    place: RECT,
}

/// A window's picture as a PNG, once it's been packed.
type Packed = Arc<OnceLock<Vec<u8>>>;

/// Opaque pixels, top row first, each blue, green, red, alpha.
struct Picture {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

struct Run {
    /// The window being minimized or restored.
    target: HWND,
    /// Flowing out of the icon rather than into it.
    reverse: bool,
    below: HWND,
    /// Where the window's picture is, and its icon.
    window: RECT,
    icon: RECT,
    phase: Phase,
    /// The live thumbnail, while there is one.
    thumbnail: Option<isize>,
    /// The picture being packed on the way in, to be kept.
    packed: Packed,
}

enum Phase {
    /// The screen is being copied: the picture arrives here.
    Copying(Instant, Receiver<Option<Arc<Picture>>>),
    /// The kept picture is being unpacked, to pour out.
    Unpacking(Instant, Receiver<Picture>),
    /// The strips move by themselves; the frames since they started are counted.
    Flying {
        started: Instant,
        frames: u32,
        /// The strips read their place from this.
        _drive: CompositionPropertySet,
    },
    /// The window is being restored under its picture.
    Settling(Instant),
}

impl Genie {
    pub fn new(stand: HWND) -> Self {
        Self {
            stand,
            stage: None,
            run: None,
            restore: None,
            kept: Vec::new(),
            seconds: 0.5,
            side: DockSide::Bottom,
        }
    }

    /// The window a reverse run is restoring, if one is.
    pub fn restoring(&self) -> Option<HWND> {
        self.run
            .as_ref()
            .filter(|run| run.reverse)
            .map(|run| run.target)
    }

    /// The window to restore now, once its picture has flowed out of its icon (or the run
    /// was cut short). The caller restores it with nothing borrowed.
    pub fn take_restore(&mut self) -> Option<HWND> {
        self.restore.take()
    }

    /// The window the genie is pouring, either way.
    pub fn target(&self) -> Option<HWND> {
        self.run.as_ref().map(|run| run.target)
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    /// Starts pouring `window`'s picture from `place` (its rectangle on screen, including the
    /// invisible resize borders) into `icon`, or with `reverse` out of `icon` into its place.
    /// Kept below `below`, the Dock. Returns false, doing nothing, if there's no picture of
    /// the window to show.
    pub fn start(
        &mut self,
        window: HWND,
        icon: RECT,
        place: RECT,
        below: HWND,
        reverse: bool,
    ) -> bool {
        self.stop();
        if self.stage.is_none() {
            self.stage = Stage::new().ok();
        }
        if self.stage.is_none() {
            return false;
        }
        if reverse {
            self.pour_out(window, icon, below)
        } else {
            self.pour_in(window, icon, place, below)
        }
    }

    fn pour_in(&mut self, window: HWND, icon: RECT, place: RECT, below: HWND) -> bool {
        self.kept.retain(|kept| kept.window != window);
        let Some((thumbnail, size)) = register(self.stand, window) else {
            return false;
        };
        let shown = picture_place(place, size);
        // Only what's on the screen can be copied from it.
        let visible = overlap(shown, screen_of(shown));
        let (width, height) = (visible.right - visible.left, visible.bottom - visible.top);
        if width < 100 || height < 60 {
            unsafe {
                let _ = DwmUnregisterThumbnail(thumbnail);
            }
            return false;
        }
        let around = union(shown, icon);
        show_thumbnail(thumbnail, shown, around);
        place_window(self.stand, around, below);
        // The Dock may be over the window, and isn't part of its picture.
        unsafe {
            let _ = SetWindowDisplayAffinity(below, WDA_EXCLUDEFROMCAPTURE);
        }
        let (send, receive) = channel();
        let packed = Packed::default();
        let small = packed.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = DwmFlush();
            }
            let copied = copy_screen(visible).map(Arc::new);
            let picture = copied.clone();
            let _ = send.send(copied);
            // After the picture is on its way, so the flight doesn't wait for it.
            if let Some(png) = picture.and_then(|picture| pack(&picture)) {
                let _ = small.set(png);
            }
        });
        self.run = Some(Run {
            target: window,
            reverse: false,
            below,
            window: visible,
            icon,
            phase: Phase::Copying(Instant::now(), receive),
            thumbnail: Some(thumbnail),
            packed,
        });
        true
    }

    fn pour_out(&mut self, window: HWND, icon: RECT, below: HWND) -> bool {
        let Some(kept) = self.kept.iter().find(|kept| kept.window == window) else {
            return false;
        };
        let (send, receive) = channel();
        let small = kept.picture.clone();
        std::thread::spawn(move || {
            // Restored the moment it was minimized, it may still be being packed.
            let asked = Instant::now();
            while small.get().is_none() && asked.elapsed() < PATIENCE {
                std::thread::sleep(Duration::from_millis(2));
            }
            if let Some(picture) = small.get().and_then(|png| unpack(png)) {
                let _ = send.send(picture);
            }
        });
        self.run = Some(Run {
            target: window,
            reverse: true,
            below,
            window: kept.place,
            icon,
            phase: Phase::Unpacking(Instant::now(), receive),
            thumbnail: None,
            packed: Packed::default(),
        });
        true
    }

    /// Sees to what comes next, once a frame.
    pub fn step(&mut self, now: Instant) {
        let (seconds, side) = (self.seconds, self.side);
        let (Some(run), Some(stage)) = (&mut self.run, &self.stage) else {
            return;
        };
        match &mut run.phase {
            Phase::Unpacking(started, unpacked) => match unpacked.try_recv() {
                Ok(picture) => {
                    match stage.fly(
                        &picture, run.window, run.icon, run.below, side, true, seconds,
                    ) {
                        Ok(drive) => {
                            run.phase = Phase::Flying {
                                started: Instant::now(),
                                frames: 0,
                                _drive: drive,
                            };
                        }
                        Err(_) => self.stop(),
                    }
                }
                Err(TryRecvError::Empty) if started.elapsed() < PATIENCE => {}
                _ => self.stop(),
            },
            Phase::Copying(started, copy) => match copy.try_recv() {
                Ok(Some(picture)) => {
                    unsafe {
                        let _ = SetWindowDisplayAffinity(run.below, WDA_NONE);
                    }
                    match stage.fly(
                        &picture, run.window, run.icon, run.below, side, false, seconds,
                    ) {
                        Ok(drive) => {
                            // The live thumbnail goes just under the strips.
                            place_window(self.stand, union(run.window, run.icon), stage.hwnd);
                            if let Some(thumbnail) = run.thumbnail {
                                show_thumbnail(thumbnail, run.window, union(run.window, run.icon));
                            }
                            let kept = Kept {
                                window: run.target,
                                picture: run.packed.clone(),
                                place: run.window,
                            };
                            keep(&mut self.kept, kept);
                            run.phase = Phase::Flying {
                                started: Instant::now(),
                                frames: 0,
                                _drive: drive,
                            };
                        }
                        Err(_) => self.stop(),
                    }
                }
                Err(TryRecvError::Empty) if started.elapsed() < PATIENCE => {}
                _ => self.stop(),
            },
            Phase::Flying {
                started, frames, ..
            } => {
                *frames += 1;
                if !run.reverse
                    && *frames > HANDOVER
                    && let Some(thumbnail) = run.thumbnail.take()
                {
                    unsafe {
                        let _ = DwmUnregisterThumbnail(thumbnail);
                    }
                }
                if now.saturating_duration_since(*started).as_secs_f32() < seconds {
                    return;
                }
                if !run.reverse {
                    self.stop();
                    return;
                }
                // The window is restored underneath, and the picture stays over it until then.
                // Not the window's live thumbnail: until it's restored, that shows whatever
                // Windows has for a minimized window, which needn't look like the window.
                self.restore = Some(run.target);
                run.phase = Phase::Settling(now);
            }
            Phase::Settling(since) => {
                if now.saturating_duration_since(*since) >= SETTLE {
                    self.stop();
                }
            }
        }
    }

    /// Lets go of the pictures of windows that are no longer minimized, however they came
    /// back, or were closed.
    pub fn tidy(&mut self) {
        let busy = self.target();
        self.kept
            .retain(|kept| busy == Some(kept.window) || unsafe { IsIconic(kept.window) }.as_bool());
    }

    /// Lets go of everything, when the genie is turned off.
    pub fn put_away(&mut self) {
        self.stop();
        self.kept = Vec::new();
        self.stage = None;
    }

    pub fn stop(&mut self) {
        let Some(run) = self.run.take() else { return };
        // A window cut short on its way out of the Dock is still restored.
        if run.reverse && !matches!(run.phase, Phase::Settling(_)) {
            self.restore = Some(run.target);
        }
        if run.reverse {
            self.kept.retain(|kept| kept.window != run.target);
        }
        unsafe {
            if matches!(run.phase, Phase::Copying(..)) {
                let _ = SetWindowDisplayAffinity(run.below, WDA_NONE);
            }
            let _ = ShowWindow(self.stand, SW_HIDE);
            if let Some(thumbnail) = run.thumbnail {
                let _ = DwmUnregisterThumbnail(thumbnail);
            }
        }
        if let Some(stage) = &self.stage {
            stage.clear();
        }
    }
}

/// A window with no surface of its own, whose contents the compositor draws.
struct Stage {
    hwnd: HWND,
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    context: ID3D11DeviceContext,
    root: ContainerVisual,
    _target: DesktopWindowTarget,
}

impl Stage {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let compositor = crate::compositor::get()?;
            // Only to hand pictures over, so Windows' own software device does, at a fraction
            // of the memory the graphics card's driver would take.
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
            let hwnd = crate::win::popup(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                w!("LimaniGenie"),
                w!("Limani"),
            )?;
            let target = compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(hwnd, true)?;
            let root = compositor.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
            target.SetRoot(&root)?;
            Ok(Self {
                hwnd,
                compositor,
                graphics,
                context: context.ok_or_else(missing)?,
                root,
                _target: target,
            })
        }
    }

    /// Puts `picture` up at `window` and sets it off into `icon`, or with `reverse` out of it,
    /// taking `seconds`.
    fn fly(
        &self,
        picture: &Picture,
        window: RECT,
        icon: RECT,
        below: HWND,
        side: DockSide,
        reverse: bool,
        seconds: f32,
    ) -> windows::core::Result<CompositionPropertySet> {
        self.clear();
        let around = union(window, icon);
        let size = (around.right - around.left, around.bottom - around.top);
        let [window, icon] = [window, icon].map(|r| {
            let inside = RECT {
                left: r.left - around.left,
                top: r.top - around.top,
                right: r.right - around.left,
                bottom: r.bottom - around.top,
            };
            poured(inside, size, side)
        });
        let drive = self.bind(picture, window, icon, side, size.0 as f32, reverse)?;
        // Nothing shows past the icon: the strips vanish as they reach its far side.
        let under = match side {
            DockSide::Bottom => size.1 as f32 - icon[3],
            DockSide::Left | DockSide::Right => size.0 as f32 - icon[3],
        }
        .max(0.0);
        let (left, right, bottom) = match side {
            DockSide::Bottom => (0.0, 0.0, under),
            DockSide::Left => (under, 0.0, 0.0),
            DockSide::Right => (0.0, under, 0.0),
        };
        let clip = self
            .compositor
            .CreateInsetClipWithInsets(left, 0.0, right, bottom)?;
        self.root.SetClip(&clip)?;
        place_window(self.hwnd, around, below);

        let linear = self.compositor.CreateLinearEasingFunction()?;
        let travel = travel(window, icon);
        let animate = |name: &HSTRING, curve: fn(f32) -> f32, amount: f32| {
            let animation = self.compositor.CreateScalarKeyFrameAnimation()?;
            animation.SetDuration(TimeSpan {
                duration: (seconds * 1e7) as i64,
            })?;
            for i in 0..=STEPS {
                let t = i as f32 / STEPS as f32;
                let at = if reverse { 1.0 - t } else { t };
                animation.InsertKeyFrameWithEasingFunction(t, curve(at) * amount, &linear)?;
            }
            drive.StartAnimation(name, &animation)
        };
        animate(h!("bend"), bend, 1.0)?;
        animate(h!("shift"), slide, travel)?;
        Ok(drive)
    }

    /// Cuts `picture` into strips that each follow two numbers, `bend` and `shift`: how far
    /// the window's sides have bent into a funnel, and how far it has slid down it. `window`
    /// and `icon` are as `poured` gives them, `down` being towards the Dock along `side`, in
    /// a window `wide` pixels across. Returns what holds the two.
    fn bind(
        &self,
        picture: &Picture,
        window: [f32; 4],
        icon: [f32; 4],
        side: DockSide,
        wide: f32,
        reverse: bool,
    ) -> windows::core::Result<CompositionPropertySet> {
        let [left, top, right, bottom] = window;
        let [icon_left, icon_top, icon_right, icon_bottom] = icon;
        let start = if reverse { 1.0 } else { 0.0 };
        let drive = self.compositor.CreatePropertySet()?;
        drive.InsertScalar(h!("bend"), bend(start))?;
        drive.InsertScalar(h!("shift"), slide(start) * travel(window, icon))?;

        // How far along the funnel a strip's middle is. It rests from y0 to y1, and is cut
        // off at the bottom of the icon.
        let end = format!("Min(y1, ({icon_bottom:.3}) - d.shift)");
        let span = (icon_top - top).max(1.0);
        let along = format!(
            "((1 - Cos(3.14159265 * Clamp(((y0 + {end}) * 0.5 + d.shift - ({top:.3})) / {span:.3}, 0, 1))) * 0.5 * d.bend)"
        );
        let shift = icon_left - left;
        // The picture's rows and columns as the window pours: towards a side, its columns
        // are the rows that travel.
        let (rows_in, across) = match side {
            DockSide::Bottom => (picture.height, picture.width),
            DockSide::Left | DockSide::Right => (picture.width, picture.height),
        };
        let (width, narrower) = (right - left, (icon_right - icon_left) - (right - left));
        let cross = format!("({left:.3}) + ({shift:.3}) * {along}");
        let breadth = format!(
            "({width:.3} + ({narrower:.3}) * {along}) / {:.3}",
            across as f32
        );
        let length = format!("Max({end} - y0, 0) / rows");
        let (offset, scale) = match side {
            DockSide::Bottom => (
                format!("Vector3({cross}, y0 + d.shift, 0)"),
                format!("Vector3({breadth}, {length}, 1)"),
            ),
            DockSide::Right => (
                format!("Vector3(y0 + d.shift, {cross}, 0)"),
                format!("Vector3({length}, {breadth}, 1)"),
            ),
            // Mirrored: a strip's left edge is its far end, overlap and all.
            DockSide::Left => (
                format!(
                    "Vector3(({wide:.3}) - y0 - d.shift - {length} * (rows + {OVERLAP:.3}), {cross}, 0)"
                ),
                format!("Vector3({length}, {breadth}, 1)"),
            ),
        };
        let compositor = &self.compositor;
        let offset = compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(offset))?;
        let scale = compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(scale))?;
        offset.SetReferenceParameter(h!("d"), &drive)?;
        scale.SetReferenceParameter(h!("d"), &drive)?;

        let surface = self.surface(picture)?;
        let children = self.root.Children()?;
        // Rows on screen for each of the picture's.
        let stretch = (bottom - top) / rows_in as f32;
        for (row, rows) in strips(rows_in, bottom - top) {
            let y0 = top + row * stretch;
            let y1 = y0 + rows * stretch;
            let visual = match side {
                DockSide::Bottom => {
                    self.strip(&surface, (0.0, row), (picture.width as f32, rows + OVERLAP))?
                }
                DockSide::Right => self.strip(
                    &surface,
                    (row, 0.0),
                    (rows + OVERLAP, picture.height as f32),
                )?,
                // Its rows count from the picture's right side, the end farthest away.
                DockSide::Left => self.strip(
                    &surface,
                    (picture.width as f32 - row - rows - OVERLAP, 0.0),
                    (rows + OVERLAP, picture.height as f32),
                )?,
            };
            offset.SetScalarParameter(h!("y0"), y0)?;
            offset.SetScalarParameter(h!("y1"), y1)?;
            // Only a left-hand Dock's place for a strip goes by how many rows it has.
            offset.SetScalarParameter(h!("rows"), rows)?;
            scale.SetScalarParameter(h!("y0"), y0)?;
            scale.SetScalarParameter(h!("y1"), y1)?;
            scale.SetScalarParameter(h!("rows"), rows)?;
            visual.StartAnimation(h!("Offset"), &offset)?;
            visual.StartAnimation(h!("Scale"), &scale)?;
            children.InsertAtTop(&visual)?;
        }
        Ok(drive)
    }

    /// The part of `surface` from the corner `from`, `size` big.
    fn strip(
        &self,
        surface: &CompositionDrawingSurface,
        from: (f32, f32),
        size: (f32, f32),
    ) -> windows::core::Result<SpriteVisual> {
        let brush = self.compositor.CreateSurfaceBrushWithSurface(surface)?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        brush.SetTransformMatrix(Matrix3x2::translation(-from.0, -from.1))?;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2 {
            x: size.0,
            y: size.1,
        })?;
        visual.SetBrush(&brush)?;
        Ok(visual)
    }

    /// Hands `picture` to the compositor.
    fn surface(&self, picture: &Picture) -> windows::core::Result<CompositionDrawingSurface> {
        let surface = self.graphics.CreateDrawingSurface(
            Size {
                Width: picture.width as f32,
                Height: picture.height as f32,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let drawing: ICompositionDrawingSurfaceInterop = surface.cast()?;
        unsafe {
            // The texture is shared with other pictures: this one's corner is at `at`.
            let mut at = POINT::default();
            let texture: ID3D11Texture2D = drawing.BeginDraw(None, &mut at)?;
            let area = D3D11_BOX {
                left: at.x as u32,
                top: at.y as u32,
                front: 0,
                right: at.x as u32 + picture.width,
                bottom: at.y as u32 + picture.height,
                back: 1,
            };
            self.context.UpdateSubresource(
                &texture,
                0,
                Some(&area),
                picture.bytes.as_ptr().cast(),
                picture.width * 4,
                0,
            );
            drawing.EndDraw()?;
        }
        Ok(surface)
    }

    /// Takes the strips away.
    fn clear(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        if let Ok(children) = self.root.Children() {
            let _ = children.RemoveAll();
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// `picture` as a PNG, which loses nothing and takes a fraction of the room.
fn pack(picture: &Picture) -> Option<Vec<u8>> {
    let size = IntSize::from_wh(picture.width, picture.height)?;
    Pixmap::from_vec(picture.bytes.clone(), size)?
        .encode_png()
        .ok()
}

/// The picture `pack` made small.
fn unpack(small: &[u8]) -> Option<Picture> {
    let pixmap = Pixmap::decode_png(small).ok()?;
    Some(Picture {
        width: pixmap.width(),
        height: pixmap.height(),
        bytes: pixmap.take(),
    })
}

/// Adds `new` to the pictures `kept`, letting the oldest go if they take too much memory.
fn keep(kept: &mut Vec<Kept>, new: Kept) {
    kept.push(new);
    // One still being packed counts the next time.
    let one = |k: &Kept| k.picture.get().map_or(0, Vec::len);
    let size = |kept: &[Kept]| kept.iter().map(one).sum::<usize>();
    while size(kept) > KEPT_BYTES {
        kept.remove(0);
    }
}

/// `window`'s live thumbnail in `host`, and the size of the picture it shows.
fn register(host: HWND, window: HWND) -> Option<(isize, SIZE)> {
    unsafe {
        let thumbnail = DwmRegisterThumbnail(host, window).ok()?;
        match DwmQueryThumbnailSourceSize(thumbnail) {
            Ok(size) => Some((thumbnail, size)),
            Err(_) => {
                let _ = DwmUnregisterThumbnail(thumbnail);
                None
            }
        }
    }
}

/// Shows `thumbnail` at `place` on screen, in its window at `host`.
fn show_thumbnail(thumbnail: isize, place: RECT, host: RECT) {
    let properties = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION
            | DWM_TNP_VISIBLE
            | DWM_TNP_OPACITY
            | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: RECT {
            left: place.left - host.left,
            top: place.top - host.top,
            right: place.right - host.left,
            bottom: place.bottom - host.top,
        },
        opacity: 255,
        fVisible: true.into(),
        fSourceClientAreaOnly: false.into(),
        ..Default::default()
    };
    unsafe {
        let _ = DwmUpdateThumbnailProperties(thumbnail, &properties);
    }
}

/// Shows `hwnd` at `place`, right under `below`.
fn place_window(hwnd: HWND, place: RECT, below: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(below),
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

fn screen_of(rect: RECT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info.rcMonitor
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn overlap(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

/// Where in `place`, a window's rectangle, its picture `size` big goes. Most windows have
/// invisible borders at the sides and the bottom that the picture leaves out; a maximized
/// window's picture can be bigger than the place it fills, and is centred on it.
fn picture_place(place: RECT, size: SIZE) -> RECT {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    let (spare_w, spare_h) = (width - size.cx, height - size.cy);
    let side = spare_w / 2;
    let top = if spare_w >= 0 && spare_h >= 0 {
        (spare_h - side).max(0)
    } else {
        spare_h / 2
    };
    RECT {
        left: place.left + side,
        top: place.top + top,
        right: place.left + side + size.cx,
        bottom: place.top + top + size.cy,
    }
}

/// What's on screen in `place`.
fn copy_screen(place: RECT) -> Option<Picture> {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    let surface = Surface::new(width as u32, height as u32)?;
    let copied = unsafe {
        let screen = GetDC(None);
        let copied = BitBlt(
            surface.dc(),
            0,
            0,
            width,
            height,
            Some(screen),
            place.left,
            place.top,
            SRCCOPY | CAPTUREBLT,
        );
        ReleaseDC(None, screen);
        copied
    };
    copied.ok()?;
    let mut bytes = surface.bytes().to_vec();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    Some(Picture {
        width: width as u32,
        height: height as u32,
        bytes,
    })
}

/// The strips of a picture `height` rows tall, shown `on_screen` pixels tall: the first row
/// of each, and how many it has.
fn strips(height: u32, on_screen: f32) -> Vec<(f32, f32)> {
    let count = ((on_screen / STRIP) as usize).clamp(STRIPS.0, STRIPS.1);
    let row = |i: usize| {
        let row = i as f32 * height as f32 / count as f32;
        // Whole rows at full size, so that it starts out just like the window.
        if height as f32 == on_screen {
            row.floor()
        } else {
            row
        }
    };
    (0..count).map(|i| (row(i), row(i + 1) - row(i))).collect()
}

/// `r`, inside a window `size` big, as though the Dock along `side` were below: how far
/// across the pouring it starts, how far along it starts, and the same for where it ends.
fn poured(r: RECT, size: (i32, i32), side: DockSide) -> [f32; 4] {
    let (width, _) = size;
    let [left, top, right, bottom] = match side {
        DockSide::Bottom => [r.left, r.top, r.right, r.bottom],
        DockSide::Right => [r.top, r.left, r.bottom, r.right],
        DockSide::Left => [r.top, width - r.right, r.bottom, width - r.left],
    };
    [left as f32, top as f32, right as f32, bottom as f32]
}

/// How far down the window slides to be gone into the icon.
fn travel(window: [f32; 4], icon: [f32; 4]) -> f32 {
    (icon[3] - window[1]).max(0.0)
}

/// How far the window's sides have bent into a funnel at time `t`, 0 to 1.
fn bend(t: f32) -> f32 {
    let t = (t / 0.5).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the window has slid down the funnel at time `t`, 0 to 1: faster and faster.
fn slide(t: f32) -> f32 {
    let t = ((t - 0.15) / 0.85).clamp(0.0, 1.0);
    t * t
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_side_dock_pours_as_the_bottom_one_turned() {
        // An icon at a side of a window 1000 wide ends up "below" what pours into it.
        let window = rect(200, 100, 800, 500);
        let size = (1000, 600);
        let left = super::poured(rect(0, 280, 40, 320), size, super::DockSide::Left);
        let right = super::poured(rect(960, 280, 1000, 320), size, super::DockSide::Right);
        for (icon, side) in [
            (left, super::DockSide::Left),
            (right, super::DockSide::Right),
        ] {
            let window = super::poured(window, size, side);
            assert!(icon[1] > window[3], "the icon is past the window");
            assert_eq!(
                window[2] - window[0],
                400.0,
                "the window's height goes across"
            );
            assert_eq!(window[3] - window[1], 600.0);
        }
    }

    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn it_starts_as_the_window_and_ends_in_the_icon() {
        assert_eq!((bend(0.0), slide(0.0)), (0.0, 0.0));
        assert_eq!((bend(1.0), slide(1.0)), (1.0, 1.0));
    }

    #[test]
    fn strips_cover_the_whole_picture() {
        for (height, on_screen) in [(1040, 1040.0), (520, 1040.0), (90, 90.0), (4000, 4000.0)] {
            let strips = strips(height, on_screen);
            assert!(strips.len() >= STRIPS.0 && strips.len() <= STRIPS.1);
            let mut at = 0.0;
            for (row, rows) in strips {
                assert!((row - at).abs() < 0.01 && rows > 0.0);
                at = row + rows;
            }
            assert!((at - height as f32).abs() < 0.01);
        }
    }

    #[test]
    fn the_picture_goes_where_the_window_showed() {
        // An ordinary window's leaves out the borders at its sides and bottom.
        let shown = picture_place(rect(100, 100, 916, 709), SIZE { cx: 800, cy: 601 });
        assert_eq!(shown, rect(108, 100, 908, 701));
        // A maximized one's can hang over the work area.
        let shown = picture_place(rect(0, 28, 1920, 1040), SIZE { cx: 1936, cy: 1028 });
        assert_eq!(shown, rect(-8, 20, 1928, 1048));
    }

    #[test]
    fn the_oldest_pictures_go_when_they_take_too_much_memory() {
        let picture = |id: usize, bytes| Kept {
            window: HWND(id as _),
            picture: Arc::new(OnceLock::from(vec![0; bytes])),
            place: RECT::default(),
        };
        let mut kept = Vec::new();
        for id in 1..=5 {
            keep(&mut kept, picture(id, KEPT_BYTES / 3));
        }
        let ids: Vec<usize> = kept.iter().map(|k| k.window.0 as usize).collect();
        assert_eq!(ids, [3, 4, 5]);
        keep(&mut kept, picture(6, KEPT_BYTES + 1));
        assert!(kept.is_empty());
    }

    #[test]
    fn a_packed_picture_comes_back_as_it_was() {
        let picture = Picture {
            width: 3,
            height: 2,
            bytes: (0..6u8).flat_map(|i| [i * 40, 7, 255 - i, 255]).collect(),
        };
        let full = unpack(&pack(&picture).unwrap()).unwrap();
        assert_eq!((full.width, full.height), (3, 2));
        assert_eq!(full.bytes, picture.bytes);
    }

    /// Pours a small window of its own in and out at the top left of the screen, and saves
    /// what that looks like.
    #[test]
    #[ignore = "shows a window for a moment, and writes genie-*.png"]
    fn play() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe extern "system" fn proc(
            hwnd: HWND,
            message: u32,
            wparam: windows::Win32::Foundation::WPARAM,
            lparam: windows::Win32::Foundation::LPARAM,
        ) -> windows::Win32::Foundation::LRESULT {
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
        crate::win::register(crate::win::bare_class(w!("LimaniGenie"), proc));
        crate::win::register(crate::win::bare_class(w!("LimaniGenieTest"), proc));
        let style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let ghost = style | WS_EX_NOREDIRECTIONBITMAP;
        let window = crate::win::popup(style, w!("LimaniGenieTest"), w!("Test")).unwrap();
        let stand = crate::win::popup(ghost, w!("LimaniGenie"), w!("Limani")).unwrap();
        // Stands in for the Dock, over the bottom of the window.
        let dock = crate::win::popup(style | WS_EX_LAYERED, w!("LimaniGenieTest"), w!("Dock"));
        let dock = dock.unwrap();
        let place = rect(60, 60, 560, 460);
        let icon = rect(300, 600, 348, 648);
        place_window(dock, rect(60, 420, 560, 660), HWND_TOPMOST);
        let mut bar = tiny_skia::Pixmap::new(500, 240).unwrap();
        bar.fill(tiny_skia::Color::from_rgba8(255, 0, 255, 60));
        let bar_surface = Surface::new(500, 240).unwrap();
        bar_surface.present(dock, &bar, POINT { x: 60, y: 420 });
        place_window(window, place, dock);
        let pump = || unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            let _ = DwmFlush();
        };
        // Coloured bands, so that bending shows.
        let mut look = tiny_skia::Pixmap::new(500, 400).unwrap();
        for (i, pixel) in look.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % 500, i / 500);
            let light = if (x / 25 + y / 25) % 2 == 0 { 230 } else { 90 };
            pixel.copy_from_slice(&[light, (y / 2) as u8, 255 - (y / 2) as u8, 255]);
        }
        let look = Surface::from_pixmap(&look).unwrap();
        unsafe {
            let dc = GetDC(Some(window));
            let _ = BitBlt(dc, 0, 0, 500, 400, Some(look.dc()), 0, 0, SRCCOPY);
            ReleaseDC(Some(window), dc);
        }
        for _ in 0..20 {
            pump();
        }
        let save = |name: &str| {
            let picture = copy_screen(rect(0, 0, 700, 700)).unwrap();
            let mut image = tiny_skia::Pixmap::new(700, 700).unwrap();
            for (to, from) in image
                .data_mut()
                .chunks_exact_mut(4)
                .zip(picture.bytes.chunks_exact(4))
            {
                to.copy_from_slice(&[from[2], from[1], from[0], 255]);
            }
            image.save_png(name).unwrap();
        };
        let mut genie = Genie::new(stand);
        let made = Instant::now();
        genie.stage = Some(Stage::new().unwrap());
        println!("stage made in {:?}", made.elapsed());
        for reverse in [false, true] {
            let began = Instant::now();
            assert!(genie.start(window, icon, place, dock, reverse));
            if !reverse {
                unsafe {
                    let _ = ShowWindow(window, SW_HIDE);
                }
            }
            println!("reverse {reverse}: start took {:?}", began.elapsed());
            let (mut flying, mut slowest) = (None, Duration::ZERO);
            let mut shots = vec![0.1, 0.25, 0.4];
            while genie.active() {
                pump();
                let step = Instant::now();
                genie.step(Instant::now());
                slowest = slowest.max(step.elapsed());
                let Some(Run {
                    phase: Phase::Flying { started, .. },
                    ..
                }) = &genie.run
                else {
                    continue;
                };
                if flying.is_none() {
                    flying = Some(began.elapsed());
                }
                let t = started.elapsed().as_secs_f32();
                if shots.first().is_some_and(|&at| t >= at) {
                    save(&format!("genie-{reverse}-{}.png", 4 - shots.len()));
                    shots.remove(0);
                }
            }
            println!("flew after {flying:?}, slowest step {slowest:?}");
            assert_eq!(genie.take_restore().is_some(), reverse);
        }
    }
}
