//! About This PC, as macOS's About This Mac: a small dark window with a picture of a computer,
//! the PC's name and model, then its processor, graphics, memory, startup disk and Windows
//! version, and a More Info… button that opens Windows' own About page. Everything is read
//! locally, from the registry and Windows itself. Esc or clicking elsewhere closes it.

use std::cell::RefCell;
use std::sync::Once;

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Pixmap, PixmapPaint, Point, SpreadMode,
    Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetPhysicallyInstalledSystemMemory,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, HWND_TOPMOST, IDC_ARROW, LoadCursorW, MSG, PostQuitMessage, RegisterClassExW,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, WA_INACTIVE,
    WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

/// Panel width, in points.
const WIDTH: f32 = 300.0;
const MARGIN: f32 = 24.0;
/// The computer picture's height.
const PICTURE: f32 = 96.0;
const BUTTON_HEIGHT: f32 = 28.0;
const BUTTON_WIDTH: f32 = 120.0;

/// What the window tells.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The PC's name, in large type.
    pub name: String,
    /// Its maker and model, when the firmware names them.
    pub model: Option<String>,
    /// Label and value pairs, as "Processor" and "AMD Ryzen 7 7800X3D".
    pub rows: Vec<(&'static str, String)>,
}

struct State {
    hwnd: HWND,
    scale: f32,
    surface: Option<Surface>,
    position: POINT,
    facts: Facts,
    hovered: bool,
    pressed: bool,
    more_info: bool,
    done: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows the window until it's closed, keeping the rest of the app running meanwhile.
pub fn show() {
    if let Some(hwnd) = STATE.with_borrow(|s| s.as_ref().map(|s| s.hwnd)) {
        crate::running::activate(hwnd);
        return;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("LimaniAbout"),
            w!("About This PC"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        )
    }) else {
        return;
    };
    let mut state = State {
        hwnd,
        scale,
        surface: None,
        position: POINT::default(),
        facts: facts(),
        hovered: false,
        pressed: false,
        more_info: false,
        done: false,
    };
    let (width, height) = state.size();
    let margin = state.px(MARGIN);
    state.surface = Surface::new((width + 2 * margin) as u32, (height + 2 * margin) as u32);
    let screen = unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    };
    state.position = POINT {
        x: (screen.left + screen.right) / 2 - width / 2 - margin,
        y: screen.top + (screen.bottom - screen.top) / 6 - margin,
    };
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        crate::running::activate(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    loop {
        if STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done)) {
            break;
        }
        let mut msg = MSG::default();
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let more_info = STATE.with_borrow_mut(|s| s.take().is_some_and(|s| s.more_info));
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    if more_info {
        crate::shell::open(w!("ms-settings:about"));
    }
}

/// Reads what the window tells.
pub fn facts() -> Facts {
    let mut rows = Vec::new();
    let cpu = reg_string(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    );
    if let Some(cpu) = cpu {
        rows.push(("Processor", tidy(&cpu)));
    }
    if let Some(gpu) = graphics() {
        rows.push(("Graphics", gpu));
    }
    let mut kilobytes = 0u64;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kilobytes) }.is_ok() && kilobytes > 0 {
        rows.push(("Memory", format!("{} GB", kilobytes.div_ceil(1024 * 1024))));
    }
    if let Some(disk) = startup_disk() {
        rows.push(("Startup disk", disk));
    }
    rows.push(("Windows", windows_version()));
    Facts {
        name: computer_name(),
        model: model(),
        rows,
    }
}

/// The processor's name without the padding and trademark marks some makers give it.
/// AMD's names end in "8-Core Processor", which the window leaves out as macOS does.
fn tidy(text: &str) -> String {
    let mut words: Vec<&str> = text
        .split_whitespace()
        .map(|w| w.trim_end_matches("(R)").trim_end_matches("(TM)"))
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() > 2
        && words[words.len() - 1].eq_ignore_ascii_case("Processor")
        && words[words.len() - 2].to_lowercase().ends_with("-core")
    {
        words.truncate(words.len() - 2);
    }
    words.join(" ")
}

fn computer_name() -> String {
    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    let ok = unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
            &mut size,
        )
    };
    if ok.is_ok() {
        String::from_utf16_lossy(&buffer[..size as usize])
    } else {
        "This PC".to_owned()
    }
}

