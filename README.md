<div align="center">

<img src="assets/limani.png" alt="" width="112">

# Limani

**A macOS-style Dock, menu bar and Spotlight for Windows 11**

[![Latest release](https://img.shields.io/github/v/release/ckagias/limani?label=release&color=0a84ff)](https://github.com/ckagias/limani/releases/latest)
[![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)](#install)
[![Written in Rust](https://img.shields.io/badge/Rust-CE422B?logo=rust&logoColor=white)](#building)
[![MIT license](https://img.shields.io/badge/license-MIT-34c759)](LICENSE)

### [Download for Windows 11](https://github.com/ckagias/limani/releases/latest)

[Install](#install) • [Tour](#tour) • [All features](#all-features) • [Shortcuts](#keyboard-shortcuts) • [Questions](#questions) • [Privacy](#privacy) • [Building](#building)

<br>

<img src="docs/desktop.webp" alt="Limani on a Windows 11 desktop: the menu bar along the top, the Dock at the bottom" width="100%">

</div>

Limani takes the place of the Windows taskbar. You get a Dock that magnifies, a menu bar, Spotlight search, Notification Center, Quick Look and more, in one 2.6 MB program that needs no administrator rights and only goes online when you check for updates.

*Limani (λιμάνι) is Greek for harbor. It's where you dock.*

## Install

1. Download the **setup file** from the [latest release](https://github.com/ckagias/limani/releases/latest) and run it.
2. Windows may warn you, because Limani isn't signed. Click **More info**, then **Run anyway**.
3. Click **Install**. The taskbar hides, and the Dock takes its place; the menu bar comes down when the pointer reaches the top of the screen.

You need Windows 11 on an x64 PC. Limani opens when you sign in; **Limani Settings**, in the menu at the top left, can change that.

<details>
<summary>Use it without installing</summary>
<br>

Download the zip from the [latest release](https://github.com/ckagias/limani/releases/latest) instead, unzip it anywhere and run `limani.exe`.

</details>

<details>
<summary>Update</summary>
<br>

In Limani Settings, click **Check for Updates…** under General. If there's a newer version, **Update** downloads and installs it, and your settings stay. If you use the zip, it takes you to the download instead.

</details>

<details>
<summary>Uninstall</summary>
<br>

Any of these works. Each asks first, then brings the taskbar back and deletes Limani and its settings. A note you've written for the Notes widget stays, in `%APPDATA%\Limani`:

- In Windows Settings → Apps → Installed apps, uninstall **Limani** (if you used the setup file).
- In Limani Settings, click **Uninstall…** under General.
- Run the setup file again and click **Uninstall Limani**. This also removes a copy that was only unzipped, if it's running or opens at login.

</details>

## Tour

<div align="center">
<img src="docs/dock-magnification.webp" alt="The Dock, with the icons under the pointer magnified and the app's name above">
</div>

<table>
<tr>
<td width="50%" valign="top" align="center">
<img src="docs/spotlight-apps.webp" alt="Spotlight finding apps" width="100%">
<br><b>Spotlight</b><br>
Win+S finds apps, settings and files, does sums and searches the web.
</td>
<td width="50%" valign="top" align="center">
<img src="docs/dock-preview.webp" alt="Live previews of an app's windows above its Dock icon" width="100%">
<br><b>Window previews</b><br>
Rest the pointer on an icon to see its windows, live.
</td>
</tr>
<tr>
<td width="50%" valign="top" align="center">
<img src="docs/apps.webp" alt="Apps, showing every installed app" width="100%">
<br><b>Apps</b><br>
Tap the Windows key for every app you have, A to Z or by category.
</td>
<td width="50%" valign="top" align="center">
<img src="docs/quick-look.webp" alt="Quick Look previewing a picture" width="100%">
<br><b>Quick Look</b><br>
Select a file in File Explorer and press Space.
</td>
</tr>
<tr>
<td width="50%" valign="top" align="center">
<img src="docs/control-center.webp" alt="Control Center" width="53%">
<br><b>Control Center</b><br>
Wi-Fi, Bluetooth, brightness, volume and what's playing.
</td>
<td width="50%" valign="top" align="center">
<img src="docs/notification-center.webp" alt="Notification Center" width="82%">
<br><b>Notification Center</b><br>
Click the clock for widgets: system, storage, calendar and clock.
</td>
</tr>
<tr>
<td width="50%" valign="top" align="center">
<img src="docs/app-switcher.webp" alt="The app switcher" width="100%">
<br><b>App switcher</b><br>
Alt+Tab with one icon per app. Off until you turn it on.
</td>
<td width="50%" valign="top" align="center">
<img src="docs/screenshot-toolbar.webp" alt="The screenshot toolbar" width="100%">
<br><b>Screenshots</b><br>
Win+Shift+3, 4 and 5, as on a Mac.
</td>
</tr>
</table>

## All features

Click one to read more.

<details>
<summary><b>Glass</b></summary>
<br>

As macOS's Liquid Glass: what's behind the Dock, the menu bar and Limani's panels shows through, blurred and bent at the edges. Over apps, panels are flat, nearly solid glass and the Dock and menu bar are solid. It needs Windows' Transparency effects (Settings → Personalization → Colors), and Limani Settings → Appearance can turn it off, or make it Clear or Tinted, as on macOS: Tinted is more solid, so words read more easily. The see-through menu bar and the flat glass of panels over apps are the same in both.

</details>

<details>
<summary><b>Dock</b></summary>
<br>

The Dock shows the same pinned and running apps as the taskbar, and hides the taskbar while it runs.

- Icons grow as the pointer passes over them, with the app's name shown
- A dot marks running apps, and a wider, brighter one the app in front
- Hovering a running app shows live previews of its windows; rest on one to peek at that window in its place. Settings can keep previews to apps with several windows, or turn them off
- Windows on other virtual desktops show in the Dock, its previews and the app switcher, and choosing one goes to its desktop; Settings can keep to the desktop on show
- Apps bounce while they launch, and an app that needs your attention bounces until you switch to it, where the taskbar would flash it
- Windows shrink into their icon when minimized from the Dock. With the genie effect picked (Settings → Desktop & Dock → Minimized window animation) they pour into it instead, whether minimized from the Dock, their title bar, Win+Down or Hide, and flow back out when you click the icon; Settings sets how long that takes, from 0.25 to 2 seconds
- Minimized windows can get tiles of their own past the divider, showing the window, as macOS does (switch off Minimize windows into application icon in Settings → Desktop & Dock)
- Apps' taskbar badges, such as Discord's unread count, and progress bars, such as a download's, show on their icons
- Up to three recently closed apps stay past the divider
- Ctrl-click an icon to show its app in File Explorer, Alt-click to switch to it and hide the app you were in, and hold Alt in an icon's menu for Force Quit
- Right-click an icon for its windows, a new window, options, Hide and Quit
- An icon's menu also has the app's jump list, as on the taskbar: its pinned and recent files and its own tasks, such as Brave's New private window
- Any app can have an icon of your own, from a picture, an icon or a program: Options → Change Icon… in its menu, and Use Default Icon to go back (Settings → Desktop & Dock)
- Drag icons to reorder them, or off the Dock to remove them (they stay pinned to the Windows taskbar); drop files on an icon to open them with that app
- The Apps icon at the front opens every installed app
- A Start button can join it, opening Windows' Start menu. Off until you switch it on in Settings → Desktop & Dock
- Downloads and the Recycle Bin sit at the end, past a divider; Downloads opens as a stack of its newest files, as a fan, a grid or a list
- Any folder can join the Dock as a stack too: drag it onto the Dock, or choose Add Folder to Dock… in the Downloads menu
- Apps can be grouped: drop one onto another in the Dock and they share one icon that opens a grid of them; right-click to ungroup (Settings → Desktop & Dock)
- Spacers and small spacers separate groups of icons (an icon's Options menu adds them)
- Drag the divider to resize the Dock
- Win+1…9 and Win+0 open the Dock's apps, like the taskbar's shortcuts
- The Dock can sit along the left or right edge of the screen instead (Settings → Desktop & Dock → Dock position on screen)
- On more than one screen, the Dock follows the pointer to the screen it's on. Settings → Desktop & Dock can put it on every screen instead, or keep it on the main, second or third one
- The Dock and menu bar slide out of the way over maximized apps, and over snapped windows that fill a screen between them, and come back at the screen's edge
- Click the wallpaper to show the desktop, and again to bring your windows back, as on macOS. Off until you switch it on in Settings → Desktop & Dock
- A Buddy, a small pixel character, can live on the Dock: it walks along it, blinks, naps, hops when you hover over it or click it, steps aside when the pointer comes into the Dock, and now and then, while the menu bar is in sight, strolls along it. Choose one of thirteen (knight, wizard, Santa, elf, gull, cat, turtle, shiba, bunny, penguin, ghost, frog or octopus) in Settings → Appearance. Off until you pick one
- Season effects: petals in spring, fireflies in summer, autumn leaves and winter snow. Petals, leaves and snow settle on top of your windows and the Dock, and a quick pass of the pointer sweeps them off; fireflies dart away from it. By default they only start after two minutes of leaving the PC alone, and stop at the first touch. Settings → Appearance → Seasons, where Auto follows the date or you pick a season. Off until you choose one

![Magnification and app names](docs/dock-magnification.webp)

![Window previews](docs/dock-preview.webp)

![An icon's menu](docs/dock-menu.webp)

![The Downloads stack as a grid](docs/downloads-stack.webp)

![An app group, open](docs/app-group.webp)

![The Dock along the left edge](docs/dock-side.webp)

![A Buddy, here the knight, on the Dock](docs/buddy.webp)

![The four seasons: spring petals, summer fireflies, autumn leaves and winter snow](docs/seasons.webp)

</details>

<details>
<summary><b>Menu bar and Control Center</b></summary>
<br>

A bar along the top of the screen with the name of the app in front, the clock, status icons, the keyboard language, a magnifying glass for Spotlight and the apps' tray icons, which can be tucked behind an arrow. Focus, Bluetooth, Display, Screen Mirroring and a timer can join them. With more than one screen, each has its own bar, and Settings → Menu Bar can keep it to the main screen. The clock can show the weekday and seconds, in 12- or 24-hour time.

To begin with the bar stays out of sight until the pointer reaches the top of the screen, on the desktop too. Settings → Menu Bar can keep it always visible, or hide it only over maximized apps.

With Windows' Transparency effects and Limani's Glass on, the bar is see-through, as on macOS: your wallpaper shows under a soft shade, and the text turns black or white to suit it. Over apps it's solid. Settings → Menu Bar → Menu bar background gives it a blurred background instead. Apps' tray icons keep their own colour, so a white one is hard to see on a very light wallpaper.

The menu at the top left, under an anchor or a picture of your own (Settings → Menu Bar → Menu bar icon), has About This PC, System Settings, Microsoft Store, Limani Settings, Task Manager, Recent Items and Force Quit, and puts the PC to sleep, restarts, shuts down, locks or logs out. As on macOS, the items with keyboard shortcuts show them, and Log Out names you. Restarting, shutting down and logging out ask first in a macOS-style alert, which goes ahead by itself after 60 seconds, as on macOS.

- **The app menu** (the bold name) has Hide, Hide Others and Show All, as on macOS.
- **Recent Items** lists the apps you opened lately and Windows' recent documents. Settings chooses how many it lists (5, 10, 15 or 20). Clear Menu empties the list without deleting anything.
- With an app in front, the menu's **Force Quit** is named after it and quits that app, after asking.
- **Force Quit** (Ctrl+Alt+Esc, or the menu with the desktop in front) lists the running apps and marks any that stopped responding. It asks before it quits one, and it works over full-screen games too.
- **About This PC** shows the PC's name and model, processor, graphics, memory, startup disk and Windows version.
- **Focus, Bluetooth, Display and Screen Mirroring** can each always show, show only while active, or stay out of the bar, as in macOS's Menu Bar settings. Focus switches Do Not Disturb. Bluetooth, active while it's on, switches the radio and lists your paired devices (Windows lets no other app connect one, so a click opens its settings). Connected devices that report their charge show it there and in the menu bar, each with an icon for what it is: a mouse, keyboard, headphones, speaker, game controller, phone or other device. Display has each screen's brightness. Screen Mirroring duplicates or extends your screens and reaches Windows' wireless display and projection panels. Focus and Screen Mirroring show while active to begin with; the others are off until you choose them in Settings → Menu Bar. Windows documents no way to see or switch Do Not Disturb, so Focus uses the interface Windows' own settings use, and may stop showing after a Windows update.
- **The timer** counts down from 1 minute to 1 hour, with the time left beside it, and plays a sound and says when it's up. It can be paused and cancelled, and ends if Limani quits.
- **The keyboard language** (like EN) opens a menu of your keyboard languages, the one in use ticked: choosing one switches the app you're typing in to it, as macOS's input menu does. Under them, Show Emoji & Symbols opens Windows' emoji panel for the app you're typing in, and Show Keyboard Viewer its on-screen keyboard. Language & Region Settings… is at the bottom.
- **The speaker** opens the Sound menu: a volume slider and the speakers and headphones sound can play on, the one in use highlighted; click another to switch to it. Sound Settings… is at the bottom. While sound plays on headphones, headphones take the speaker's place, as on macOS. Windows can take headphones in a PC's own jack for speakers: tick These Are Headphones in the Sound menu, and Limani remembers it for that output. The battery has its percentage inside it, as on macOS, and opens Control Center.
- **The network icon**, on a cable, opens the Ethernet menu: whether you're connected, the link's speed, your IPv4 address and Network Settings….
- **Wi-Fi**, on a PC with a Wi-Fi adapter, has its own icon, as on macOS: turn Wi-Fi on or off, and join a network you've used before. The others are folded under Other Networks. A new network opens Windows' own list, which asks for its password.
- **Control Center**, the switches icon left of the clock, is laid out like macOS's. It turns Wi-Fi and Bluetooth on and off, chooses who Nearby Sharing takes files from (off, your own devices or everyone nearby), shows what's playing with its album art, and has buttons for Task View, Screen Mirroring, Dark Mode (which switches Windows between light and dark), Screenshot (the toolbar of Win+Shift+5) and Do Not Disturb, whose moon turns it on and off while the rest of its button opens Windows' notification settings. Below are a brightness slider for each display that supports it (over DDC/CI) and the volume. **Edit Controls**, under the panel, changes what it holds: ⊖ removes a control, dragging moves one, and the + buttons add removed ones back, Windows' Quick Settings button among them. Reset puts them back as they came.
- **Now Playing** shows the song or video playing in any app that reports to Windows' media controls, such as Spotify or a browser; click it for its progress and to play, pause or skip. In apps that allow it, click or drag along the progress bar to seek. Settings → Menu Bar can add a music visualizer: four bars after the title that move to the music, taken from what the PC plays. It starts off; Limani listens to the sound only while something plays and the bar shows, in memory, and keeps or sends none of it.
- **CPU, memory and network** shows how busy the processor is, the memory in use and the upload and download speed; click it for the figures and Task Manager. It starts off: Settings → Menu Bar turns it on.
- **An orange dot** shows while an app uses the microphone, and a green one for the camera; click a dot to see which app.

![The menu bar's status icons and clock](docs/menu-bar-status.webp)

![The menu bar's menu](docs/menu-bar.webp)

![Recent Items](docs/recent-items.webp)

![The keyboard language menu](docs/language-menu.webp)

![The Wi-Fi menu](docs/wifi-menu.webp)

![Bluetooth devices and their battery](docs/bluetooth-battery.webp)

![CPU, memory and network](docs/system-stats.webp)

![Control Center](docs/control-center.webp)

![Now Playing](docs/now-playing.webp)

![Force Quit Applications](docs/force-quit.webp) ![About This PC](docs/about.webp)

![Asking before shutting down](docs/shutdown-alert.webp)

</details>

<details>
<summary><b>Notification Center</b></summary>
<br>

Clicking the clock opens Notification Center, with four widgets as on macOS: the processor and memory, the system drive's free space, the month's calendar, marked in your accent colour, and a clock. Click one to open Task Manager, Storage settings, Windows' own calendar and notifications, or Date & time settings. **Edit Widgets**, under them, changes which show: ⊖ removes a widget, dragging moves one, and the + buttons add removed ones back. Reset puts them back as they came. Edit Widgets also offers **Notes**: the first lines of a note of your own, which a click opens in Notepad. It is a plain text file, `%APPDATA%\Limani\notes.txt`. Limani doesn't read your notifications; Windows keeps showing them as before.

![Notification Center](docs/notification-center.webp)

</details>

<details>
<summary><b>Apps</b></summary>
<br>

A tap of the Windows key, or the Apps icon in the Dock, shows every installed app, as Apps does on macOS Tahoe, where it took Launchpad's place. The apps you open most come first, then every app A to Z. Tags along the top show one category at a time (Windows doesn't sort apps into categories, so Limani tells them from the apps' names), and the ⋯ button switches between a grid and a list. Typing searches, the arrow keys and Return open an app, Tab steps through the categories, and Esc or a click anywhere else puts it away. Right-clicking an app offers Open, Run as administrator, Keep in Dock, Show in File Explorer and Uninstall…, which opens Windows' Installed apps.

![Apps](docs/apps.webp)

</details>

<details>
<summary><b>Spotlight and clipboard history</b></summary>
<br>

Opens with Win+S, a shortcut you record in Settings, or the menu bar's magnifying glass (Ctrl+Esc still opens Start, and Settings can make a tap of the Windows key open Spotlight instead of Apps). It finds apps (even with a letter left out, as `chrme`), individual Windows settings, and files and folders, works out sums as you type, and searches the web with Google, DuckDuckGo, Bing, Brave Search or Ecosia, or the one your browser starts with. Return opens the result marked, and results you open often rank higher (Settings › Spotlight can stop that and delete it). Settings also switches off any type of result: applications, Windows settings, folders, documents, the calculator or the web search. Ctrl+Shift+Enter or Ctrl+Shift+click runs an app as administrator, and right-clicking a result offers Open, Run as administrator, Show in File Explorer and Copy Path.

- **Ctrl+1** switches to Apps with what you've typed, as Cmd+1 does on macOS.
- **Ctrl+2** lists only files and folders, and Ctrl+2 again goes back, as Cmd+2 does on macOS.
- **Ctrl+4** shows your clipboard history, as Cmd+4 does on macOS Tahoe: the text you copied lately, newest first, filtered as you type. Return copies the one marked back to the clipboard. The history is kept in memory only, so it's gone when Limani quits, and it never holds what apps mark as private, such as passwords copied from a password manager.

![Spotlight finding apps](docs/spotlight-apps.webp)

![Spotlight finding settings](docs/spotlight-settings.webp)

![Clipboard history (Ctrl+4)](docs/clipboard-history.webp)

![A result's right-click menu](docs/spotlight-menu.webp)

</details>

<details>
<summary><b>Quick Look</b></summary>
<br>

Select a file in File Explorer and press Space to preview it, as on macOS. The arrow keys still move through the files and the preview follows; Space or Esc closes it. Drag its edges to resize it.

Office files, audio and video, fonts and others come from the same previewers as File Explorer's preview pane. Limani draws the rest itself: pictures at full size (GIFs move, and photos stand the way they were taken), SVGs, PDFs (scrolled with the mouse wheel), text and code, and what's in a zip. Anything else shows its icon with its kind, size and date.

Space is only taken in File Explorer's list of files, never while you rename a file or type in the address bar or the search box.

![Quick Look previewing a picture](docs/quick-look.webp)

![A text file in Quick Look](docs/quick-look-text.webp)

![A file with nothing to preview shows its icon, kind, size and date](docs/quick-look-card.webp)

</details>

<details>
<summary><b>Screenshots</b></summary>
<br>

As on macOS, with a floating thumbnail at the bottom right afterwards: click it to open the picture, or right-click it to show it in File Explorer or delete it. Pictures are saved in Pictures\Screenshots.

- **Win+Shift+3** takes the screen the pointer is on.
- **Win+Shift+4** lets you drag to take a part of the screen. Press Space to take one window instead.
- **Win+Shift+5** shows the toolbar: the screen, a window or a selection.
- **Add Ctrl** to any of them to copy the picture to the clipboard instead of saving it.
- **Esc** or a right-click cancels.

![The screenshot toolbar](docs/screenshot-toolbar.webp)

![The floating thumbnail after a screenshot](docs/screenshot-thumbnail.webp)

</details>

<details>
<summary><b>App switcher</b></summary>
<br>

With its switch on, Alt+Tab shows one icon per app, as Cmd-Tab does on macOS, rather than one thumbnail per window. Tab and Shift+Tab or ← and → move between apps, Q quits the one marked and H hides it, and letting go of Alt switches to it with all its windows. ↓ lists the marked app's windows by title, to bring just one of them forward. While a full-screen game or video is in front, Alt+Tab stays Windows' own.

**Alt+\`** (the key above Tab) brings the front app's next window forward, as Cmd+\` does on macOS, and Alt+Shift+\` its previous one.

![The app switcher](docs/app-switcher.webp)

</details>

<details>
<summary><b>Hot corners</b></summary>
<br>

Pushing the pointer into a corner of the main screen shows the desktop, opens Task View, Notifications, Quick Settings, Spotlight or Start, locks the PC, starts the screen saver or puts the display to sleep, whichever is set for that corner. Corners do nothing while a full-screen app or game is in front.

</details>

<details>
<summary><b>Shake to find the pointer</b></summary>
<br>

Shaking the mouse makes the pointer big for a moment, as on macOS, then puts it back as it was. It does nothing while you hold a mouse button, or while a full-screen app or game is in front.

</details>

<details>
<summary><b>Settings</b></summary>
<br>

The settings window looks like a macOS app, with traffic lights and a sidebar of pages in groups: General and Appearance; Desktop & Dock, Windows & Animations, Menu Bar and Spotlight; Shortcuts & Switcher and Hot Corners. Menu Bar lists what's in the bar, with a checkbox for each item that can be left out, and Clock Options… opens the clock's settings. The search field above the sidebar's pages (or Ctrl+F) finds any setting by its name or explanation, and a click on one shows its page with that row lit. It makes Limani light or dark or has it follow Windows' mode, picks the accent colour (macOS's colours or your Windows one) and the colour behind selected text, tints its window with your wallpaper's colour, sizes its sidebar, turns Glass on or off and makes it Clear or Tinted, has a click on the wallpaper show the desktop (off until you switch it on), sets the Dock's size and magnification, hides the Dock or the menu bar automatically (with how long the pointer waits at the edge and how fast the Dock slides in), chooses what a tap of the Windows key opens (Apps, Spotlight or the Start menu) and what each hot corner does, starts Limani at login, updates it, restarts it, puts every setting back to its default, saves them to a file or takes them from one, copies a report of them for when you ask for help, and uninstalls it.

![General settings](docs/settings-general.webp)

![Appearance settings](docs/settings-appearance.webp)

![Settings, on its Desktop & Dock page](docs/settings.webp)

![Windows & Animations settings](docs/settings-windows.webp)

![Menu bar settings](docs/settings-menu-bar.webp)

![Clock Options](docs/settings-clock.webp)

![Spotlight settings](docs/settings-spotlight.webp)

![Shortcuts and switcher settings](docs/settings-shortcuts.webp)

![Hot corner settings](docs/settings-corners.webp)

The same settings are kept in `%APPDATA%\Limani\settings.ini`, and changes apply as soon as the file is saved.

</details>

## Keyboard shortcuts

| Shortcut | What it does | Windows' own use |
|---|---|---|
| Windows key (tap) | Apps (or Spotlight or Start, in Settings) | Start |
| Win+S | Spotlight | Windows Search |
| Ctrl+Esc | Start | Start |
| Win+1…9, Win+0 | Open the Dock's apps | Open the taskbar's apps |
| Alt+Tab | The app switcher, when it's on | Windows' switcher |
| Alt+\`, Alt+Shift+\` | The front app's next or previous window | — |
| Win+H | Hide the app in front | Voice typing |
| Win+Alt+H | Hide every other app | — |
| Win+Shift+3, 4, 5 | Screenshots (with Ctrl: to the clipboard) | Win+Shift+3…5 opened taskbar apps 3 to 5 as new windows |
| Ctrl+Alt+Esc | Force Quit | — |
| Space (File Explorer) | Quick Look | — |
| Ctrl+1, Ctrl+2, Ctrl+4 (Spotlight) | Apps, files only, clipboard history | — |

Each of these has a switch in Settings, which gives the keys back to Windows (Ctrl+Esc is never taken, and Ctrl+1 only works inside Spotlight). While a full-screen game or video is in front, Limani leaves every key to Windows, except Ctrl+Alt+Esc for Force Quit.

## Questions

**How do I get the taskbar back?**<br>
Right-click an empty part of the Dock and choose **Quit Limani**. The taskbar is only hidden, so it comes straight back. It also comes back if Limani crashes: a second, sleeping `limani.exe` is there to see to it.

**Does it get in the way of games?**<br>
While a full-screen game or video is in front, Limani leaves every key to Windows, except Ctrl+Alt+Esc for Force Quit. Hot corners do nothing either.

**Does it work with more than one screen?**<br>
Yes. Each screen has its own menu bar, and the Dock moves to whichever screen you take the pointer to the Dock's edge of. Settings → Desktop & Dock can also keep it on one screen, or put it on every screen (while the Dock is set to hide automatically, it stays on one at a time).

**Is it heavy?**<br>
No. It uses about 25 MB of memory and close to 0% of the processor while idle.

**Something's broken. Where do I say so?**<br>
[Open an issue](https://github.com/ckagias/limani/issues/new/choose). In the meantime you can probably turn that feature off in Settings.

## Privacy

Limani runs entirely on your PC. It goes online only when you click **Check for Updates…** in Settings, to ask GitHub for the latest release and, if you agree, download it. Web searches from Spotlight open in your browser. What it keeps is in `%APPDATA%\Limani`: your settings, the Dock's order, what you've opened from Spotlight and Apps and how often (file and folder paths included, never what you typed; Settings › Spotlight can stop that and delete it), the list of files and folders Spotlight searches, so it has them the moment it opens, Recent Items, the Apps view's layout, the Notes widget's note, the outputs you've ticked as headphones, copies of the pictures you've chosen as icons, and your own "Show my taskbar on all displays" choice while Limani has it off, so it can be put back. The clipboard history stays in memory and is never written to disk.

## Known limitations

- An app that was already open when Limani started may have to be restarted before its badge or progress bar shows in the Dock. Discord shows a plain dot until then.
- Windows documents no way for other apps to switch Do Not Disturb. Limani uses the interface Windows' own settings use, so a Windows update may stop it working.
- Windows has no official way for a program to switch the sound output, so the Sound menu uses an undocumented one. If a Windows update breaks it, choosing a device opens Windows' Sound settings instead.
- Windows names the Wi-Fi networks around only to apps while Location is on. With it off, the Wi-Fi menu lists the networks saved on the PC and links to Location settings.
- While the genie plays for windows minimized from their title bar, Windows' own minimize animation is turned off, so windows restored some other way (such as with Alt+Tab) appear without one.
- Over a moving wallpaper the Dock's glass doesn't bend, and the see-through menu bar's text keeps its colour rather than following it.
- Quick Look takes Space in File Explorer's file list, so a name with a space in it can't be typed there to jump to a file.
- Office won't preview a file downloaded from the internet, in Quick Look or in File Explorer's preview pane. If you trust the file, tick **Unblock** in its Properties.
- Word and PowerPoint take a moment to start their previews in Quick Look.
- Quick Look shows SVGs without the text in them.
- Apps' own icons in the menu bar stay as Windows draws them for its own mode, so with Limani light and Windows dark (or the other way round) they can be hard to see.

## Building

You need [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```
git clone https://github.com/ckagias/limani.git
cd limani
cargo build --release
target\release\limani.exe
```

[CONTRIBUTING.md](CONTRIBUTING.md) explains how the code is laid out, and [CHANGELOG.md](CHANGELOG.md) lists what changed in each release.

## License

[MIT](LICENSE). macOS, Dock and Spotlight are Apple's names. Limani isn't affiliated with Apple or Microsoft.
