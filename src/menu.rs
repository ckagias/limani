//! Menus drawn the way macOS draws them: a dark, see-through rounded panel with a soft shadow,
//! the item under the pointer marked in blue, check marks on the left and an arrow for
//! submenus. `show` works like Windows' own TrackPopupMenu: it runs until an item is chosen or
//! the menu is dismissed, keeping the rest of the app running meanwhile.

use std::sync::Once;

use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW, MSG, PostQuitMessage,
    RegisterClassExW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow,
    SetTimer, SetWindowPos, TranslateMessage, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::render::rounded_rect;
use crate::surface::Surface;
use crate::text;

#[derive(Default)]
pub struct Menu {
    entries: Vec<Entry>,
}

enum Entry {
    Item(Item),
    Separator,
}

pub struct Item {
    id: usize,
    text: String,
    enabled: bool,
    checked: bool,
    icon: Option<Icon>,
    submenu: Option<Menu>,
}

/// A small line drawing to the left of an item's name, as macOS's menus have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    /// A screen on a stand.
    Computer,
    Gear,
    /// Limani's mark: four rounded squares.
    Limani,
    /// A pulse line, for Task Manager.
    Activity,
    Moon,
    /// A circling arrow.
    Restart,
    Power,
    Lock,
    /// A person in a circle.
    Person,
    /// A clock face, for Recent Items.
    Clock,
    /// A cross in a circle, for Force Quit.
    ForceQuit,
}

impl Item {
    pub fn icon(&mut self, icon: Icon) -> &mut Self {
        self.icon = Some(icon);
        self
    }

    pub fn checked(&mut self, checked: bool) -> &mut Self {
        self.checked = checked;
        self
    }

    pub fn enabled(&mut self, enabled: bool) -> &mut Self {
        self.enabled = enabled;
        self
    }
}

impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Adds an item that gives back `id` when chosen.
    pub fn add(&mut self, id: usize, text: impl Into<String>) -> &mut Item {
        self.push(Item {
            id,
            text: text.into(),
            enabled: true,
            checked: false,
            icon: None,
            submenu: None,
        })
    }

    pub fn separator(&mut self) {
        self.entries.push(Entry::Separator);
    }

    pub fn submenu(&mut self, text: impl Into<String>, menu: Menu) -> &mut Item {
        self.push(Item {
            id: 0,
            text: text.into(),
            enabled: !menu.is_empty(),
            checked: false,
            icon: None,
            submenu: Some(menu),
        })
    }

    fn push(&mut self, item: Item) -> &mut Item {
        self.entries.push(Entry::Item(item));
        match self.entries.last_mut() {
            Some(Entry::Item(item)) => item,
            _ => unreachable!(),
        }
    }

    fn item(&self, row: usize) -> Option<&Item> {
        match self.entries.get(row) {
            Some(Entry::Item(item)) => Some(item),
            _ => None,
        }
    }

    /// Whether the pointer or keys can land on `row`.
    fn selectable(&self, row: usize) -> bool {
        self.item(row).is_some_and(|item| item.enabled)
    }

    /// The next row the keys move to from `from`, going `down` or up, wrapping around.
    fn next_selectable(&self, from: Option<usize>, down: bool) -> Option<usize> {
        let count = self.entries.len();
        let mut row = from;
        for _ in 0..count {
            row = Some(match (row, down) {
                (None, true) => 0,
                (None, false) => count - 1,
                (Some(r), true) => (r + 1) % count,
                (Some(r), false) => (r + count - 1) % count,
            });
            if row.is_some_and(|r| self.selectable(r)) {
                return row;
            }
        }
        None
    }
}

/// Where a menu opens.
pub struct Anchor {
    pub point: POINT,
    pub align: Align,
    /// Which edge of the menu sits on the point.
    pub edge: Edge,
}

pub enum Align {
    /// The menu's left edge is at the point.
    Left,
    /// The menu is centred on the point.
    Centre,
}

pub enum Edge {
    /// The menu hangs below the point.
    Top,
    /// The menu sits above the point.
    Bottom,
}