/// The maker and model the firmware gives, unless it's a placeholder, as on self-built PCs.
fn model() -> Option<String> {
    let key = r"HARDWARE\DESCRIPTION\System\BIOS";
    let maker = reg_string(HKEY_LOCAL_MACHINE, key, "SystemManufacturer").unwrap_or_default();
    let product = reg_string(HKEY_LOCAL_MACHINE, key, "SystemProductName")?;
    let placeholder = |s: &str| {
        let s = s.to_lowercase();
        s.is_empty()
            || s.contains("to be filled")
            || s.contains("system product name")
            || s.contains("system manufacturer")
            || s.contains("default string")
    };
    if placeholder(&product) {
        return None;
    }
    if placeholder(&maker) || product.to_lowercase().starts_with(&maker.to_lowercase()) {
        Some(product.trim().to_owned())
    } else {
        Some(format!("{} {}", maker.trim(), product.trim()))
    }
}

/// The main graphics card's name.
fn graphics() -> Option<String> {
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let mut names: Vec<String> = Vec::new();
    let mut i = 0;
    while unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut device, 0) }.as_bool() {
        let end = device
            .DeviceString
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(device.DeviceString.len());
        let name = String::from_utf16_lossy(&device.DeviceString[..end]);
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
        i += 1;
    }
    names
        .into_iter()
        .find(|n| !n.contains("Basic") && !n.contains("Virtual"))
}

/// The Windows drive's size and the room left on it, as "1 TB, 412 GB available".
fn startup_disk() -> Option<String> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
    let mut free = 0u64;
    let mut total = 0u64;
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(format!("{drive}\\")),
            None,
            Some(&mut total),
            Some(&mut free),
        )
        .ok()?;
    }
    Some(format!("{drive} {}, {} available", size(total), size(free)))
}

/// A size in bytes as Windows' own pages show it, in decimal units.
fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0).replace(".0 ", " ")
    } else {
        format!("{gb:.0} GB")
    }
}

