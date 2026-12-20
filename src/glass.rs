//! Glass for Limani's panels (the Dock, the menu bar and the rest): what's under a panel shows
//! through blurred, as on macOS. The panels are layered windows, which the compositor can't
//! blur behind, so a window with no surface of its own lies right under each, over the same
//! area, and the compositor draws the glass there: the blurred backdrop under a thin tint, lit
//! from above with a sheen and a bright edge, over a soft shadow, cut to the panel's rounded
//! shape, which follows the panel as it changes size and slides. The pointer passes straight
//! through it. A panel that opens over an app gets flat glass, as macOS's looks there.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};

use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionColorSpace, CompositionEffectBrush,
    CompositionEffectSourceParameter, CompositionLinearGradientBrush,
    CompositionRoundedRectangleGeometry, CompositionVisualSurface, Compositor, ContainerVisual,
    ShapeVisual, SpriteVisual,
};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1ColorMatrix, Common::D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED as PREMULTIPLIED_MODE,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
    ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, implement, w};
use windows_numerics::{Vector2, Vector3};

/// The glass's place inside its panel's window: left, top, width and height, and its corners'
/// radius, in pixels.
#[derive(Clone, Copy, PartialEq)]
pub struct Bar {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

/// What a panel's glass looks like: its tint as red, green, blue and alpha, in dark and in
/// light, and how it catches the light. All of it has a sheen along the top.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub tint: ([u8; 4], [u8; 4]),
    /// A fine edge, bright at the top left and bottom right and faint between.
    pub rim: bool,
    /// Light held just inside that edge, fading inwards, so the glass looks thick.
    pub bevel: bool,
    /// A soft shadow under it: blur radius, how far down, and how dark (alpha).
    pub shadow: Option<(f32, f32, u8)>,
    /// How much the colours behind are lifted: 1 leaves them, 1.4 is CSS's `saturate(140%)`.
    pub saturation: f32,
}

/// Control Center's tiles: clear, thick glass.
pub const TILE: Look = Look {
    tint: ([40, 40, 44, 52], [255, 255, 255, 80]),
    rim: true,
    bevel: true,
    shadow: Some((12.0, 3.0, 48)),
    saturation: 1.4,
};

/// The Dock: the same glass, standing higher off the desktop.
pub const DOCK: Look = Look {
    shadow: Some((30.0, 12.0, 64)),
    ..TILE
};

/// The menu bar: clear glass with no edge, which would run along the screen's own.
pub const MENU_BAR: Look = Look {
    tint: ([20, 20, 24, 56], [255, 255, 255, 90]),
    rim: false,
    bevel: false,
    shadow: None,
    saturation: 1.4,
};

/// Panels full of words, such as menus, Spotlight and Apps: a little denser than the tiles,
/// so they read over a window as well as over the wallpaper.
pub const PANEL: Look = Look {
    tint: ([40, 40, 44, 88], [246, 246, 248, 112]),
    ..DOCK
};

/// Cards that stand in a column, such as Notification Center's: the panel glass with a shorter
/// shadow, which would otherwise fall on the card below.
pub const CARD: Look = Look {
    shadow: Some((12.0, 3.0, 48)),
    ..PANEL
};

/// Small labels, such as an app's name over its Dock icon: too small to look thick, with a
/// small shadow.
pub const LABEL: Look = Look {
    bevel: false,
    shadow: Some((8.0, 2.0, 40)),
    ..PANEL
};

/// A panel's glass over an app, as macOS's: its tint in dark and in light, nearly solid, and
/// a plain fine edge, brightest along the top, with no sheen or thickness.
const FLAT_TINT: ([u8; 4], [u8; 4]) = ([46, 46, 46, 205], [246, 246, 248, 215]);
const FLAT_RIM: ([u8; 4], [u8; 4]) = ([95, 60, 60, 75], [170, 120, 120, 150]);

