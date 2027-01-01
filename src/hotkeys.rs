//! Keyboard shortcuts the dock takes over from Windows: Win+1…9 and Win+0 open the dock's
//! first ten apps (Win+Shift+number a new window of one), as the taskbar's do for its buttons,
//! Win+S opens Spotlight instead of Windows Search, and a tap of the Windows key alone opens
//! Apps (or Spotlight) instead of the Start menu (Ctrl+Esc still opens Start). Win+Shift+D
//! opens Limani Settings. With the app
//! switcher on, Alt+Tab opens Limani's switcher instead of Windows'. While a full-screen app
//! (a game or video) is in front, every key but Force Quit's (Ctrl+Alt+Esc) stays Windows' own. A low-level keyboard hook
//! catches the keys before Windows does, on a thread of its own; the hook only notes them and
//! posts a message, so typing never waits on the dock.
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::settings::{Chord, WinTap};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_D, VK_DOWN, VK_ESCAPE, VK_H, VK_LEFT, VK_LMENU, VK_LWIN, VK_MENU,
    VK_Q, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_S, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, MSG, PostMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

/// A key no keyboard has. Pressed while Win is down, it makes Windows treat Win as part of a
/// shortcut, so letting Win go doesn't open the Start menu.
const MASK_KEY: u16 = 0xE8;

/// Where the hook's shortcuts go.
#[derive(Clone, Copy)]
pub struct Target {
    pub hwnd: HWND,
    /// Win+number: wParam is the app's place in the dock (0 for Win+1), lParam 1 if Shift was
    /// held.
    pub dock: u32,
    /// Win+S, or the Windows key alone when it opens Spotlight.
    pub spotlight: u32,
    /// The Windows key alone, when it opens Apps.
    pub apps: u32,
    /// The app switcher: wParam is `OPEN_SWITCHER` (lParam 1 to start from the end, for
    /// Alt+Shift+Tab) or a `switcher::Command` code.
    pub switcher: u32,
    /// A key that may have switched the keyboard language (Alt+Shift, Ctrl+Shift, Win+Space)
    /// was let go: the menu bar looks at the language again.
    pub language: u32,
    /// One of the macOS shortcuts below: wParam is a `Shortcut` code.
    pub shortcut: u32,
}

/// Shortcuts that do what their macOS counterparts do, Alt standing in for Cmd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Alt+` (Cmd+`): the app in front's next window.
    NextWindow,
    /// Alt+Shift+`: its previous window.
    PreviousWindow,
    /// Ctrl+Alt+Esc (Cmd+Option+Esc): the Force Quit window.
    ForceQuit,
    /// Win+H (Cmd+H): hide the app in front.
    Hide,
    /// Win+Alt+H (Cmd+Option+H): hide every other app.
    HideOthers,
    /// Win+Shift+3 (Cmd+Shift+3): a screenshot of the screen. With Ctrl, lParam is 1: to the
    /// clipboard, for these three.
    ScreenshotScreen,
    /// Win+Shift+4: a screenshot of a part, or of a window after Space.
    ScreenshotArea,
    /// Win+Shift+5: the screenshot toolbar.
    ScreenshotToolbar,
    /// Space in File Explorer's file list: Quick Look opens or closes. Esc closes it too.
    QuickLook,
    /// Win+Shift+D: Limani Settings.
    Settings,
}

impl Shortcut {
    const ALL: [Shortcut; 10] = [
        Shortcut::NextWindow,
        Shortcut::PreviousWindow,
        Shortcut::ForceQuit,
        Shortcut::Hide,
        Shortcut::HideOthers,
        Shortcut::ScreenshotScreen,
        Shortcut::ScreenshotArea,
        Shortcut::ScreenshotToolbar,
        Shortcut::QuickLook,
        Shortcut::Settings,
    ];

    pub fn code(self) -> usize {
        self as usize
    }

    pub fn from_code(code: usize) -> Option<Self> {
        Self::ALL.get(code).copied()
    }
}

