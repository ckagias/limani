# Contributing to Limani

### Help improve a macOS-style Dock and menu bar for Windows 11, written in Rust

[Getting Started](#getting-started) • [Project Structure](#project-structure) • [Adding a Feature](#adding-a-feature) • [Guidelines](#guidelines) • [Testing](#testing) • [Reporting a Bug](#reporting-a-bug) • [Submitting a PR](#submitting-a-pr)

---

## Getting Started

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
   Limani hides the taskbar while it runs. To get it back, right-click an empty part of the Dock and choose **Quit Limani**, or end `limani.exe` in Task Manager.
4. **Create a branch** off `main` for your change:
   ```bash
   git checkout -b feat/my-feature
   ```

---

## Project Structure

Limani is one Windows program with no runtime besides Windows itself. Every panel is a window of its own, drawn with [tiny-skia](https://github.com/RazrFalcon/tiny-skia) and Windows' own font engine.

```
limani/
├── .github/                # Issue templates, and the workflow that builds releases
├── src/
│   ├── main.rs             # Entry point, the Dock window and the message loop that ties everything together
│   ├── shell.rs            # Everything that touches the Windows shell: hiding the taskbar, screens, launching
│   ├── settings.rs         # settings.ini, and the Feature switches every feature hangs off
│   ├── settings_ui.rs      # The Settings window
│   ├── setup.rs            # Installing and uninstalling
│   ├── guard.rs            # Brings the taskbar back if Limani crashes
│   ├── render.rs           # The Dock's drawing
│   ├── text.rs             # Text, through Windows' font engine
│   ├── menu.rs             # macOS-style menus, used by the Dock, the menu bar and Spotlight
│   ├── menubar.rs          # The menu bar, with status.rs, tray.rs, media.rs, privacy.rs and language.rs
│   ├── apps.rs             # The Dock's apps: the taskbar's pins, then running apps
│   ├── running.rs          # Windows that would show on the taskbar, and what happens to them
│   ├── spotlight.rs        # Spotlight, with search.rs, search_sources.rs and clipboard.rs
│   ├── apps_view.rs        # Apps, the launcher
│   ├── genie.rs, zoom.rs   # Minimize effects
│   └── …                   # One file per feature: quicklook.rs, screenshot.rs, switcher.rs, corners.rs, …
├── assets/                 # The app icon
├── docs/                   # The README's pictures
├── examples/make_icon.rs   # Draws assets/limani.ico
├── build.rs                # Embeds the icon and version info (limani.rc)
└── limani.rc
```

Each file starts with a `//!` comment saying what it does, which is the quickest way to find your way around.

---

## Adding a Feature

Every feature can be turned off, so anyone can keep Windows' own behavior for it.

1. **Add a switch.** Add a variant to `settings::Feature`, with its key in `settings.ini`, its default and its comment there.
2. **Give it a row in Settings.** Add it to the right section in `settings_ui.rs`, with a one-line description of what it does.
3. **Check the switch where the feature starts**, and undo anything it changed in Windows when it's turned off or Limani quits.
4. **Add it to the README** (its section and, for a shortcut, the Keyboard shortcuts table) and to `CHANGELOG.md` under `[Unreleased]`.

---

## Guidelines

### General

- Keep each file focused on one feature, and start it with a `//!` comment saying what it does.
- Never take a key, a hot corner or the screen from a full-screen game or video.
- Put Windows back the way it was: anything Limani changes in Windows (the taskbar, an animation setting, a hotkey) is restored when the feature is turned off or Limani quits.
- Don't block the message loop. Anything slow (reading the disk, icons, the network state) runs on a thread of its own.
- Stay local: no network connections, telemetry or accounts.

### Commits

- Use [Conventional Commits](https://www.conventionalcommits.org/): `feat: ...`, `fix: ...`, `docs: ...`, `chore: ...`.
- One logical change per commit.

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

Also try your change on the real desktop: with more than one screen, with a scaling other than 100%, and with a full-screen game or video in front.

---

## Reporting a Bug

[Open an issue](https://github.com/ckagias/limani/issues/new/choose) with:

- What you did, what you expected, and what happened instead
- Your Windows version (Settings → System → About) and Limani's version (right-click `limani.exe` → Properties → Details)
- How many screens you have and their scaling, if the bug is about where something appears
- Whether it still happens with the feature's switch off and on again in Limani Settings

If Limani crashed, Windows' Event Viewer (Windows Logs → Application, Source "Application Error") has an entry naming `limani.exe`; its text helps.

For a security problem, follow [SECURITY.md](SECURITY.md) instead of opening an issue.

---

## Submitting a PR

1. Make sure `cargo build --release` succeeds with no new warnings.
2. Run `cargo fmt` and `cargo test --release`, and make sure the tests pass.
3. Test the change on the real desktop, including at least one edge case (another screen, another scaling, a full-screen app).
4. Update the README and `CHANGELOG.md` if users will notice the change.
5. Open a pull request against `main` with a clear title and a short description of what changed and why. Add a screenshot for anything visible.

---

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](LICENSE).
