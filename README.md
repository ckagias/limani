# Limani

Replaces the Windows 11 taskbar with a macOS-style dock, menu bar and Spotlight search.

![Limani on a Windows 11 desktop](docs/desktop.png)

## Dock

The dock shows the same pinned and running apps as the taskbar, and hides the taskbar while it runs.

- Icons grow as the pointer passes over them, with the app's name above
- A dot marks running apps, and a wider, brighter one the app in front
- Hovering a running app shows live previews of its windows
- Apps bounce while they launch, and windows minimize into their dock icon
- Right-click an icon for its windows, a new window, options, Hide and Quit
- Drag icons to reorder them, or off the dock to remove them; drop files on an icon to open them with that app
- Downloads and the Recycle Bin sit at the end, past a divider
- Win+1…9 and Win+0 open the dock's apps, like the taskbar's shortcuts
- On more than one screen, the dock follows the pointer to the screen it's on

![Magnification and app names](docs/dock-magnification.png)

![Window previews](docs/dock-preview.png)

![An icon's menu](docs/dock-menu.png)

## Menu bar

A bar along the top of the screen with the name of the app in front, the clock, status icons and the apps' tray icons. It shows on the desktop, and slides down over apps when the pointer reaches the top.

The menu at the top left opens System Settings, Limani Settings and Task Manager, and puts the PC to sleep, restarts, shuts down, locks or logs out.

![The menu bar's status icons and clock](docs/menu-bar-status.png)

![The menu bar's menu](docs/menu-bar.png)

## Spotlight

Opens with Win+S or a tap of the Windows key (Ctrl+Esc still opens Start). It finds apps, individual Windows settings, and files and folders, works out sums as you type, and searches the web. Return opens the result marked, and results you open often rank higher.

![Spotlight finding apps](docs/spotlight-apps.png)

![Spotlight finding settings](docs/spotlight-settings.png)

## Settings

The settings window sets the dock's size and magnification, hides the dock or the menu bar automatically, chooses what the Windows key opens, and starts Limani at login.

![Settings](docs/settings.png)

The same settings are kept in `%APPDATA%\Limani\settings.ini`, and changes apply as soon as the file is saved.

## Resource use

Measured after an hour of use, with Spotlight's search index loaded:

- **Memory:** about 26 MB of its own (68 MB working set, which counts Windows libraries shared with other apps)
- **CPU:** 0% while idle; it draws only when something moves

Limani hides the Windows taskbar rather than removing it, so Explorer keeps running alongside it.

## Building

Limani is written in Rust and runs on Windows 11.

```
cargo build --release
```

Then run `target\release\limani.exe`. Quitting Limani brings the taskbar back.