/// Which of the shortcuts are on, and what a tap of the Windows key opens.
#[derive(Clone, Copy, Default)]
pub struct Shortcuts {
    /// Win+1...9 and Win+0 open the dock's apps.
    pub numbers: bool,
    /// Win+S opens Spotlight (or, off, Windows Search).
    pub win_s: bool,
    /// Alt+Tab opens Limani's app switcher (or, off, Windows' own).
    pub app_switcher: bool,
    pub win_tap: WinTap,
    pub cycle_windows: bool,
    pub force_quit: bool,
    pub hide: bool,
    pub screenshots: bool,
    pub quick_look: bool,
    /// Win+Shift+D opens Limani Settings.
    pub settings: bool,
    /// An extra shortcut that opens Spotlight.
    pub custom: Option<Chord>,
}

/// wParam of the switcher message that opens it.
pub const OPEN_SWITCHER: usize = 100;

/// What the dock tells the hook, which runs on a thread of its own. Quick Look is showing, when
/// Esc closes it.
static QUICK_LOOK_OPEN: AtomicBool = AtomicBool::new(false);
/// A full-screen app is in front: Alt+Tab is left to Windows.
static FULLSCREEN_FRONT: AtomicBool = AtomicBool::new(false);
static SHORTCUTS: Mutex<Shortcuts> = Mutex::new(Shortcuts {
    numbers: true,
    win_s: true,
    app_switcher: false,
    win_tap: WinTap::Apps,
    cycle_windows: false,
    force_quit: false,
    hide: false,
    screenshots: false,
    quick_look: false,
    settings: false,
    custom: None,
});
/// The Settings window is waiting for a new shortcut to be pressed, so the one set doesn't
/// open Spotlight meanwhile.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// The key a new shortcut was just recorded with, while it is still held: its auto-repeats
/// aren't the shortcut (0 for none).
static RECORDED_KEY: AtomicU32 = AtomicU32::new(0);

/// Which shortcuts are on, as last set.
fn shortcuts() -> Shortcuts {
    *SHORTCUTS.lock().unwrap_or_else(|e| e.into_inner())
}

// Only the hook's own thread reads these.
thread_local! {
    static TARGET: Cell<Option<Target>> = const { Cell::new(None) };
    /// A tap of the Windows key opens Spotlight rather than Start.
    /// Another key was pressed while Win was held, so letting go of it isn't a tap.
    static WIN_USED: Cell<bool> = const { Cell::new(false) };
    /// The hook let go of the Windows key itself, after a tap: that release passes.
    static RELEASING: Cell<bool> = const { Cell::new(false) };
    /// Win+S was pressed: Spotlight opens when Win is let go, as Windows takes the front back
    /// from anything that opens while Win is down.
    static SPOTLIGHT_PENDING: Cell<bool> = const { Cell::new(false) };
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    /// A Windows key is held.
    static WIN_DOWN: Cell<bool> = const { Cell::new(false) };
    /// The number key being held as part of a shortcut, so its repeats and release are
    /// swallowed too.
    static HELD: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    /// The switcher is open: the keys held for it are the switcher's until Alt goes up.
    static SWITCHING: Cell<bool> = const { Cell::new(false) };
    /// This press of Alt+Tab went to Windows (a full-screen app was in front): every Tab until
    /// Alt goes up is Windows' too, even once the app has gone behind Windows' own switcher.
    static PASSING: Cell<bool> = const { Cell::new(false) };
    /// The keys whose press the switcher swallowed, one bit each: only their releases are
    /// swallowed too, so a key held from before (W in a game) still gets let go.
    static SWALLOWED: Cell<[u64; 4]> = const { Cell::new([0; 4]) };
}

/// `Target` for the hook's thread: its window is only a handle, which any thread may post to.
struct ForHook(Target);

// SAFETY: a window handle is a number; PostMessageW takes it from any thread.
unsafe impl Send for ForHook {}

impl ForHook {
    // A method, so that a closure takes the whole of it and not only the handle inside.
    fn target(self) -> Target {
        self.0
    }
}