/// The Glass setting is on. Off until Limani reads its settings, and so in tests' pictures.
static ON: AtomicBool = AtomicBool::new(false);
/// Liquid Glass is set to Tinted.
static TINTED: AtomicBool = AtomicBool::new(false);
/// How much of what a tint lets through Tinted takes away.
const TINTED_SHARE: f32 = 0.45;
/// Windows' "Transparency effects" is on. Without it Windows hands out a solid colour in place
/// of the blur, so there's no glass and every panel draws its own background as before.
static CLEAR: AtomicBool = AtomicBool::new(true);
/// Counts changes to Windows' transparency and colours, and to Clear or Tinted; each glass made
/// before the latest is made afresh.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Turns glass on or off everywhere, as the setting says.
pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Makes every glass Tinted or Clear, as the setting says. Returns whether that changed, so
/// what's showing is drawn again.
pub fn set_tinted(tinted: bool) -> bool {
    let changed = TINTED.swap(tinted, Ordering::Relaxed) != tinted;
    if changed {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

/// Whether glass is Tinted now.
pub fn tinted() -> bool {
    TINTED.load(Ordering::Relaxed)
}

/// A tint's red, green, blue and alpha as the glass takes it: as it is when Clear, more
/// solid when Tinted.
pub fn tint(colour: [u8; 4], tinted: bool) -> [u8; 4] {
    let [r, g, b, a] = colour;
    if !tinted {
        return colour;
    }
    let more = f32::from(255 - a) * TINTED_SHARE;
    [r, g, b, a + more.round() as u8]
}

/// Windows' transparency or colours changed: every glass is made afresh at its next showing,
/// as a blur made while transparency was off stays solid even once it's on.
pub fn changed() {
    CLEAR.store(transparency_on(), Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Whether Windows' "Transparency effects" is on, as last read.
pub fn transparent() -> bool {
    CLEAR.load(Ordering::Relaxed)
}

/// Whether panels have glass under them now.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed) && CLEAR.load(Ordering::Relaxed)
}

/// The glass under one panel. Nothing is made until it first shows.
pub struct Glass {
    look: Look,
    window: Option<HWND>,
    /// Made the first time the glass shows.
    scene: Option<Scene>,
    /// Where the window is on screen, while it's showing.
    placed: Option<RECT>,
    bar: Option<Bar>,
    /// The `GENERATION` the scene was made in.
    generation: u32,
    /// It opened over an app.
    flat: bool,
    /// What its panel found as it opened, for glass that doesn't look for itself.
    told: Option<bool>,
    /// The compositor couldn't make it: the panel draws its own background.
    failed: bool,
}

struct Scene {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    shadow_host: SpriteVisual,
    /// The bar's shape, drawn off screen for the shadow to take its shape from.
    mask: ShapeVisual,
    mask_outline: CompositionRoundedRectangleGeometry,
    mask_surface: CompositionVisualSurface,
    glass: ContainerVisual,
    outline: CompositionRoundedRectangleGeometry,
    rim: ShapeVisual,
    rim_outline: CompositionRoundedRectangleGeometry,
    /// The white along the top, whose depth `fit` sets.
    sheen: CompositionLinearGradientBrush,
    /// The bands of light inside the edge, each with how far in its path runs.
    bands: Vec<(CompositionRoundedRectangleGeometry, f32)>,
    /// Whether it was made for the dark look.
    dark: bool,
    /// Whether it was made for opening over an app.
    flat: bool,
}

impl Glass {
    pub const fn new(look: Look) -> Self {
        Self {
            look,
            window: None,
            scene: None,
            placed: None,
            bar: None,
            generation: 0,
            flat: false,
            told: None,
            failed: false,
        }
    }

    /// Whether there's glass, so the panel leaves its own background see-through, only
    /// keeping it clickable.
    pub fn shows(&self) -> bool {
        on() && !self.failed
    }

    /// Says whether its panel opens over an app, so that all of a panel's glass looks alike.
    pub fn set_flat(&mut self, flat: bool) {
        self.told = Some(flat);
    }

    /// Whether the glass is on the screen.
    pub fn placed(&self) -> bool {
        self.placed.is_some()
    }

    /// Hides the glass until it's next put somewhere.
    pub fn hide(&mut self) {
        if self.placed.take().is_some()
            && let Some(window) = self.window
        {
            unsafe {
                let _ = ShowWindow(window, SW_HIDE);
            }
        }
    }

    /// Fades the glass with its panel, from 0 (gone) to 1.
    pub fn fade(&self, opacity: f32) {
        if let Some(scene) = &self.scene {
            let _ = scene.root.SetOpacity(opacity);
        }
    }

    /// Tucks the glass back right under `panel`, after the panel was raised to the front.
    pub fn restack(&self, panel: HWND) {
        if self.placed.is_some()
            && let Some(window) = self.window
        {
            unsafe {
                let _ = SetWindowPos(
                    window,
                    Some(panel),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
    }

    /// The glass for a panel drawn at `position` on a canvas of `size`, its rounded rectangle
    /// at `left`, `top`, `width` by `height` with corners of `radius` inside it.
    pub fn sync_panel(&mut self, panel: HWND, position: POINT, size: (u32, u32), bar: Bar) {
        let area = RECT {
            left: position.x,
            top: position.y,
            right: position.x + size.0 as i32,
            bottom: position.y + size.1 as i32,
        };
        self.sync(panel, Some(area), bar);
    }

    /// Hides the glass and lets go of what the compositor holds for it.
    pub fn put_away(&mut self) {
        self.hide();
        self.drop_scene();
    }

    fn drop_scene(&mut self) {
        if let Some(old) = self.scene.take() {
            let _ = old.root.Children().and_then(|c| c.RemoveAll());
        }
        self.bar = None;
    }

    /// Puts the glass just under `panel`, over `area` (screen pixels, the panel window's own),
    /// with the glass itself at `bar` inside it; with no area, or glass off, hides it.
    pub fn sync(&mut self, panel: HWND, area: Option<RECT>, bar: Bar) {
        // The window reaches past the panel's as far as the shadow does, so it isn't cut off.
        let reach = self
            .look
            .shadow
            .map_or(0, |(blur, down, _)| (blur + down).ceil() as i32);
        let area = area.map(|a| RECT {
            left: a.left - reach,
            top: a.top - reach,
            right: a.right + reach,
            bottom: a.bottom + reach,
        });
        let bar = Bar {
            left: bar.left + reach as f32,
            top: bar.top + reach as f32,
            ..bar
        };
        let Some(area) = area.filter(|_| self.shows()) else {
            if !on() {
                self.put_away();
            } else {
                self.hide();
            }
            return;
        };
        let Some(window) = self.window.or_else(|| make_window().ok()) else {
            self.failed = true;
            return;
        };
        self.window = Some(window);
        // Looked at as it opens, unless the panel has said. The Dock and the menu bar go
        // solid over apps instead.
        if let Some(flat) = self.told {
            self.flat = flat;
        } else if self.placed.is_none() && self.look != DOCK && self.look != MENU_BAR {
            let at = |from: i32, by: f32| from + by.round() as i32;
            self.flat = crate::lens::over_app(RECT {
                left: at(area.left, bar.left),
                top: at(area.top, bar.top),
                right: at(area.left, bar.left + bar.width),
                bottom: at(area.top, bar.top + bar.height),
            });
        }
        let dark = crate::theme::dark();
        let generation = GENERATION.load(Ordering::Relaxed);
        if self.generation != generation
            || self
                .scene
                .as_ref()
                .is_none_or(|scene| scene.dark != dark || scene.flat != self.flat)
        {
            self.drop_scene();
            self.generation = generation;
            // Without it the blurred backdrop shows black.
            let yes = BOOL::from(true);
            unsafe {
                let _ = DwmSetWindowAttribute(
                    window,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&raw const yes).cast(),
                    size_of::<BOOL>() as u32,
                );
            }
            self.scene = Scene::new(window, dark, self.flat, self.look).ok();
            if self.scene.is_none() {
                self.failed = true;
                self.hide();
                return;
            }
        }
        if self.bar != Some(bar)
            && let Some(scene) = &self.scene
        {
            let _ = scene.fit(bar);
            self.bar = Some(bar);
        }
        if self.placed != Some(area) {
            self.placed = Some(area);
            unsafe {
                let _ = SetWindowPos(
                    window,
                    Some(panel),
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        self.drop_scene();
        if let Some(window) = self.window.take() {
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
    }
}

/// A window with no surface of its own, which the pointer passes straight through.
fn make_window() -> windows::core::Result<HWND> {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        crate::win::register(crate::win::bare_class(w!("LimaniGlass"), plain_proc));
    });
    crate::win::popup(
        WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE,
        w!("LimaniGlass"),
        w!("Limani"),
    )
}

impl Scene {
    fn new(window: HWND, dark: bool, flat: bool, look: Look) -> windows::core::Result<Self> {
        let pick = |(on_dark, on_light): ([u8; 4], [u8; 4])| {
            let [r, g, b, a] = if dark { on_dark } else { on_light };
            rgba(r, g, b, a)
        };
        let c: Compositor = crate::compositor::get()?;
        let target = unsafe {
            c.cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(window, true)?
        };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        target.SetRoot(&root)?;

        // A soft shadow under the glass, lifting it off what's behind. Its shape comes from a
        // rounded rectangle the compositor draws off screen.
        let mask_outline = c.CreateRoundedRectangleGeometry()?;
        let mask_shape = c.CreateSpriteShapeWithGeometry(&mask_outline)?;
        mask_shape.SetFillBrush(&c.CreateColorBrushWithColor(rgba(255, 255, 255, 255))?)?;
        let mask = c.CreateShapeVisual()?;
        mask.Shapes()?.Append(&mask_shape)?;
        let mask_surface = c.CreateVisualSurface()?;
        mask_surface.SetSourceVisual(&mask)?;
        let shadow_host = c.CreateSpriteVisual()?;
        if let Some((blur, down, alpha)) = look.shadow {
            let shadow = c.CreateDropShadow()?;
            shadow.SetMask(&c.CreateSurfaceBrushWithSurface(&mask_surface)?)?;
            shadow.SetBlurRadius(blur)?;
            shadow.SetOffset(Vector3 {
                x: 0.0,
                y: down,
                z: 0.0,
            })?;
            shadow.SetColor(rgba(0, 0, 0, alpha))?;
            shadow_host.SetShadow(&shadow)?;
        }

        // The blur with its colours lifted and a tint over it, cut to the panel's shape.
        let glass = c.CreateContainerVisual()?;
        let outline = c.CreateRoundedRectangleGeometry()?;
        glass.SetClip(&c.CreateGeometricClipWithGeometry(&outline)?)?;
        let fills: [CompositionBrush; 2] = [
            saturated_backdrop(&c, look.saturation)?.cast()?,
            c.CreateColorBrushWithColor(if flat {
                // Nearly solid already.
                pick(FLAT_TINT)
            } else {
                let (on_dark, on_light) = look.tint;
                pick((tint(on_dark, tinted()), tint(on_light, tinted())))
            })?
            .cast()?,
        ];
        for brush in fills {
            let fill = c.CreateSpriteVisual()?;
            fill.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
            fill.SetBrush(&brush)?;
            glass.Children()?.InsertAtTop(&fill)?;
        }
        // The sheen: white along the top, gone a little way down.
        let (sheen_light, rim_light) = match (flat, dark) {
            (true, true) => (0, FLAT_RIM.0),
            (true, false) => (0, FLAT_RIM.1),
            (false, true) => (60, [220, 70, 20, 185]),
            (false, false) => (76, [245, 95, 25, 220]),
        };
        let sheen = white_gradient(&c, v2(0.0, 1.0), &[(0.0, sheen_light), (1.0, 0)])?;
        let fill = c.CreateSpriteVisual()?;
        fill.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        fill.SetBrush(&sheen)?;
        glass.Children()?.InsertAtTop(&fill)?;

        // A fine edge, lit from the top left.
        let rim_outline = c.CreateRoundedRectangleGeometry()?;
        let rim_shape = c.CreateSpriteShapeWithGeometry(&rim_outline)?;
        if look.rim {
            let stops = [0.0, 0.35, 0.65, 1.0];
            let stops: [_; 4] = std::array::from_fn(|i| (stops[i], rim_light[i]));
            rim_shape.SetStrokeBrush(&white_gradient(&c, v2(1.0, 1.0), &stops)?)?;
        }
        rim_shape.SetStrokeThickness(1.0)?;
        let rim = c.CreateShapeVisual()?;
        rim.Shapes()?.Append(&rim_shape)?;
        // Thickness: wider, fainter lines inside the lit edge.
        let mut bands = Vec::new();
        if look.rim && look.bevel && !flat {
            for (inset, share) in [(2.0, 0.34), (4.0, 0.16), (6.0, 0.07)] {
                let outline = c.CreateRoundedRectangleGeometry()?;
                let shape = c.CreateSpriteShapeWithGeometry(&outline)?;
                let stops = [0.0, 0.35, 0.65, 1.0];
                let stops: [_; 4] =
                    std::array::from_fn(|i| (stops[i], (f32::from(rim_light[i]) * share) as u8));
                shape.SetStrokeBrush(&white_gradient(&c, v2(1.0, 1.0), &stops)?)?;
                shape.SetStrokeThickness(2.0)?;
                rim.Shapes()?.Append(&shape)?;
                bands.push((outline, inset));
            }
        }

        root.Children()?.InsertAtTop(&shadow_host)?;
        root.Children()?.InsertAtTop(&glass)?;
        root.Children()?.InsertAtTop(&rim)?;
        Ok(Self {
            _target: target,
            root,
            shadow_host,
            mask,
            mask_outline,
            mask_surface,
            glass,
            outline,
            rim,
            rim_outline,
            sheen,
            bands,
            dark,
            flat,
        })
    }

    fn fit(&self, bar: Bar) -> windows::core::Result<()> {
        let at = Vector3 {
            x: bar.left,
            y: bar.top,
            z: 0.0,
        };
        let size = v2(bar.width, bar.height);
        let radius = v2(bar.radius, bar.radius);
        self.shadow_host.SetOffset(at)?;
        self.shadow_host.SetSize(size)?;
        self.mask.SetSize(size)?;
        self.mask_outline.SetSize(size)?;
        self.mask_outline.SetCornerRadius(radius)?;
        self.mask_surface.SetSourceSize(size)?;
        self.glass.SetOffset(at)?;
        self.glass.SetSize(size)?;
        self.outline.SetSize(size)?;
        self.outline.SetCornerRadius(radius)?;
        self.rim.SetOffset(at)?;
        self.rim.SetSize(size)?;
        // The line is centred on its path, so the path runs half a pixel inside.
        self.rim_outline.SetOffset(v2(0.5, 0.5))?;
        self.rim_outline
            .SetSize(v2(bar.width - 1.0, bar.height - 1.0))?;
        let radius = (bar.radius - 0.5).max(0.0);
        self.rim_outline.SetCornerRadius(v2(radius, radius))?;
        // The sheen reaches a fifth of the way down, but no further than on a tile.
        let depth = (bar.height * 0.22).min(32.0);
        self.sheen
            .SetEndPoint(v2(0.0, depth / bar.height.max(1.0)))?;
        for (outline, inset) in &self.bands {
            let inset = *inset;
            outline.SetOffset(v2(inset, inset))?;
            outline.SetSize(v2(bar.width - 2.0 * inset, bar.height - 2.0 * inset))?;
            let radius = (bar.radius - inset).max(0.0);
            outline.SetCornerRadius(v2(radius, radius))?;
        }
        Ok(())
    }
}

/// White whose alpha runs through `stops` (how far along, and the alpha there) from a shape's
/// top left to `end`, a point in parts of its size.
fn white_gradient(
    c: &Compositor,
    end: Vector2,
    stops: &[(f32, u8)],
) -> windows::core::Result<CompositionLinearGradientBrush> {
    let brush = c.CreateLinearGradientBrush()?;
    brush.SetStartPoint(v2(0.0, 0.0))?;
    brush.SetEndPoint(end)?;
    brush.SetInterpolationSpace(CompositionColorSpace::RgbLinear)?;
    for &(at, alpha) in stops {
        let stop = c.CreateColorGradientStopWithOffsetAndColor(at, rgba(255, 255, 255, alpha))?;
        brush.ColorStops()?.Append(&stop)?;
    }
    Ok(brush)
}

/// What's behind the window, blurred by Windows, with its colours' saturation times `amount`.
fn saturated_backdrop(
    c: &Compositor,
    amount: f32,
) -> windows::core::Result<CompositionEffectBrush> {
    let effect: IGraphicsEffect = ColourMatrix {
        matrix: saturation_matrix(amount),
    }
    .into();
    let brush = c.CreateEffectFactory(&effect)?.CreateBrush()?;
    brush.SetSourceParameter(&HSTRING::from(BACKDROP), &c.CreateHostBackdropBrush()?)?;
    Ok(brush)
}

const BACKDROP: &str = "Backdrop";

/// Direct2D's premultiplied alpha mode for the colour matrix, as the compositor takes it.
const PREMULTIPLIED: u32 = PREMULTIPLIED_MODE.0 as u32;

/// The colour matrix CSS's `saturate()` uses, as Direct2D lays it out: each row one colour
/// coming in (red, green, blue, alpha, a constant), each column one going out.
fn saturation_matrix(s: f32) -> [f32; 20] {
    let (r, g, b) = (0.213, 0.715, 0.072);
    [
        r + (1.0 - r) * s,
        r - r * s,
        r - r * s,
        0.0,
        g - g * s,
        g + (1.0 - g) * s,
        g - g * s,
        0.0,
        b - b * s,
        b - b * s,
        b + (1.0 - b) * s,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
    ]
}

/// Direct2D's colour matrix effect, described to the compositor, which builds the effects it
/// draws from such descriptions.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct ColourMatrix {
    matrix: [f32; 20],
}

impl IGraphicsEffect_Impl for ColourMatrix_Impl {
    fn Name(&self) -> windows::core::Result<HSTRING> {
        Ok(HSTRING::from("Saturation"))
    }

    fn SetName(&self, _: &HSTRING) -> windows::core::Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for ColourMatrix_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for ColourMatrix_Impl {
    fn GetEffectId(&self) -> windows::core::Result<GUID> {
        Ok(CLSID_D2D1ColorMatrix)
    }

    fn GetNamedPropertyMapping(
        &self,
        _: &PCWSTR,
        _: *mut u32,
        _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> windows::core::Result<()> {
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> windows::core::Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> windows::core::Result<IPropertyValue> {
        let value = match index {
            0 => PropertyValue::CreateSingleArray(&self.matrix)?,
            // Premultiplied, as the backdrop is.
            1 => PropertyValue::CreateUInt32(PREMULTIPLIED)?,
            // Lifted colours stay colours.
            2 => PropertyValue::CreateBoolean(true)?,
            _ => return Err(E_INVALIDARG.into()),
        };
        value.cast()
    }

    fn GetSource(&self, index: u32) -> windows::core::Result<IGraphicsEffectSource> {
        if index == 0 {
            CompositionEffectSourceParameter::Create(&HSTRING::from(BACKDROP))?.cast()
        } else {
            Err(E_INVALIDARG.into())
        }
    }

    fn GetSourceCount(&self) -> windows::core::Result<u32> {
        Ok(1)
    }
}

/// Gives an ordinary window, such as Settings, Windows 11's own acrylic behind everything it
/// draws see-through, in Limani's light or dark; with `on` false, puts it back as it was:
/// solid, with dark edges.
pub fn backdrop(window: HWND, on: bool) {
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea,
    };
    use windows::Win32::UI::Controls::MARGINS;
    let kind = if on {
        DWMSBT_TRANSIENTWINDOW
    } else {
        DWMSBT_NONE
    };
    let reach = if on { -1 } else { 0 };
    let margins = MARGINS {
        cxLeftWidth: reach,
        cxRightWidth: reach,
        cyTopHeight: reach,
        cyBottomHeight: reach,
    };
    let dark = BOOL::from(!on || crate::theme::dark());
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        );
        let _ = DwmExtendFrameIntoClientArea(window, &margins);
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const kind).cast(),
            size_of_val(&kind) as u32,
        );
    }
}

/// Whether Windows' "Transparency effects" is on; on if it can't be read, as by default.
fn transparency_on() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut on = 1u32;
    let mut size = size_of::<u32>() as u32;
    let _ = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut on).cast()),
            Some(&mut size),
        )
    };
    on != 0
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color {
        A: a,
        R: r,
        G: g,
        B: b,
    }
}

unsafe extern "system" fn plain_proc(
    hwnd: HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam)
    }
}