/// Shows `menu` for `owner` until something is chosen or it's dismissed. Returns the chosen
/// item's id, or 0.
pub fn show(owner: HWND, menu: &Menu, anchor: Anchor) -> usize {
    if menu.is_empty() {
        return 0;
    }
    register_class();
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let Some(first) = Level::open(menu, scale, None) else {
        return 0;
    };
    let mut menus = Menus {
        levels: vec![first],
        scale,
    };
    menus.levels[0].place_at(&anchor);

    let watcher = menus.levels[0].hwnd;
    unsafe {
        let _ = SetForegroundWindow(owner);
        SetCapture(watcher);
        SetTimer(Some(watcher), 1, 100, None);
    }
    // Switching to another app takes the front away from the owner: the menu closes.
    let front = unsafe { GetForegroundWindow() };
    let chosen = menus.run(watcher, front);
    unsafe {
        let _ = KillTimer(Some(watcher), 1);
        if GetCapture() == watcher {
            let _ = ReleaseCapture();
        }
    }
    chosen
}

struct Menus<'a> {
    /// The open menu and its open submenus, outermost first.
    levels: Vec<Level<'a>>,
    scale: f32,
}

impl Menus<'_> {
    fn run(&mut self, watcher: HWND, front: HWND) -> usize {
        loop {
            let mut msg = MSG::default();
            let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if got.0 <= 0 {
                // Leave the quit for the app's own loop.
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
                return 0;
            }
            let pt = msg.pt;
            match msg.message {
                WM_MOUSEMOVE => self.hover(pt),
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    if self.hit(pt).is_none() {
                        return 0;
                    }
                }
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    if let Some((level, Some(row))) = self.hit(pt) {
                        if let Some(id) = self.choose(level, row) {
                            return id;
                        }
                    }
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR => {}
                WM_KEYDOWN | WM_SYSKEYDOWN => match self.key(msg.wParam.0 as u16) {
                    Key::Stay => {}
                    Key::Close => return 0,
                    Key::Chose(id) => return id,
                },
                WM_TIMER if msg.hwnd == watcher => {
                    let lost = unsafe { GetCapture() != watcher || GetForegroundWindow() != front };
                    if lost {
                        return 0;
                    }
                }
                _ => unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }
        }
    }

    /// The menu and row at screen point `pt`, innermost menu first; the row is None over the
    /// menu's margins.
    fn hit(&self, pt: POINT) -> Option<(usize, Option<usize>)> {
        (0..self.levels.len())
            .rev()
            .find_map(|i| self.levels[i].hit(pt).map(|row| (i, row)))
    }

    fn hover(&mut self, pt: POINT) {
        match self.hit(pt) {
            Some((level, row)) => {
                let row = row.filter(|&r| self.levels[level].menu.selectable(r));
                let opened_from = self.levels.get(level + 1).and_then(|l| l.from);
                if row.is_some() && row == opened_from {
                    // Back on the item whose submenu is open: just close anything deeper.
                    self.close_after(level + 1);
                    self.levels[level + 1].set_hovered(None);
                    return;
                }
                if row.is_none() && opened_from.is_some() {
                    // Between items while a submenu is open: leave it be.
                    return;
                }
                self.close_after(level);
                self.levels[level].set_hovered(row);
                if let Some(row) = row {
                    if self.levels[level]
                        .menu
                        .item(row)
                        .is_some_and(|i| i.submenu.is_some())
                    {
                        self.open_submenu(level, row);
                    }
                }
            }
            None => {
                // Off the menus: unmark the innermost one, unless its item has a submenu open.
                if let Some(last) = self.levels.last_mut() {
                    last.set_hovered(None);
                }
            }
        }
    }

    /// Picks `row` of menu `level`: returns its id, or opens its submenu and returns None.
    fn choose(&mut self, level: usize, row: usize) -> Option<usize> {
        let item = self.levels[level].menu.item(row)?;
        if !item.enabled {
            return None;
        }
        if item.submenu.is_some() {
            if self.levels.get(level + 1).and_then(|l| l.from) != Some(row) {
                self.close_after(level);
                self.levels[level].set_hovered(Some(row));
                self.open_submenu(level, row);
            }
            return None;
        }
        Some(item.id)
    }

    fn key(&mut self, key: u16) -> Key {
        let deepest = self.levels.len() - 1;
        let hovered = self.levels[deepest].hovered;
        let menu = self.levels[deepest].menu;
        match key {
            k if k == VK_DOWN.0 || k == VK_UP.0 => {
                let next = menu.next_selectable(hovered, k == VK_DOWN.0);
                self.levels[deepest].set_hovered(next);
            }
            k if k == VK_RIGHT.0 => {
                if let Some(row) = hovered {
                    if menu
                        .item(row)
                        .is_some_and(|i| i.submenu.is_some() && i.enabled)
                    {
                        self.open_submenu(deepest, row);
                        let first = self.levels[deepest + 1].menu.next_selectable(None, true);
                        self.levels[deepest + 1].set_hovered(first);
                    }
                }
            }
            k if k == VK_LEFT.0 => {
                if deepest > 0 {
                    self.close_after(deepest - 1);
                }
            }
            k if k == VK_RETURN.0 || k == VK_SPACE.0 => {
                if let Some(row) = hovered {
                    if menu.item(row).is_some_and(|i| i.submenu.is_some()) {
                        return self.key(VK_RIGHT.0);
                    }
                    if let Some(id) = self.choose(deepest, row) {
                        return Key::Chose(id);
                    }
                }
            }
            k if k == VK_ESCAPE.0 => {
                if deepest == 0 {
                    return Key::Close;
                }
                self.close_after(deepest - 1);
            }
            _ => {}
        }
        Key::Stay
    }

    /// Closes every menu inside menu `level`.
    fn close_after(&mut self, level: usize) {
        self.levels.truncate(level + 1);
    }

    fn open_submenu(&mut self, level: usize, row: usize) {
        let parent = &self.levels[level];
        let Some(menu) = parent.menu.item(row).and_then(|i| i.submenu.as_ref()) else {
            return;
        };
        let Some(mut sub) = Level::open(menu, self.scale, Some(row)) else {
            return;
        };
        // Beside the parent, its first item level with the one it opened from; on the other
        // side if there's no room.
        let row_top = parent.panel.top + parent.rows[row].0;
        let screen = monitor(POINT {
            x: parent.panel.right,
            y: row_top,
        });
        let width = sub.panel_width();
        let gap = (2.0 * self.scale).round() as i32;
        let mut left = parent.panel.right + gap;
        if left + width > screen.right {
            left = parent.panel.left - gap - width;
        }
        let top = row_top - sub.pad();
        sub.place(left, top, &screen);
        self.levels.push(sub);
    }
}

