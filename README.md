# Limani

Replaces the Windows 11 taskbar with a macOS-style dock, menu bar, Apps and Spotlight search.

![Limani on a Windows 11 desktop](docs/desktop.png)

## Dock

The dock shows the same pinned and running apps as the taskbar, and hides the taskbar while it runs.

- Icons grow as the pointer passes over them, with the app's name above
- A dot marks running apps, and a wider, brighter one the app in front
- Hovering a running app shows live previews of its windows
- Apps bounce while they launch, and windows minimized from the dock pour into their icon with the genie effect
- An app that needs your attention bounces until you switch to it, where the taskbar would flash it
- Icons of apps with every window minimized fade, as hidden apps do on macOS
- Up to three recently closed apps stay past the divider
- Ctrl-click an icon to show its app in File Explorer, Alt-click to switch to it and hide the app you were in, and hold Alt in an icon's menu for Force Quit
- Right-click an icon for its windows, a new window, options, Hide and Quit; scroll up over an icon to show its windows
- Drag icons to reorder them, or off the dock to remove them; drop files on an icon to open them with that app
- The Apps icon at the front opens every installed app (see [Apps](#apps))
- Downloads and the Recycle Bin sit at the end, past a divider; Downloads opens as a stack of its newest files, as a fan, a grid or a list
- Any folder can join the dock as a stack too: drag it onto the dock, or choose Add Folder to Dock… in the Downloads menu
- Spacers and small spacers separate groups of icons (an icon's Options menu adds them)
- Drag the divider up or down to resize the dock
- Win+1…9 and Win+0 open the dock's apps, like the taskbar's shortcuts
- On more than one screen, the dock follows the pointer to the screen it's on
- The dock and menu bar slide out of the way over maximized apps, and come back at the screen's edge

![Magnification and app names](docs/dock-magnification.png)

![Window previews](docs/dock-preview.png)

![An icon's menu](docs/dock-menu.png)

![The Downloads stack as a grid](docs/downloads-stack.png)

## Menu bar

A bar along the top of the screen with the name of the app in front, the clock, status icons and the apps' tray icons. It shows on the desktop, and slides down over apps when the pointer reaches the top. The clock can show the weekday and seconds, in 12- or 24-hour time.

The menu at the top left opens System Settings, Limani Settings and Task Manager, and puts the PC to sleep, restarts, shuts down, locks or logs out, each with an icon beside it. Restarting, shutting down and logging out ask first in a macOS-style alert, which goes ahead by itself after 60 seconds, as on macOS.

Control Center, the switches icon left of the clock, turns Wi-Fi and Bluetooth on and off, opens Windows' notifications (for Do Not Disturb) and Quick Settings, and has a volume slider, Now Playing, and a brightness slider for each display that supports it (over DDC/CI).

Next to the status icons, Now Playing shows the song or video playing in any app that reports to Windows' media controls, such as Spotify or a browser; click it to play, pause or skip. An orange dot shows while an app uses the microphone and a green one for the camera; click a dot to see which app.

![The menu bar's status icons and clock](docs/menu-bar-status.png)

![The menu bar's menu](docs/menu-bar.png)

![Control Center](docs/control-center.png)

![Now Playing](docs/now-playing.png)

![Asking before shutting down](docs/shutdown-alert.png)

## Apps

A tap of the Windows key, or the Apps icon in the dock, shows every installed app, as Apps does on macOS Tahoe, where it took Launchpad's place. The apps you open most come first, then every app A to Z. Tags along the top show one category at a time (Windows doesn't sort apps into categories, so Limani tells them from the apps' names), and the ⋯ button switches between a grid and a list. Typing searches, the arrow keys and Return open an app, Tab steps through the categories, and Esc or a click anywhere else puts it away.

![Apps](docs/apps.png)

## Spotlight

Opens with Win+S (Ctrl+Esc still opens Start, and Settings can make a tap of the Windows key open Spotlight instead of Apps). Ctrl+1 switches to Apps with what you've typed, as Cmd+1 does on macOS. It finds apps, individual Windows settings, and files and folders, works out sums as you type, and searches the web. Return opens the result marked, and results you open often rank higher. Ctrl+Shift+Enter or Ctrl+Shift+click runs an app as administrator, and right-clicking a result offers Open, Run as administrator, Show in File Explorer and Copy Path.

![Spotlight finding apps](docs/spotlight-apps.png)

![Spotlight finding settings](docs/spotlight-settings.png)

![A result's right-click menu](docs/spotlight-menu.png)

## App switcher

With its switch on, Alt+Tab shows one icon per app, as Cmd-Tab does on macOS, rather than one thumbnail per window. Tab and Shift+Tab or the arrows move between apps, Q quits the one marked and H hides it, and letting go of Alt switches to it. While a full-screen game or video is in front, Alt+Tab stays Windows' own.

![The app switcher](docs/app-switcher.png)

## Hot corners

Pushing the pointer into a corner of the main screen shows the desktop, opens Task View, Notifications, Quick Settings, Spotlight or Start, locks the PC, starts the screen saver or puts the display to sleep, whichever is set for that corner. Corners do nothing while a full-screen app or game is in front.

## Settings

The settings window sets the dock's size and magnification, hides the dock or the menu bar automatically (with how long the pointer waits at the edge and how fast the dock slides in), chooses what a tap of the Windows key opens (Apps, Spotlight or the Start menu) and what each hot corner does, and starts Limani at login. Every feature has its own switch.

![Settings](docs/settings.png)

![Menu bar settings](docs/settings-menu-bar.png)

![Spotlight, app switcher and hot corner settings](docs/settings-corners.png)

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