/// Starts watching the keyboard, posting each shortcut to `target`. The hook lives on a thread
/// of its own, so that nothing the dock is busy with can make a key wait: Windows takes away a
/// keyboard hook that takes too long to answer, and the shortcuts would stop until a restart.
pub fn install(target: Target) -> bool {
    let target = ForHook(target);
    let (ready, started) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        TARGET.set(Some(target.target()));
        let instance = unsafe { GetModuleHandleW(None) }.ok();
        let hook = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), instance.map(Into::into), 0)
        };
        let Ok(hook) = hook else {
            let _ = ready.send(false);
            return;
        };
        HOOK.set(Some(hook));
        let _ = ready.send(true);
        // The hook is only called while its thread takes messages.
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {}
        unsafe {
            let _ = UnhookWindowsHookEx(hook);
        }
    });
    started.recv().unwrap_or(false)
}

/// Which of the macOS shortcuts are on.
pub fn set_shortcuts(on: Shortcuts) {
    *SHORTCUTS.lock().unwrap_or_else(|e| e.into_inner()) = on;
}

/// Whether Quick Look is showing, when Esc closes it.
pub fn set_quick_look_open(open: bool) {
    QUICK_LOOK_OPEN.store(open, Ordering::Relaxed);
}

/// Whether the Settings window is recording a new shortcut.
pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

/// A shortcut was just recorded with `vk`, which is still down: it doesn't open Spotlight
/// until it has been let go and pressed again.
pub fn recorded(vk: u16) {
    RECORDED_KEY.store(vk as u32, Ordering::Relaxed);
}

/// Whether `chord` is what a press of `vk` with `held` modifiers (`Chord::CTRL` and the like)
/// makes: the modifiers must be exactly those, so Ctrl+Shift+K doesn't take Ctrl+Alt+Shift+K.
fn chord_pressed(chord: Chord, vk: u32, held: u8) -> bool {
    chord.key as u32 == vk && chord.mods == held
}

/// The modifiers held now, as `Chord` counts them; none if Win is held too.
fn modifiers_held() -> Option<u8> {
    if WIN_DOWN.get() && (held(VK_LWIN) || held(VK_RWIN)) {
        return None;
    }
    let mut mods = 0;
    for (key, bit) in [
        (VK_CONTROL, Chord::CTRL),
        (VK_MENU, Chord::ALT),
        (VK_SHIFT, Chord::SHIFT),
    ] {
        if held(key) {
            mods |= bit;
        }
    }
    Some(mods)
}

/// Whether a full-screen app is in front, where Alt+Tab is always Windows' own.
pub fn set_fullscreen_front(on: bool) {
    FULLSCREEN_FRONT.store(on, Ordering::Relaxed);
}

/// The dock place a number key stands for: 1 is the first app, 0 the tenth.
fn place(vk: u32) -> Option<usize> {
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as usize),
        0x30 => Some(9),
        _ => None,
    }
}

fn held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) as u16 & 0x8000 != 0 }
}