enum Key {
    Stay,
    Close,
    Chose(usize),
}

/// One open menu.
struct Level<'a> {
    menu: &'a Menu,
    hwnd: HWND,
    scale: f32,
    /// Each row's top and height within the panel.
    rows: Vec<(i32, i32)>,
    /// Each item's text, rendered.
    texts: Vec<Option<Pixmap>>,
    /// The panel's size, without the shadow.
    size: (i32, i32),
    /// The panel on screen.
    panel: RECT,
    hovered: Option<usize>,
    /// The parent's row this submenu opened from.
    from: Option<usize>,
    surface: Option<Surface>,
}

impl<'a> Level<'a> {
    fn open(menu: &'a Menu, scale: f32, from: Option<usize>) -> Option<Self> {
        let px = |v: f32| (v * scale).round() as i32;
        let style = text::Style {
            size: 13.0 * scale,
            bold: false,
        };
        let mut rows = Vec::new();
        let mut texts = Vec::new();
        let mut widest = 0;
        let mut y = px(5.0);
        for entry in &menu.entries {
            match entry {
                Entry::Item(item) => {
                    let rendered = text::render(&item.text, &style, px(420.0) as u32);
                    widest = widest.max(rendered.as_ref().map_or(0, |(_, used)| *used as i32));
                    texts.push(rendered.map(|(pixmap, _)| pixmap));
                    rows.push((y, px(22.0)));
                    y += px(22.0);
                }
                Entry::Separator => {
                    texts.push(None);
                    rows.push((y, px(9.0)));
                    y += px(9.0);
                }
            }
        }
        let has_submenu = menu
            .entries
            .iter()
            .any(|e| matches!(e, Entry::Item(i) if i.submenu.is_some()));
        let width =
            (px(5.0) * 2 + px(24.0) + widest + px(16.0) + if has_submenu { px(14.0) } else { 0 })
                .max(px(150.0));
        let height = y + px(5.0);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                w!("LimaniMenu"),
                w!("Limani"),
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
        }
        .ok()?;
        let margin = px(16.0);
        let surface = Surface::new((width + 2 * margin) as u32, (height + 2 * margin) as u32);
        Some(Self {
            menu,
            hwnd,
            scale,
            rows,
            texts,
            size: (width, height),
            panel: RECT::default(),
            hovered: None,
            from,
            surface,
        })
    }

    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    fn pad(&self) -> i32 {
        self.px(5.0)
    }

    fn margin(&self) -> i32 {
        self.px(16.0)
    }

    fn panel_width(&self) -> i32 {
        self.size.0
    }

    fn place_at(&mut self, anchor: &Anchor) {
        let (width, height) = self.size;
        let left = match anchor.align {
            Align::Left => anchor.point.x,
            Align::Centre => anchor.point.x - width / 2,
        };
        let top = match anchor.edge {
            Edge::Top => anchor.point.y,
            Edge::Bottom => anchor.point.y - height,
        };
        let screen = monitor(anchor.point);
        self.place(left, top, &screen);
    }

    /// Puts the panel's corner at `(left, top)`, kept on `screen`, and shows it.
    fn place(&mut self, left: i32, top: i32, screen: &RECT) {
        let (width, height) = self.size;
        let left = left.min(screen.right - width).max(screen.left);
        let top = top.min(screen.bottom - height).max(screen.top);
        self.panel = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        self.draw();
        unsafe {
            // Above every window, even ones that also stay on top (Task Manager).
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    /// The row at screen point `pt`: Some(None) over the panel but not on an item.
    fn hit(&self, pt: POINT) -> Option<Option<usize>> {
        let p = self.panel;
        if pt.x < p.left || pt.x >= p.right || pt.y < p.top || pt.y >= p.bottom {
            return None;
        }
        let y = pt.y - p.top;
        Some(
            self.rows
                .iter()
                .position(|&(top, h)| y >= top && y < top + h),
        )
    }

    fn set_hovered(&mut self, row: Option<usize>) {
        if self.hovered != row {
            self.hovered = row;
            self.draw();
        }
    }

    fn draw(&self) {
        let Some(surface) = &self.surface else { return };
        let (sw, sh) = surface.size();
        let Some(mut canvas) = Pixmap::new(sw, sh) else {
            return;
        };
        let s = self.scale;
        let m = self.margin() as f32;
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let id = Transform::identity();

        // A soft shadow, a little below the panel.
        for i in 0..8 {
            let grow = (8 - i) as f32 * 1.5 * s;
            if let Some(shape) = rounded_rect(
                m - grow,
                m - grow + 4.0 * s,
                width + 2.0 * grow,
                height + 2.0 * grow,
                10.0 * s + grow,
            ) {
                paint.set_color(Color::from_rgba8(0, 0, 0, 9));
                canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
            }
        }
        let Some(panel) = rounded_rect(m + 0.5, m + 0.5, width - 1.0, height - 1.0, 10.0 * s)
        else {
            return;
        };
        paint.set_color(Color::from_rgba8(34, 34, 38, 236));
        canvas.fill_path(&panel, &paint, FillRule::Winding, id, None);
        paint.set_color(Color::from_rgba8(255, 255, 255, 44));
        canvas.stroke_path(
            &panel,
            &paint,
            &Stroke {
                width: 1.0,
                ..Stroke::default()
            },
            id,
            None,
        );

        let pad = self.pad() as f32;
        let line = |canvas: &mut Pixmap, points: &[(f32, f32)], width: f32| {
            let mut path = PathBuilder::new();
            path.move_to(points[0].0, points[0].1);
            for &(x, y) in &points[1..] {
                path.line_to(x, y);
            }
            let Some(path) = path.finish() else { return };
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(Color::WHITE);
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        };
        for (row, entry) in self.menu.entries.iter().enumerate() {
            let (top, h) = self.rows[row];
            let top = m + top as f32;
            let h = h as f32;
            let mid = top + h / 2.0;
            match entry {
                Entry::Separator => {
                    if let Some(rule) = tiny_skia::Rect::from_xywh(
                        m + pad + 5.0 * s,
                        (mid - 0.5).round(),
                        width - 2.0 * pad - 10.0 * s,
                        1.0,
                    ) {
                        paint.set_color(Color::from_rgba8(255, 255, 255, 40));
                        canvas.fill_rect(rule, &paint, id, None);
                    }
                }
                Entry::Item(item) => {
                    let lit = self.hovered == Some(row) && item.enabled;
                    if lit {
                        if let Some(shape) =
                            rounded_rect(m + pad, top, width - 2.0 * pad, h, 5.0 * s)
                        {
                            paint.set_color(Color::from_rgba8(10, 98, 230, 255));
                            canvas.fill_path(&shape, &paint, FillRule::Winding, id, None);
                        }
                    }
                    let opacity = if item.enabled { 1.0 } else { 0.32 };
                    let x = m + pad;
                    if item.checked {
                        line(
                            &mut canvas,
                            &[
                                (x + 8.0 * s, mid),
                                (x + 11.0 * s, mid + 3.5 * s),
                                (x + 16.5 * s, mid - 4.0 * s),
                            ],
                            1.7 * s,
                        );
                    }
                    if let Some(icon) = item.icon
                        && let Some(picture) = icon_picture(icon, s)
                    {
                        let half = picture.width() as f32 / 2.0;
                        canvas.draw_pixmap(
                            (x + 12.0 * s - half).round() as i32,
                            (mid - half).round() as i32,
                            picture.as_ref(),
                            &PixmapPaint {
                                opacity: opacity * 0.92,
                                ..PixmapPaint::default()
                            },
                            id,
                            None,
                        );
                    }
                    if let Some(glyphs) = &self.texts[row] {
                        canvas.draw_pixmap(
                            (x + 24.0 * s) as i32,
                            (mid - glyphs.height() as f32 / 2.0).round() as i32,
                            glyphs.as_ref(),
                            &PixmapPaint {
                                opacity,
                                ..PixmapPaint::default()
                            },
                            id,
                            None,
                        );
                    }
                    if item.submenu.is_some() {
                        let right = m + width - pad - 9.0 * s;
                        line(
                            &mut canvas,
                            &[
                                (right - 3.5 * s, mid - 4.5 * s),
                                (right + 0.5 * s, mid),
                                (right - 3.5 * s, mid + 4.5 * s),
                            ],
                            1.6 * s,
                        );
                    }
                }
            }
        }
        let margin = self.margin();
        surface.present(
            self.hwnd,
            &canvas,
            POINT {
                x: self.panel.left - margin,
                y: self.panel.top - margin,
            },
        );
    }
}

impl Drop for Level<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// `icon` drawn in white on a small clear square, `s` being the display scale.
fn icon_picture(icon: Icon, s: f32) -> Option<Pixmap> {
    let size = (18.0 * s).ceil() as u32;
    let mut canvas = Pixmap::new(size, size)?;
    let (cx, cy) = (size as f32 / 2.0, size as f32 / 2.0);
    let white = {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(Color::WHITE);
        paint
    };
    let id = Transform::identity();
    let pen = |width: f32| Stroke {
        width: width * s,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    // An arc around the centre, `from` and `to` in degrees counter-clockwise from the right.
    let arc = |path: &mut PathBuilder, x: f32, y: f32, r: f32, from: f32, to: f32| {
        let steps = 24;
        for i in 0..=steps {
            let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
            let (px, py) = (x + r * a.cos(), y - r * a.sin());
            if i == 0 {
                path.move_to(px, py);
            } else {
                path.line_to(px, py);
            }
        }
    };
    let mut stroke = PathBuilder::new();
    let mut fill = PathBuilder::new();
    let mut width = 1.4;
    match icon {
        Icon::Computer => {
            if let Some(screen) =
                rounded_rect(cx - 6.0 * s, cy - 5.5 * s, 12.0 * s, 8.5 * s, 1.8 * s)
            {
                stroke.push_path(&screen);
            }
            stroke.move_to(cx - 3.0 * s, cy + 5.5 * s);
            stroke.line_to(cx + 3.0 * s, cy + 5.5 * s);
        }
        Icon::Gear => {
            // Eight square teeth around a ring with a hole.
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                let (dx, dy) = (a.cos(), a.sin());
                let (nx, ny) = (-dy, dx);
                let (inner, outer, half) = (3.5 * s, 6.6 * s, 1.35 * s);
                fill.move_to(cx + dx * inner + nx * half, cy + dy * inner + ny * half);
                fill.line_to(cx + dx * outer + nx * half, cy + dy * outer + ny * half);
                fill.line_to(cx + dx * outer - nx * half, cy + dy * outer - ny * half);
                fill.line_to(cx + dx * inner - nx * half, cy + dy * inner - ny * half);
                fill.close();
            }
            arc(&mut stroke, cx, cy, 3.6 * s, 0.0, 360.0);
            width = 2.6;
        }
        Icon::Limani => {
            let gap = 1.6 * s;
            let cell = (12.0 * s - gap) / 2.0;
            for (col, row) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                if let Some(square) = rounded_rect(
                    cx - 6.0 * s + col * (cell + gap),
                    cy - 6.0 * s + row * (cell + gap),
                    cell,
                    cell,
                    cell * 0.3,
                ) {
                    fill.push_path(&square);
                }
            }
        }
        Icon::Activity => {
            let points = [
                (-6.5, 0.0),
                (-3.5, 0.0),
                (-1.5, -5.0),
                (1.5, 5.0),
                (3.5, 0.0),
                (6.5, 0.0),
            ];
            stroke.move_to(cx + points[0].0 * s, cy + points[0].1 * s);
            for (x, y) in &points[1..] {
                stroke.line_to(cx + x * s, cy + y * s);
            }
        }
        Icon::Moon => {
            if let Some(disc) = PathBuilder::from_circle(cx - 0.5 * s, cy + 0.5 * s, 6.0 * s) {
                canvas.fill_path(&disc, &white, FillRule::Winding, id, None);
            }
            // Bite a smaller disc out of it.
            if let Some(bite) = PathBuilder::from_circle(cx + 3.0 * s, cy - 2.5 * s, 5.0 * s) {
                let clear = Paint {
                    anti_alias: true,
                    blend_mode: tiny_skia::BlendMode::Clear,
                    ..Paint::default()
                };
                canvas.fill_path(&bite, &clear, FillRule::Winding, id, None);
            }
        }
        Icon::Restart => {
            // Round the long way from the top, ending in an arrowhead pointing on.
            let (r, from, to) = (5.2 * s, 95.0f32, 395.0f32);
            arc(&mut stroke, cx, cy + 0.5 * s, r, from, to);
            let a = to.to_radians();
            let (ex, ey) = (cx + r * a.cos(), cy + 0.5 * s - r * a.sin());
            // Which way the arc runs at its end, and across it.
            let (tx, ty) = (-a.sin(), -a.cos());
            let (nx, ny) = (-ty, tx);
            fill.move_to(ex + 2.6 * s * tx, ey + 2.6 * s * ty);
            fill.line_to(
                ex - 1.2 * s * tx + 3.0 * s * nx,
                ey - 1.2 * s * ty + 3.0 * s * ny,
            );
            fill.line_to(
                ex - 1.2 * s * tx - 3.0 * s * nx,
                ey - 1.2 * s * ty - 3.0 * s * ny,
            );
            fill.close();
        }
        Icon::Power => {
            arc(&mut stroke, cx, cy + 0.5 * s, 5.5 * s, 125.0, 415.0);
            stroke.move_to(cx, cy - 6.5 * s);
            stroke.line_to(cx, cy - 0.5 * s);
            width = 1.5;
        }
        Icon::Lock => {
            if let Some(body) = rounded_rect(cx - 5.0 * s, cy - 1.0 * s, 10.0 * s, 7.5 * s, 1.6 * s)
            {
                fill.push_path(&body);
            }
            stroke.move_to(cx - 3.2 * s, cy - 1.0 * s);
            stroke.line_to(cx - 3.2 * s, cy - 3.0 * s);
            arc(&mut stroke, cx, cy - 3.0 * s, 3.2 * s, 180.0, 0.0);
            stroke.line_to(cx + 3.2 * s, cy - 1.0 * s);
        }
        Icon::Person => {
            arc(&mut stroke, cx, cy, 6.5 * s, 0.0, 360.0);
            if let Some(head) = PathBuilder::from_circle(cx, cy - 1.8 * s, 2.3 * s) {
                fill.push_path(&head);
            }
            arc(&mut stroke, cx, cy + 6.2 * s, 4.0 * s, 35.0, 145.0);
            width = 1.2;
        }
        Icon::Clock => {
            arc(&mut stroke, cx, cy, 6.3 * s, 0.0, 360.0);
            stroke.move_to(cx, cy - 3.8 * s);
            stroke.line_to(cx, cy);
            stroke.line_to(cx + 2.8 * s, cy + 1.6 * s);
            width = 1.3;
        }
        Icon::ForceQuit => {
            arc(&mut stroke, cx, cy, 6.3 * s, 0.0, 360.0);
            let r = 2.6 * s;
            stroke.move_to(cx - r, cy - r);
            stroke.line_to(cx + r, cy + r);
            stroke.move_to(cx + r, cy - r);
            stroke.line_to(cx - r, cy + r);
            width = 1.3;
        }
    }
    if let Some(path) = fill.finish() {
        canvas.fill_path(&path, &white, FillRule::Winding, id, None);
    }
    if let Some(path) = stroke.finish() {
        canvas.stroke_path(&path, &white, &pen(width), id, None);
    }
    Some(canvas)
}