/// "Windows 11 Pro 25H2 (26100.4061)". The registry still calls Windows 11 "Windows 10" in
/// its product name, so the build number decides.
fn windows_version() -> String {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let product = reg_string(HKEY_LOCAL_MACHINE, key, "ProductName").unwrap_or_default();
    let build = reg_string(HKEY_LOCAL_MACHINE, key, "CurrentBuild").unwrap_or_default();
    let display = reg_string(HKEY_LOCAL_MACHINE, key, "DisplayVersion").unwrap_or_default();
    let ubr = reg_dword(HKEY_LOCAL_MACHINE, key, "UBR");
    let product = if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
        product.replace("Windows 10", "Windows 11")
    } else {
        product
    };
    let build = match ubr {
        Some(ubr) => format!("{build}.{ubr}"),
        None => build,
    };
    format!("{product} {display} ({build})")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let (key, value) = (HSTRING::from(key), HSTRING::from(value));
    let mut size = 0u32;
    unsafe {
        RegGetValueW(
            root,
            &key,
            &value,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let mut data = vec![0u16; (size as usize).div_ceil(2)];
        RegGetValueW(
            root,
            &key,
            &value,
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
        Some(String::from_utf16_lossy(&data[..end]).trim().to_owned())
    }
}

fn reg_dword(root: HKEY, key: &str, value: &str) -> Option<u32> {
    let (key, value) = (HSTRING::from(key), HSTRING::from(value));
    let mut data = 0u32;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            root,
            &key,
            &value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    Some(data)
}

impl State {
    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    fn name_style(&self) -> text::Style {
        text::Style {
            size: 20.0 * self.scale,
            bold: true,
        }
    }

    fn small_style(&self) -> text::Style {
        text::Style {
            size: 11.5 * self.scale,
            bold: false,
        }
    }

    fn line(style: &text::Style) -> i32 {
        (style.size * 1.45).ceil() as i32
    }

    /// The label column's width and the value column's, in pixels.
    fn columns(&self) -> (i32, i32) {
        let label = self.px(96.0);
        (label, self.px(WIDTH - 40.0) - label - self.px(10.0))
    }

    fn value_lines(&self, value: &str) -> Vec<String> {
        crate::alert::wrap(value, &self.small_style(), self.columns().1 as u32)
    }

    /// Where the rows start, from the panel's top.
    fn rows_top(&self) -> i32 {
        let model = if self.facts.model.is_some() {
            Self::line(&self.small_style())
        } else {
            0
        };
        self.px(28.0 + PICTURE + 18.0) + Self::line(&self.name_style()) + model + self.px(16.0)
    }

    /// The button, from the panel's top left: left, top, width, height.
    fn button(&self) -> (i32, i32, i32, i32) {
        let line = Self::line(&self.small_style()) + self.px(4.0);
        let rows: i32 = self
            .facts
            .rows
            .iter()
            .map(|(_, value)| self.value_lines(value).len().max(1) as i32 * line)
            .sum();
        (
            (self.px(WIDTH) - self.px(BUTTON_WIDTH)) / 2,
            self.rows_top() + rows + self.px(16.0),
            self.px(BUTTON_WIDTH),
            self.px(BUTTON_HEIGHT),
        )
    }

    fn size(&self) -> (i32, i32) {
        let (_, top, _, height) = self.button();
        (self.px(WIDTH), top + height + self.px(22.0))
    }

    fn on_button(&self, x: i32, y: i32) -> bool {
        let margin = self.px(MARGIN);
        let (left, top, width, height) = self.button();
        let (x, y) = (x - margin, y - margin);
        x >= left && x < left + width && y >= top && y < top + height
    }

    fn draw(&self) {
        let Some(surface) = &self.surface else { return };
        let (sw, sh) = surface.size();
        if let Some(canvas) = self.paint(sw, sh) {
            surface.present(self.hwnd, &canvas, self.position);
        }
    }

    fn paint(&self, sw: u32, sh: u32) -> Option<Pixmap> {
        let mut canvas = Pixmap::new(sw, sh)?;
        let s = self.scale;
        let m = self.px(MARGIN) as f32;
        let (width, height) = self.size();
        let (width, height) = (width as f32, height as f32);
        let id = Transform::identity();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        for i in 0..10 {
            let grow = (10 - i) as f32 * 2.0 * s;
            if let Some(shape) = rounded_rect(
                m - grow,
                m - grow + 6.0 * s,
                width + 2.0 * grow,
                height + 2.0 * grow,
                14.0 * s + grow,
            ) {
                paint.set_color(Color::from_rgba8(0, 0, 0, 10));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
        }
        let panel = rounded_rect(m + 0.5, m + 0.5, width - 1.0, height - 1.0, 14.0 * s)?;
        paint.set_color(Color::from_rgba8(40, 40, 44, 245));
        canvas.fill_path(&panel, &paint, FillRule::Winding, id, None);
        paint.set_color(Color::from_rgba8(255, 255, 255, 40));
        let hairline = Stroke {
            width: 1.0,
            ..Stroke::default()
        };
        canvas.stroke_path(&panel, &paint, &hairline, id, None);

        draw_computer(&mut canvas, m + width / 2.0, m + 28.0 * s, PICTURE * s);

        let put = |canvas: &mut Pixmap, text: &Pixmap, x: f32, y: f32, opacity: f32| {
            canvas.draw_pixmap(
                x.round() as i32,
                y.round() as i32,
                text.as_ref(),
                &PixmapPaint {
                    opacity,
                    ..PixmapPaint::default()
                },
                id,
                None,
            );
        };
        let inner = self.px(WIDTH - 40.0) as u32;
        let mut y = m + (28.0 + PICTURE + 18.0) * s;
        if let Some((text, used)) = text::render(&self.facts.name, &self.name_style(), inner) {
            put(&mut canvas, &text, m + (width - used as f32) / 2.0, y, 1.0);
        }
        y += Self::line(&self.name_style()) as f32;
        if let Some(model) = &self.facts.model
            && let Some((text, used)) = text::render(model, &self.small_style(), inner)
        {
            put(&mut canvas, &text, m + (width - used as f32) / 2.0, y, 0.6);
        }

        // Label on the left, right-aligned and dimmer; value on the right, wrapping.
        let (label_w, value_w) = self.columns();
        let left = m + 20.0 * s;
        let value_x = left + (label_w + self.px(10.0)) as f32;
        let line = (Self::line(&self.small_style()) + self.px(4.0)) as f32;
        let mut y = m + self.rows_top() as f32;
        for (label, value) in &self.facts.rows {
            if let Some((text, used)) = text::render(label, &self.small_style(), label_w as u32) {
                put(
                    &mut canvas,
                    &text,
                    left + (label_w - used as i32) as f32,
                    y,
                    0.6,
                );
            }
            let lines = self.value_lines(value);
            for (i, part) in lines.iter().enumerate() {
                if let Some((text, _)) = text::render(part, &self.small_style(), value_w as u32) {
                    put(&mut canvas, &text, value_x, y + i as f32 * line, 1.0);
                }
            }
            y += lines.len().max(1) as f32 * line;
        }

        let (bx, by, bw, bh) = self.button();
        let (bx, by) = (m + bx as f32, m + by as f32);
        let alpha = match (self.pressed, self.hovered) {
            (true, _) => 30,
            (_, true) => 64,
            _ => 46,
        };
        if let Some(shape) = rounded_rect(bx, by, bw as f32, bh as f32, 7.0 * s) {
            paint.set_color(Color::from_rgba8(255, 255, 255, alpha));
            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
        }
        let label = text::Style {
            size: 13.0 * s,
            bold: false,
        };
        if let Some((text, used)) = text::render("More Info…", &label, bw as u32) {
            let tx = bx + (bw as f32 - used as f32) / 2.0;
            let ty = by + (bh as f32 - text.height() as f32) / 2.0;
            put(&mut canvas, &text, tx, ty, 1.0);
        }
        Some(canvas)
    }
}

/// A monitor on a stand, its screen a deep blue glow, `size` high with its top centre at
/// `(cx, top)`.
fn draw_computer(canvas: &mut Pixmap, cx: f32, top: f32, size: f32) {
    let id = Transform::identity();
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let (w, h) = (size * 1.45, size * 0.86);
    let left = cx - w / 2.0;
    // The bezel, then the screen inside it.
    if let Some(bezel) = rounded_rect(left, top, w, h, size * 0.06) {
        paint.set_color(Color::from_rgba8(20, 20, 22, 255));
        canvas.fill_path(&bezel, &paint, FillRule::Winding, id, None);
        paint.set_color(Color::from_rgba8(255, 255, 255, 60));
        canvas.stroke_path(
            &bezel,
            &paint,
            &Stroke {
                width: 1.0,
                ..Stroke::default()
            },
            id,
            None,
        );
    }
    let inset = size * 0.04;
    if let Some(screen) = rounded_rect(
        left + inset,
        top + inset,
        w - 2.0 * inset,
        h - 2.0 * inset,
        size * 0.03,
    ) {
        if let Some(shader) = LinearGradient::new(
            Point::from_xy(left, top),
            Point::from_xy(left + w, top + h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(40, 90, 220, 255)),
                GradientStop::new(0.55, Color::from_rgba8(20, 40, 140, 255)),
                GradientStop::new(1.0, Color::from_rgba8(120, 50, 170, 255)),
            ],
            SpreadMode::Pad,
            id,
        ) {
            paint.shader = shader;
            canvas.fill_path(&screen, &paint, FillRule::Winding, id, None);
            paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
        }
    }
    // The neck and foot.
    let neck_w = size * 0.22;
    if let Some(neck) = rounded_rect(cx - neck_w / 2.0, top + h, neck_w, size * 0.1, 0.0) {
        paint.set_color(Color::from_rgba8(150, 150, 156, 255));
        canvas.fill_path(&neck, &paint, FillRule::Winding, id, None);
    }
    let foot_w = size * 0.5;
    if let Some(foot) = rounded_rect(
        cx - foot_w / 2.0,
        top + h + size * 0.1,
        foot_w,
        size * 0.04,
        size * 0.02,
    ) {
        paint.set_color(Color::from_rgba8(180, 180, 186, 255));
        canvas.fill_path(&foot, &paint, FillRule::Winding, id, None);
    }
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

unsafe extern "system" fn about_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || {
        (
            (lparam.0 & 0xFFFF) as i16 as i32,
            ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    match message {
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            with(|s| {
                if key == VK_ESCAPE.0 || key == VK_RETURN.0 {
                    s.done = true;
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                let hovered = s.on_button(x, y);
                if hovered != s.hovered {
                    s.hovered = hovered;
                    s.draw();
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            let on = with(|s| {
                s.pressed = s.on_button(x, y);
                s.draw();
                s.pressed
            });
            if on == Some(true) {
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if std::mem::take(&mut s.pressed) && s.on_button(x, y) {
                    s.more_info = true;
                    s.done = true;
                }
                s.draw();
            });
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            with(|s| {
                if unsafe { GetForegroundWindow() } != s.hwnd {
                    s.done = true;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn register_class() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(about_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniAbout"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_windows_shows_them() {
        assert_eq!(size(512_000_000_000), "512 GB");
        assert_eq!(size(2_000_000_000_000), "2 TB");
        assert_eq!(size(1_500_000_000_000), "1.5 TB");
        assert_eq!(tidy("Intel(R) Core(TM) i7  CPU"), "Intel Core i7 CPU");
        assert_eq!(
            tidy("AMD Ryzen 7 7800X3D 8-Core Processor"),
            "AMD Ryzen 7 7800X3D"
        );
    }

    #[test]
    #[ignore = "writes about.png from this PC's own facts"]
    fn preview_about() {
        let state = State {
            hwnd: HWND::default(),
            scale: 1.0,
            surface: None,
            position: POINT::default(),
            facts: facts(),
            hovered: false,
            pressed: false,
            more_info: false,
            done: false,
        };
        println!("{:?}", state.facts);
        let (width, height) = state.size();
        let margin = state.px(MARGIN);
        let canvas = state
            .paint((width + 2 * margin) as u32, (height + 2 * margin) as u32)
            .unwrap();
        canvas.save_png("about.png").unwrap();
    }
}
