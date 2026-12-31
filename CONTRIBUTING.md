<div align="center">

<img src="assets/limani.png" alt="" width="80">

# Contributing to Limani

[Report a bug](#reporting-a-bug) • [Get started](#getting-started) • [Find your way around](#project-structure) • [Add a feature](#adding-a-feature) • [Guidelines](#guidelines) • [Test](#testing) • [Send a pull request](#submitting-a-pull-request)

</div>

Thanks for helping out. You don't have to write code: a clear bug report is just as useful.

For a small fix, go ahead and open a pull request. For a new feature or a big change, please [open an issue](https://github.com/ckagias/limani/issues/new/choose) first, so you don't spend an evening on something that doesn't fit.

## Reporting a bug

[Open an issue](https://github.com/ckagias/limani/issues/new/choose) and say:

- What you did, what you expected, and what happened instead
- Your Windows version (Settings → System → About) and Limani's (right-click `limani.exe` → Properties → Details)
- How many screens you have and their scaling, if it's about where something appears
- Whether it still happens after you turn the feature off and on again in Limani Settings

If Limani crashed, open Event Viewer → Windows Logs → Application and look for an "Application Error" naming `limani.exe`. Its text helps.

Issues are public, so check your screenshots and logs for anything private. For a security problem, follow [SECURITY.md](SECURITY.md) instead.

---

## Getting started

1. **Install Rust** (the stable toolchain, from [rustup.rs](https://rustup.rs)) on Windows 11 x64. The `x86_64-pc-windows-msvc` target needs the Visual Studio Build Tools with the "Desktop development with C++" workload.
2. **Fork and clone the repository**
   ```bash
   git clone https://github.com/ckagias/limani.git
   cd limani
   ```
3. **Build and run it**
   ```bash
   cargo build --release
   target\release\limani.exe
   ```
   Quit any other Limani first, or this one only opens its Settings. The taskbar comes back when you right-click an empty part of the Dock and choose **Quit Limani**.

   If **Open Limani at login** is on, the copy you ran last is the one that opens, so start your installed Limani again when you're done.
4. **Create a branch** off `main` for your change:
   ```bash
   git checkout -b feat/my-feature
   ```

---

## Project structure

Limani is one Windows program with no runtime besides Windows itself. Every panel is a window of its own, drawn with [tiny-skia](https://github.com/RazrFalcon/tiny-skia) and Windows' own font engine.

```
limani/
├── .github/                # Issue templates, and the workflows that build releases and the website
├── src/
│   ├── main.rs             # Entry point, the Dock window and the message loop that ties everything together
│   ├── shell.rs            # Everything that touches the Windows shell: hiding the taskbar, screens, opening folders
│   ├── settings.rs         # settings.ini, and the Feature switches every feature hangs off
│   ├── settings_ui.rs      # The Settings window
│   ├── theme.rs            # Light or dark, the accent and highlight colours, and the wallpaper tint
│   ├── launch.rs           # Opens apps and files through Explorer, so they are not Limani's child processes
│   ├── setup.rs            # Installing and uninstalling
│   ├── update.rs           # The update button, with whats_new.rs (what's new, after an update)
│   ├── guard.rs            # Brings the taskbar back if Limani crashes
│   ├── render.rs           # The Dock's drawing
│   ├── text.rs             # Text, through Windows' font engine
│   ├── menu.rs             # macOS-style menus, used by the Dock, the menu bar and Spotlight
│   ├── glass.rs, lens.rs   # Glass: the blur under every panel, and the bent edges
│   ├── menubar.rs          # The menu bar, with status.rs, glyphs.rs, sound.rs, network.rs, tray.rs, media.rs, privacy.rs, language.rs, devices.rs, focus.rs, timer.rs, stats.rs and player.rs (Now Playing)
│   ├── apps.rs             # The Dock's apps: the taskbar's pins, then running apps
│   ├── jumplist.rs         # Apps' jump lists, read the way the taskbar reads them
│   ├── running.rs          # Windows that would show on the taskbar, and what happens to them
│   ├── spotlight.rs        # Spotlight, with search.rs, calc.rs, search_sources.rs and clipboard.rs
│   ├── apps_view.rs        # Apps, the launcher
│   ├── control.rs          # Control Center, with backlight.rs (a laptop screen's brightness)
│   ├── notifications.rs    # Notification Center, with widgets.rs and figures.rs
│   ├── desktop_click.rs    # Click wallpaper to show desktop
│   ├── genie.rs, zoom.rs   # Minimize effects
│   └── …                   # One file per feature: quicklook.rs, screenshot.rs, switcher.rs, corners.rs, …
├── assets/                 # The app icon
├── docs/                   # The README's pictures, which the website uses too
├── examples/make_icon.rs   # Draws assets/limani.ico
├── site/                   # The website and its docs pages
├── build.rs                # Embeds the icon and version info (limani.rc)
└── limani.rc
```

Each file starts with a `//!` comment saying what it does, which is the quickest way to find your way around.

---

## Adding a feature

A feature gets a switch only where macOS has one, or where Windows users need it (to keep Windows' own behavior, say). What macOS simply always does is always on.

1. **Add a switch, if it needs one.** Add a variant to `settings::Feature`, with its key in `settings.ini`, its default and its comment there.
2. **Give the switch a row in Settings.** Add it to the right section in `settings_ui.rs`, with a one-line description of what it does.
3. **Check the switch where the feature starts**, and undo anything it changed in Windows when it's turned off or Limani quits.
4. **Add it to the README** (for a shortcut, the Keyboard shortcuts table too) and to `CHANGELOG.md` under `[Unreleased]`.

---

## Guidelines

### General

- Keep each file focused on one feature, and start it with a `//!` comment saying what it does.
- Never take a key, a hot corner or the screen from a full-screen game or video.
- Put Windows back the way it was: anything Limani changes in Windows (the taskbar, an animation setting, a hotkey) is restored when the feature is turned off or Limani quits.
- Don't block the message loop. Anything slow (reading the disk, icons, the network state) runs on a thread of its own.
- Don't wait for other apps: one that has stopped responding would freeze the Dock. Use `ShowWindowAsync` and `SWP_ASYNCWINDOWPOS` on their windows.
- Wait for events rather than checking on a timer. Limani should be asleep while nothing happens.
- Stay local: no telemetry, no accounts, and no network connections besides the update button's.

### Commits

- Use [Conventional Commits](https://www.conventionalcommits.org/): `feat: ...`, `fix: ...`, `docs: ...`, `chore: ...`.
- One logical change per commit.

### Traps

These have all caused real bugs here:

- **Borrowing across a Windows call.** `ShowWindow` and others can call straight back into Limani's own window procedures. Let go of any `RefCell` borrow first, or it panics.
- **Finding the taskbar with `FindWindowW`.** Limani has a `Shell_TrayWnd` of its own, so that can find the wrong one. Use `shell::explorer_tray`.
- **Empty slices.** A Rust slice with nothing in it still has a pointer, to nowhere, and some Windows calls read it anyway.
- **Missing imports in a `match`.** A Windows constant that isn't imported becomes a name that matches everything. Watch for "unreachable pattern" warnings.

### What not to add

- Dependencies that aren't genuinely needed. The `windows` crate covers most of what Windows offers.
- Features that need administrator rights, a driver or a service.
- Code that injects into other processes.

---

## Testing

```bash
cargo fmt
cargo test --release
```

Tests live next to the code they test, in a test module at the bottom of its file. Some are marked `#[ignore]` because they need this PC: they read its apps or settings, open files or apps, depend on timing, or draw Limani's panels to PNG files for checking by eye. Run one with:

```bash
cargo test --release <name> -- --ignored --nocapture
```

When you fix a bug, add a test that fails without the fix if you can.

Then try your change on the real desktop. These are the places things tend to break:

- More than one screen, and a scaling other than 100%
- A full-screen game or video in front
- Quitting Limani, and ending it in Task Manager: is everything in Windows back as it was?

---

## Submitting a pull request

1. Make sure `cargo build --release` succeeds with no new warnings.
2. Run `cargo fmt` and `cargo test --release`, and make sure the tests pass.
3. Try the change on the real desktop, and say in the pull request what you couldn't test.
4. Update the README and `CHANGELOG.md` if users will notice the change.
5. Open a pull request against `main` with a clear title and a short description of what changed and why. Add a screenshot for anything visible, or a short video if it moves.

---

## Releasing

For the maintainer:

1. Set the version in `Cargo.toml` and `limani.rc` (four places), and run `cargo check` to update `Cargo.lock`.
2. In `CHANGELOG.md`, move what's under `[Unreleased]` to a section for the version, and update the links at the bottom.
3. Commit on a branch, open a pull request into `main` and rebase merge it.
4. Tag `main` and push the tag: `git tag v1.2.3` and `git push origin v1.2.3`.
5. GitHub tests and builds it, and [drafts a release](.github/workflows/release.yml). Try its setup file, then publish it.

---

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](LICENSE).