/// The screen holding `point`.
fn monitor(point: POINT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcMonitor
}

/// The menus handle their input in `show`'s loop; their windows do nothing themselves.
unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn register_class() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(menu_proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("LimaniMenu"),
            ..Default::default()
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Menu {
        let mut menu = Menu::new();
        menu.add(1, "One");
        menu.separator();
        menu.add(2, "Off").enabled(false);
        menu.add(3, "Three");
        menu
    }

    #[test]
    fn keys_skip_separators_and_greyed_items_and_wrap() {
        let menu = sample();
        assert_eq!(menu.next_selectable(None, true), Some(0));
        assert_eq!(menu.next_selectable(Some(0), true), Some(3));
        assert_eq!(menu.next_selectable(Some(3), true), Some(0));
        assert_eq!(menu.next_selectable(None, false), Some(3));
        assert_eq!(menu.next_selectable(Some(0), false), Some(3));
    }

    #[test]
    fn nothing_to_land_on_in_a_menu_of_greyed_items() {
        let mut menu = Menu::new();
        menu.add(1, "Off").enabled(false);
        menu.separator();
        assert_eq!(menu.next_selectable(None, true), None);
    }

    /// Draws every icon large on a dark backdrop, for a look.
    #[test]
    #[ignore = "writes menu-icons.png"]
    fn preview_icons() {
        let icons = [
            Icon::Computer,
            Icon::Gear,
            Icon::Limani,
            Icon::Activity,
            Icon::Moon,
            Icon::Restart,
            Icon::Power,
            Icon::Lock,
            Icon::Person,
        ];
        let scale = 4.0;
        let cell = (18.0 * scale) as u32 + 8;
        let mut sheet = Pixmap::new(cell * icons.len() as u32, cell).unwrap();
        sheet.fill(Color::from_rgba8(34, 34, 38, 255));
        for (i, icon) in icons.into_iter().enumerate() {
            let picture = icon_picture(icon, scale).unwrap();
            sheet.draw_pixmap(
                (i as u32 * cell + 4) as i32,
                4,
                picture.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        sheet.save_png("menu-icons.png").unwrap();
    }

    #[test]
    fn an_empty_submenu_is_greyed() {
        let mut menu = Menu::new();
        menu.submenu("Nothing", Menu::new());
        assert!(!menu.selectable(0));
    }
}