/// Taps the mask key, so Windows treats the held Win key as used; with `release`, then lets
/// go of the Windows key `release` names, and with `escape`, taps Esc after that.
fn mask_win_then(release: Option<u32>, escape: bool) {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(MASK_KEY),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let mut inputs = vec![key(Default::default()), key(KEYEVENTF_KEYUP)];
    if let Some(win) = release {
        RELEASING.set(true);
        let mut up = key(KEYEVENTF_KEYUP);
        up.Anonymous.ki.wVk = VIRTUAL_KEY(win as u16);
        inputs.push(up);
    }
    if escape {
        for flags in [Default::default(), KEYEVENTF_KEYUP] {
            let mut esc = key(flags);
            esc.Anonymous.ki.wVk = VK_ESCAPE;
            inputs.push(esc);
        }
    }
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

fn mask_win() {
    mask_win_then(None, false);
}

/// Whether Alt is held down.
pub fn alt_held() -> bool {
    held(VK_MENU)
}

/// Taps the mask key while Alt is held for a click, so letting go of Alt doesn't open the
/// menu bar of the app in front, as a lone tap of Alt would.
pub fn mask_alt() {
    mask_win();
}

fn post(message: fn(&Target) -> u32, wparam: usize, lparam: isize) {
    if let Some(target) = TARGET.get() {
        unsafe {
            let _ = PostMessageW(
                Some(target.hwnd),
                message(&target),
                WPARAM(wparam),
                LPARAM(lparam),
            );
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let next = || unsafe { CallNextHookEx(HOOK.get(), code, wparam, lparam) };
    if code < 0 {
        return next();
    }
    let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let vk = info.vkCode;
    let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    if vk == MASK_KEY as u32 {
        return next();
    }
    if !down && matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x20) {
        post(|t| t.language, 0, 0);
    }
    if let Some(handled) = switcher_key(vk, down) {
        return if handled { LRESULT(1) } else { next() };
    }
    if vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32 {
        if down {
            // A release can go unseen, on the lock screen after Win+L: a key that isn't
            // held yet is a new press, not a repeat. (A first press isn't counted as held
            // until the hook has let it by.)
            if !WIN_DOWN.get() || !(held(VK_LWIN) || held(VK_RWIN)) {
                WIN_USED.set(false);
            }
            WIN_DOWN.set(true);
            return next();
        }
        WIN_DOWN.set(false);
        if RELEASING.replace(false) {
            return next();
        }
        // A tap of Win alone, or the end of Win+S: this release would open Start (or, after
        // Win+S, take the front back from Spotlight). Hold it back, and let Win go after the
        // mask key instead, so Windows sees a finished shortcut, then open Spotlight.
        let tap = !WIN_USED.get() && shortcuts().win_tap != WinTap::Start;
        let win_s = SPOTLIGHT_PENDING.replace(false);
        // Over a full-screen game a tap is Windows' own, as every other key is.
        if win_s || (tap && !fullscreen_front()) {
            // Start or Search (opened with Ctrl+Esc, say) would stay above Spotlight or Apps
            // and keep the keyboard: Esc closes it first, and they wait for it to go.
            let flyout = crate::running::is_start_or_search(unsafe { GetForegroundWindow() });
            mask_win_then(Some(vk), flyout);
            if win_s || shortcuts().win_tap == WinTap::Spotlight {
                post(|t| t.spotlight, flyout as usize, 0);
            } else {
                post(|t| t.apps, flyout as usize, 0);
            }
            return LRESULT(1);
        }
        return next();
    }
    if down && WIN_DOWN.get() {
        WIN_USED.set(true);
    }
    match key_used(HELD.get(), vk, down, info.time) {
        // A repeat or the release of a number already used for a shortcut.
        KeyUsed::Repeat => {
            HELD.set(Some((vk, info.time)));
            return LRESULT(1);
        }
        KeyUsed::Release => {
            HELD.set(None);
            return LRESULT(1);
        }
        // Its release went unseen (behind Ctrl+Alt+Del, say): this is a new press.
        KeyUsed::Stale => HELD.set(None),
        KeyUsed::Not => {}
    }
    if !down && vk == RECORDED_KEY.load(Ordering::Relaxed) {
        RECORDED_KEY.store(0, Ordering::Relaxed);
    }
    // The recorded shortcut for Spotlight: a game in front keeps every key to itself.
    if down
        && vk != RECORDED_KEY.load(Ordering::Relaxed)
        && let Some(chord) = shortcuts().custom
        && chord.key as u32 == vk
        && !RECORDING.load(Ordering::Relaxed)
        && modifiers_held().is_some_and(|mods| chord_pressed(chord, vk, mods))
        && !fullscreen_front()
    {
        // Its repeats and release are swallowed, and the mask key keeps a held Alt from
        // opening the app's menu when let go.
        HELD.set(Some((vk, info.time)));
        mask_win();
        post(|t| t.spotlight, 0, 0);
        return LRESULT(1);
    }
    if down && let Some(shortcut) = shortcut_key(vk, info.scanCode) {
        // Its repeats and release are swallowed too; the mask key keeps the held Alt or Win
        // from opening the app's menu or Start when let go.
        HELD.set(Some((vk, info.time)));
        if shortcut != Shortcut::QuickLook {
            mask_win();
        }
        post(|t| t.shortcut, shortcut.code(), held(VK_CONTROL) as isize);
        return LRESULT(1);
    }
    let spotlight = vk == VK_S.0 as u32 && shortcuts().win_s;
    let place = place(vk).filter(|_| shortcuts().numbers);
    if !spotlight && place.is_none() {
        return next();
    }
    // Win with Ctrl or Alt and a number are other shortcuts of Windows', as is Win+Shift+S
    // (a screenshot): leave them be. Windows is asked too, in case a release went unseen (as
    // behind Ctrl+Alt+Del), so keys are never swallowed while typing.
    let win = WIN_DOWN.get() && (held(VK_LWIN) || held(VK_RWIN));
    let shift = held(VK_SHIFT);
    if !down || !win || held(VK_CONTROL) || held(VK_MENU) || (spotlight && shift) {
        return next();
    }
    // A full-screen app in front (a game) keeps Win+S and Win+number to Windows.
    if fullscreen_front() {
        return next();
    }
    HELD.set(Some((vk, info.time)));
    mask_win();
    match place {
        Some(place) => post(|t| t.dock, place, shift as isize),
        None => SPOTLIGHT_PENDING.set(true),
    }
    LRESULT(1)
}

/// How long a key used for a shortcut may go without a repeat before a press of it is taken
/// for a new one: a held key repeats at least every half second after the first delay, which
/// is a second at the longest.
const REPEAT_GAP_MS: u32 = 1500;

/// What a press or release of `vk` is, with `used` the key the last shortcut took and when
/// (Windows' clock, in milliseconds) it was last heard of. Windows can't be asked whether the
/// key is still down: the hook swallowed it, so Windows never saw it go down.
#[derive(Debug, PartialEq)]
enum KeyUsed {
    /// Not that key.
    Not,
    /// The key's repeat, while it's still held.
    Repeat,
    Release,
    /// A press of that key long after its last repeat: it was let go, and the release that
    /// should have come never did.
    Stale,
}

fn key_used(used: Option<(u32, u32)>, vk: u32, down: bool, time: u32) -> KeyUsed {
    match used {
        Some((key, _)) if key != vk => KeyUsed::Not,
        None => KeyUsed::Not,
        Some(_) if !down => KeyUsed::Release,
        Some((_, last)) if time.wrapping_sub(last) <= REPEAT_GAP_MS => KeyUsed::Repeat,
        Some(_) => KeyUsed::Stale,
    }
}

/// The scan code of the key left of 1, whatever the layout calls it (` in English).
const GRAVE_SCAN: u32 = 0x29;

/// The shortcut a key pressed now makes, if it's one that's on. A full-screen app in front (a
/// game) keeps every key to itself.
fn shortcut_key(vk: u32, scan: u32) -> Option<Shortcut> {
    let on = shortcuts();
    let ctrl = held(VK_CONTROL);
    let alt = held(VK_MENU);
    let shift = held(VK_SHIFT);
    let win = WIN_DOWN.get() && (held(VK_LWIN) || held(VK_RWIN));
    // Ctrl+Alt is AltGr on many layouts, typing a character: never taken for Alt.
    let shortcut = if on.cycle_windows && scan == GRAVE_SCAN && alt && !ctrl && !win {
        if shift {
            Shortcut::PreviousWindow
        } else {
            Shortcut::NextWindow
        }
    } else if on.force_quit && vk == VK_ESCAPE.0 as u32 && ctrl && alt && !shift && !win {
        Shortcut::ForceQuit
    } else if on.settings && vk == VK_D.0 as u32 && win && shift && !ctrl && !alt {
        Shortcut::Settings
    } else if on.hide && vk == VK_H.0 as u32 && win && !ctrl && !shift {
        if alt {
            Shortcut::HideOthers
        } else {
            Shortcut::Hide
        }
    } else if on.quick_look
        && !ctrl
        && !alt
        && !shift
        && !win
        && quick_look_takes(
            vk == VK_SPACE.0 as u32,
            vk == VK_ESCAPE.0 as u32,
            QUICK_LOOK_OPEN.load(Ordering::Relaxed),
            crate::quicklook::front_class,
            crate::quicklook::file_list_focused,
        )
    {
        Shortcut::QuickLook
    } else if on.screenshots && win && shift && !alt && matches!(vk, 0x33..=0x35) {
        match vk {
            0x33 => Shortcut::ScreenshotScreen,
            0x34 => Shortcut::ScreenshotArea,
            _ => Shortcut::ScreenshotToolbar,
        }
    } else {
        return None;
    };
    // Force Quit still works over a game: a hung one is what it's for.
    if shortcut == Shortcut::ForceQuit {
        return Some(shortcut);
    }
    (!fullscreen_front()).then_some(shortcut)
}

/// Whether this press of Space or Esc is Quick Look's. Space opens or closes it where the files
/// are listed, or closes it from its own window; Esc closes it from there or File Explorer. In
/// any other window, with Quick Look showing over it, they are that window's own.
fn quick_look_takes(
    space: bool,
    escape: bool,
    open: bool,
    front_class: impl FnOnce() -> String,
    list_focused: impl FnOnce() -> bool,
) -> bool {
    if space {
        // The file list also says it's File Explorer's: the keyboard may be in a name being typed.
        return list_focused() || (open && front_class() == "LimaniQuickLook");
    }
    escape
        && open
        && matches!(
            front_class().as_str(),
            "LimaniQuickLook" | "CabinetWClass" | "Progman" | "WorkerW"
        )
}

/// Whether a full-screen app (a game or video) is in front, where every key but Force Quit's
/// is Windows' own.
fn fullscreen_front() -> bool {
    FULLSCREEN_FRONT.load(Ordering::Relaxed)
        || crate::running::is_fullscreen(unsafe { GetForegroundWindow() })
}

fn is_alt(vk: u32) -> bool {
    [VK_MENU, VK_LMENU, VK_RMENU]
        .iter()
        .any(|k| k.0 as u32 == vk)
}

/// Notes that the switcher swallowed a press of `vk`, or with `down` false, asks whether it did
/// and forgets it.
fn swallowed(vk: u32, down: bool) -> bool {
    let (word, bit) = ((vk as usize / 64) % 4, 1u64 << (vk % 64));
    let mut keys = SWALLOWED.get();
    let was = keys[word] & bit != 0;
    if down {
        keys[word] |= bit;
    } else {
        keys[word] &= !bit;
    }
    SWALLOWED.set(keys);
    was
}

fn post_switcher(code: usize, lparam: isize) {
    post(|t| t.switcher, code, lparam);
}

/// Alt+Tab and the keys pressed while the switcher is open. Returns Some(true) to swallow
/// the key, Some(false) to pass it on, or None when the switcher has nothing to do with it.
fn switcher_key(vk: u32, down: bool) -> Option<bool> {
    use crate::switcher::Command;
    if SWITCHING.get() && !is_alt(vk) && !held(VK_MENU) {
        // Alt went up unseen (behind Ctrl+Alt+Del, or the hook was too slow once): close the
        // switcher rather than keep the keyboard.
        SWITCHING.set(false);
        post_switcher(Command::Cancel.code(), 0);
    }
    if !SWITCHING.get() {
        if !down && swallowed(vk, false) {
            // A key the switcher took, let go after Enter or Esc closed it.
            return Some(true);
        }
        if PASSING.get() && (!held(VK_MENU) || (is_alt(vk) && !down)) {
            PASSING.set(false);
        }
        let alt_tab = down && vk == VK_TAB.0 as u32 && shortcuts().app_switcher && held(VK_MENU);
        if !alt_tab || PASSING.get() || held(VK_CONTROL) || held(VK_LWIN) || held(VK_RWIN) {
            return None;
        }
        // Asked of the window in front now, as well as of Windows' notice, which can be late
        // or missed (a borderless game, a video).
        if fullscreen_front() {
            PASSING.set(true);
            return None;
        }
        SWITCHING.set(true);
        SWALLOWED.set([0; 4]);
        swallowed(vk, true);
        post_switcher(OPEN_SWITCHER, held(VK_SHIFT) as isize);
        return Some(true);
    }
    if is_alt(vk) {
        if down {
            // Alt's own repeats while it's held.
            return Some(false);
        }
        // Let Alt go as part of a finished shortcut, so the app in front doesn't take the
        // release as a tap of Alt and open its menu.
        SWITCHING.set(false);
        mask_win();
        post_switcher(Command::Finish.code(), 0);
        return Some(false);
    }
    if !down {
        // Only the releases of keys the switcher took: others were held from before.
        return Some(swallowed(vk, false));
    }
    let command = match vk {
        _ if vk == VK_TAB.0 as u32 && held(VK_SHIFT) => Command::Previous,
        _ if vk == VK_TAB.0 as u32 || vk == VK_RIGHT.0 as u32 => Command::Next,
        _ if vk == VK_LEFT.0 as u32 => Command::Previous,
        _ if vk == VK_DOWN.0 as u32 => Command::Down,
        _ if vk == VK_UP.0 as u32 => Command::Up,
        _ if vk == VK_ESCAPE.0 as u32 => Command::Cancel,
        _ if vk == VK_RETURN.0 as u32 => Command::Finish,
        _ if vk == VK_Q.0 as u32 => Command::Quit,
        _ if vk == VK_H.0 as u32 => Command::Hide,
        // Shift is held for Shift+Tab; other keys do nothing while the switcher is open.
        _ => {
            let swallow = vk != VK_SHIFT.0 as u32 && vk != 0xA0 && vk != 0xA1;
            if swallow {
                swallowed(vk, true);
            }
            return Some(swallow);
        }
    };
    swallowed(vk, true);
    if matches!(command, Command::Cancel | Command::Finish) {
        // Done with: the rest of the keys until Alt goes up are the app's again.
        SWITCHING.set(false);
        mask_win();
    }
    post_switcher(command.code(), 0);
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_shortcut_needs_exactly_its_own_modifiers() {
        let chord = Chord::from_text("Ctrl+Shift+K").unwrap();
        let both = Chord::CTRL | Chord::SHIFT;
        assert!(chord_pressed(chord, 0x4B, both));
        assert!(!chord_pressed(chord, 0x4B, Chord::CTRL));
        assert!(!chord_pressed(chord, 0x4B, both | Chord::ALT));
        assert!(!chord_pressed(chord, 0x4C, both));
    }

    #[test]
    fn only_the_keys_the_switcher_took_are_held_back_when_let_go() {
        SWALLOWED.set([0; 4]);
        swallowed(VK_TAB.0 as u32, true);
        assert!(!swallowed(0x57, false), "W, held from before, is let go");
        assert!(swallowed(VK_TAB.0 as u32, false), "Tab was the switcher's");
        assert!(!swallowed(VK_TAB.0 as u32, false), "and only once");
        swallowed(0xFE, true);
        assert!(swallowed(0xFE, false), "the highest key codes fit too");
    }

    #[test]
    fn what_the_dock_sets_reaches_the_hooks_thread() {
        set_shortcuts(Shortcuts {
            app_switcher: true,
            win_tap: WinTap::Spotlight,
            ..Default::default()
        });
        set_quick_look_open(true);
        set_fullscreen_front(true);
        let seen = std::thread::spawn(|| {
            (
                shortcuts().app_switcher,
                shortcuts().win_tap == WinTap::Spotlight,
                QUICK_LOOK_OPEN.load(Ordering::Relaxed),
                FULLSCREEN_FRONT.load(Ordering::Relaxed),
            )
        })
        .join()
        .unwrap();
        assert_eq!(seen, (true, true, true, true));
        set_quick_look_open(false);
        set_fullscreen_front(false);
    }

    /// Puts a real keyboard hook in place for a moment, so it only runs when asked for.
    #[test]
    #[ignore]
    fn the_hook_starts_on_a_thread_of_its_own() {
        let target = Target {
            hwnd: HWND::default(),
            dock: 0,
            spotlight: 0,
            apps: 0,
            switcher: 0,
            language: 0,
            shortcut: 0,
        };
        assert!(install(target));
    }

    #[test]
    fn space_and_escape_are_quick_looks_only_where_it_is_being_used() {
        let class = |name: &'static str| move || name.to_owned();
        // In the file list, with Quick Look showing or not: Space.
        assert!(quick_look_takes(
            true,
            false,
            false,
            class("CabinetWClass"),
            || true
        ));
        assert!(quick_look_takes(
            true,
            false,
            true,
            class("CabinetWClass"),
            || true
        ));
        // Typing a name in File Explorer, or in another program, with Quick Look showing.
        assert!(!quick_look_takes(
            true,
            false,
            true,
            class("CabinetWClass"),
            || false
        ));
        assert!(!quick_look_takes(
            true,
            false,
            true,
            class("Chrome_WidgetWin_1"),
            || false
        ));
        // Quick Look's own window in front.
        assert!(quick_look_takes(
            true,
            false,
            true,
            class("LimaniQuickLook"),
            || false
        ));
        // Esc closes it from File Explorer or from itself, and is any other window's own.
        assert!(quick_look_takes(
            false,
            true,
            true,
            class("CabinetWClass"),
            || false
        ));
        assert!(quick_look_takes(
            false,
            true,
            true,
            class("LimaniQuickLook"),
            || false
        ));
        assert!(!quick_look_takes(
            false,
            true,
            true,
            class("Chrome_WidgetWin_1"),
            || false
        ));
        // Nothing to close.
        assert!(!quick_look_takes(
            false,
            true,
            false,
            class("CabinetWClass"),
            || false
        ));
    }

    #[test]
    fn a_press_after_a_lost_release_is_not_swallowed_as_a_repeat() {
        let key = 0x32;
        let used = Some((key, 10_000));
        // Held down: its repeats, however many, are the shortcut's.
        assert_eq!(key_used(used, key, true, 10_500), KeyUsed::Repeat);
        assert_eq!(
            key_used(used, key, true, 10_000 + REPEAT_GAP_MS),
            KeyUsed::Repeat
        );
        // Let go as it should be.
        assert_eq!(key_used(used, key, false, 10_100), KeyUsed::Release);
        // Pressed again long after the last sign of it, with no release between: a new press.
        assert_eq!(key_used(used, key, true, 12_000), KeyUsed::Stale);
        // The clock wraps round every 49 days without confusing either.
        let used = Some((key, u32::MAX - 100));
        assert_eq!(key_used(used, key, true, 300), KeyUsed::Repeat);
        assert_eq!(key_used(used, key, true, 5_000), KeyUsed::Stale);
        // Other keys, and no key used.
        assert_eq!(key_used(Some((key, 0)), 0x33, true, 10), KeyUsed::Not);
        assert_eq!(key_used(None, key, true, 10), KeyUsed::Not);
    }

    #[test]
    fn shortcut_codes_go_both_ways() {
        for shortcut in Shortcut::ALL {
            assert_eq!(Shortcut::from_code(shortcut.code()), Some(shortcut));
        }
        assert_eq!(Shortcut::from_code(Shortcut::ALL.len()), None);
    }

    #[test]
    fn numbers_map_to_dock_places_like_the_taskbar() {
        assert_eq!(place(0x31), Some(0));
        assert_eq!(place(0x39), Some(8));
        assert_eq!(place(0x30), Some(9));
        assert_eq!(place(0x41), None);
    }
}
