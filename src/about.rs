//! About This PC, as macOS's About This Mac: a small dark window with a picture of a computer,
//! the PC's name and model, then its processor, graphics, memory, startup disk and Windows
//! version, and a More Info… button that opens Windows' own About page. Everything is read
//! locally, from the registry and Windows itself. Esc or clicking elsewhere closes it.

use std::cell::RefCell;

use tiny_skia::{Color, GradientStop, LinearGradient, Paint, Pixmap, Point, SpreadMode, Transform};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetPhysicallyInstalledSystemMemory,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetForegroundWindow, IDC_ARROW, IDC_HAND, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_SETCURSOR, WM_TIMER,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::dialog::{Buttons, Dialog, Look, MARGIN};
use crate::render::Canvas;
use crate::render::rounded_rect;
use crate::text;

/// Panel width, in points.
const WIDTH: f32 = 300.0;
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
    d: Dialog,
    facts: Facts,
    /// The More Info… button, the only one.
    button: Buttons<()>,
    more_info: bool,
    done: bool,
}

const FRAME_TIMER: usize = 1;
const FRAME_MS: u32 = 15;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Shows the window until it's closed, keeping the rest of the app running meanwhile.
pub fn show() {
    if let Some(hwnd) = STATE.with_borrow(|s| s.as_ref().map(|s| s.d.hwnd)) {
        crate::running::activate(hwnd);
        return;
    }
    crate::win::register(crate::win::class(w!("LimaniAbout"), about_proc));
    let Some(d) = Dialog::new(w!("LimaniAbout"), w!("About This PC")) else {
        return;
    };
    let hwnd = d.hwnd;
    let mut state = State::new(d, facts());
    state.d.place(state.size(), 6);
    state.draw();
    STATE.with_borrow_mut(|s| *s = Some(state));
    crate::dialog::show(hwnd);
    crate::win::start_timer(hwnd, FRAME_TIMER, FRAME_MS);
    crate::dialog::run(|| STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.done)));
    let more_info = STATE.with_borrow_mut(|s| s.take().is_some_and(|s| s.more_info));
    crate::dialog::close(hwnd);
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
pub fn windows_version() -> String {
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

pub fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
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
    fn new(d: Dialog, facts: Facts) -> Self {
        Self {
            d,
            facts,
            button: Buttons::default(),
            more_info: false,
            done: false,
        }
    }

    fn px(&self, v: f32) -> i32 {
        self.d.px(v)
    }

    fn name_style(&self) -> text::Style {
        text::Style {
            size: 20.0 * self.d.scale,
            bold: true,
        }
    }

    fn small_style(&self) -> text::Style {
        text::Style {
            size: 11.5 * self.d.scale,
            bold: false,
        }
    }

    /// The label column's width and the value column's, in pixels.
    fn columns(&self) -> (i32, i32) {
        let label = self.px(96.0);
        (label, self.px(WIDTH - 40.0) - label - self.px(10.0))
    }

    fn value_lines(&self, value: &str) -> Vec<String> {
        crate::dialog::wrap(value, &self.small_style(), self.columns().1 as u32)
    }

    /// Where the rows start, from the panel's top.
    fn rows_top(&self) -> i32 {
        let model = if self.facts.model.is_some() {
            crate::dialog::line_height(&self.small_style())
        } else {
            0
        };
        self.px(28.0 + PICTURE + 18.0)
            + crate::dialog::line_height(&self.name_style())
            + model
            + self.px(16.0)
    }

    /// The button, from the panel's top left: left, top, width, height.
    fn button(&self) -> (i32, i32, i32, i32) {
        let line = crate::dialog::line_height(&self.small_style()) + self.px(4.0);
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

    /// The More Info… button, if it's at a point in the window.
    fn button_at(&self, x: i32, y: i32) -> Option<()> {
        let margin = self.px(MARGIN);
        let (left, top, width, height) = self.button();
        let (x, y) = (x - margin, y - margin);
        (x >= left && x < left + width && y >= top && y < top + height).then_some(())
    }

    fn draw(&self) {
        self.d.present(|sw, sh| self.paint(sw, sh));
    }

    fn paint(&self, sw: u32, sh: u32) -> Option<Pixmap> {
        let size = self.size();
        let mut canvas = self.d.panel((sw, sh), size, 14.0)?;
        let s = self.d.scale;
        let m = self.px(MARGIN) as f32;
        let cx = m + size.0 as f32 / 2.0;

        draw_computer(&mut canvas, cx, m + 28.0 * s, PICTURE * s);

        let inner = self.px(WIDTH - 40.0) as u32;
        let mut y = m + (28.0 + PICTURE + 18.0) * s;
        crate::dialog::centred(
            &mut canvas,
            &self.facts.name,
            &self.name_style(),
            inner,
            cx,
            y,
            1.0,
        );
        y += crate::dialog::line_height(&self.name_style()) as f32;
        if let Some(model) = &self.facts.model {
            crate::dialog::centred(&mut canvas, model, &self.small_style(), inner, cx, y, 0.6);
        }

        // Label on the left, right-aligned and dimmer; value on the right, wrapping.
        let (label_w, value_w) = self.columns();
        let left = m + 20.0 * s;
        let value_x = left + (label_w + self.px(10.0)) as f32;
        let line = (crate::dialog::line_height(&self.small_style()) + self.px(4.0)) as f32;
        let mut y = m + self.rows_top() as f32;
        for (label, value) in &self.facts.rows {
            if let Some((text, used)) = text::render(label, &self.small_style(), label_w as u32) {
                crate::render::blit_text(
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
                    crate::render::blit_text(&mut canvas, &text, value_x, y + i as f32 * line, 1.0);
                }
            }
            y += lines.len().max(1) as f32 * line;
        }

        let (bx, by, bw, bh) = self.button();
        let (bx, by) = (m + bx as f32, m + by as f32);
        let look = Look::Grey(self.button.shown(()));
        self.d.button(
            &mut canvas,
            (bx, by, bw as f32, bh as f32),
            "More Info…",
            look,
        );
        Some(canvas)
    }
}

/// A monitor on a stand, its screen a deep blue glow, `size` high with its top centre at
/// `(cx, top)`.
fn draw_computer(canvas: &mut Pixmap, cx: f32, top: f32, size: f32) {
    let id = Transform::identity();
    let mut paint = Paint::default();
    let (w, h) = (size * 1.45, size * 0.86);
    let left = cx - w / 2.0;
    // The bezel, then the screen inside it.
    if let Some(bezel) = rounded_rect(left, top, w, h, size * 0.06) {
        // A picture of a monitor: dark in either look, as macOS draws it.
        paint.set_color(Color::from_rgba8(20, 20, 22, 255));
        canvas.fill_shape(&bezel, &paint);
        crate::render::edge(canvas, &bezel, 60);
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
            canvas.fill_shape(&screen, &paint);
            paint = Paint::default();
        }
    }
    // The neck and foot.
    let neck_w = size * 0.22;
    if let Some(neck) = rounded_rect(cx - neck_w / 2.0, top + h, neck_w, size * 0.1, 0.0) {
        paint.set_color(Color::from_rgba8(150, 150, 156, 255));
        canvas.fill_shape(&neck, &paint);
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
        canvas.fill_shape(&foot, &paint);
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
    let point = || crate::win::point(lparam);
    match message {
        WM_TIMER if wparam.0 == FRAME_TIMER => {
            // The Dock keeps moving: this window's loop runs in place of the main one.
            crate::step_frame();
            LRESULT(0)
        }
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
                if s.button.hover(s.button_at(x, y)) {
                    s.draw();
                }
            });
            LRESULT(0)
        }
        // A hand over what can be clicked, as in the rest of Limani.
        WM_SETCURSOR if crate::win::over_inside(lparam) => {
            let (x, y) = crate::win::cursor_in(hwnd);
            let over = with(|s| s.button_at(x, y).is_some()).unwrap_or(false);
            crate::win::show_pointer(if over { IDC_HAND } else { IDC_ARROW })
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            with(|s| {
                s.button.press(hwnd, s.button_at(x, y));
                s.draw();
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if s.button.release(s.button_at(x, y)).is_some() {
                    s.more_info = true;
                    s.done = true;
                }
                s.draw();
            });
            LRESULT(0)
        }
        WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            with(|s| {
                if unsafe { GetForegroundWindow() } != s.d.hwnd {
                    s.done = true;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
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
        let state = State::new(Dialog::offscreen(), facts());
        println!("{:?}", state.facts);
        let (sw, sh) = state.d.window_size(state.size());
        let canvas = state.paint(sw, sh).unwrap();
        canvas.save_png("about.png").unwrap();
    }
}
