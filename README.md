<div align="center">

<img src="assets/limani.png" alt="" width="112">

# Limani

**A macOS-style Dock, menu bar and Spotlight for Windows 11**

[![Latest release](https://img.shields.io/github/v/release/ckagias/limani?label=release&color=0a84ff)](https://github.com/ckagias/limani/releases/latest)
[![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)](#install)
[![Written in Rust](https://img.shields.io/badge/Rust-CE422B?logo=rust&logoColor=white)](#building)
[![MIT license](https://img.shields.io/badge/license-MIT-34c759)](LICENSE)

### [Download for Windows 11](https://github.com/ckagias/limani/releases/latest)

[Website](https://ckagias.github.io/limani/) • [Tour](#tour) • [Features](#features) • [Install](#install) • [Shortcuts](#keyboard-shortcuts) • [Questions](#questions) • [Privacy](#privacy) • [Building](#building) • [Code signing policy](https://ckagias.github.io/limani/docs/code-signing-policy/)

<br>

<img src="docs/desktop.webp" alt="Limani on a Windows 11 desktop: the menu bar along the top, the Dock at the bottom" width="100%">

</div>

Limani takes the place of the Windows taskbar. You get a Dock that magnifies, a menu bar, Spotlight search, Notification Center, Quick Look and more, in one lightweight program that uses under 20 MB of memory when idle. It needs no administrator rights and only goes online when you check for updates.

*Limani (λιμάνι) is Greek for harbor. It's where you dock.*

## Tour

<table>
<tr>
<td width="33%" valign="top" align="center">
<img src="docs/menu-clip.webp" alt="The menu bar comes down and its menu opens" width="100%">
<br><b>Menu bar</b><br>
What's playing, your tray icons, Control Center and the clock.
</td>
<td width="33%" valign="top" align="center">
<img src="docs/control-center-clip.webp" alt="Control Center opening from the menu bar" width="100%">
<br><b>Control Center</b><br>
Wi-Fi, Bluetooth, brightness, volume and what's playing.
</td>
<td width="33%" valign="top" align="center">
<img src="docs/notification-center-clip.webp" alt="Notification Center opening from the clock" width="100%">
<br><b>Notification Center</b><br>
Widgets behind the clock.
</td>
</tr>
</table>

<br>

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
</table>

<br>

<div align="center">
<img src="docs/quick-look.webp" alt="Quick Look previewing a picture" width="480">
<br><b>Quick Look</b><br>
Select a file in File Explorer and press Space.
</div>

<br>

<div align="center">
<img src="docs/buddy.webp" alt="A Buddy, here the knight, on the Dock" width="600">
<br><b>Buddies and seasons</b><br>
A small pixel character can live on your Dock, and snow, leaves, petals or fireflies can fall over the screen.
</div>

## Features

- **[Dock](https://ckagias.github.io/limani/docs/dock/):** your taskbar's apps, live window previews, jump lists, badges, folder stacks, app groups, the genie effect, at the bottom or either side.
- **[Menu bar](https://ckagias.github.io/limani/docs/menu-bar/):** the app menu, Wi-Fi, sound, battery (Bluetooth devices too), keyboard language, Now Playing and your tray icons.
- **[Control Center](https://ckagias.github.io/limani/docs/control-center/) and [Notification Center](https://ckagias.github.io/limani/docs/notification-center/):** quick switches, sliders and widgets, both editable.
- **[Spotlight](https://ckagias.github.io/limani/docs/spotlight/):** apps, settings, files and sums, with [clipboard history](https://ckagias.github.io/limani/docs/clipboard-history/) on Ctrl+4.
- **[Apps](https://ckagias.github.io/limani/docs/apps/):** tap the Windows key for everything installed, A to Z or by category.
- **[Quick Look](https://ckagias.github.io/limani/docs/quick-look/):** pictures, PDFs, text, zips, Office files and media without opening them.
- **[Screenshots](https://ckagias.github.io/limani/docs/screenshots/):** Win+Shift+3, 4 and 5, as on a Mac.
- **[More from the Mac](https://ckagias.github.io/limani/docs/settings/):** an Alt+Tab with one icon per app, hot corners and shake to find the pointer.
- **Your way:** Liquid Glass, light or dark, accent colors, more than one screen, and a switch for every shortcut.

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

**Is it heavy?**<br>
No. It uses under 20 MB of memory and close to 0% of the processor while idle.

**Something's broken. Where do I say so?**<br>
[Open an issue](https://github.com/ckagias/limani/issues/new/choose). In the meantime you can probably turn that feature off in Settings.

## Privacy

Limani runs entirely on your PC. It goes online only when you click **Check for Updates…** in Settings, to ask GitHub for the latest release and, if you agree, download it. Web searches from Spotlight open in your browser.

What it keeps is in `%APPDATA%\Limani`:

- Your settings and the Dock's order.
- What you've opened from Spotlight and Apps and how often (file and folder paths included, never what you typed). Settings › Spotlight can stop that and delete it.
- The list of files and folders Spotlight searches, so it has them the moment it opens.
- Recent Items and the Apps view's layout.
- The Notes widget's note.
- The outputs you've ticked as headphones.
- Copies of the pictures you've chosen as icons.
- Your own "Show my taskbar on all displays" choice while Limani has it off, so it can be put back.

The clipboard history stays in memory and is never written to disk.

## Known limitations

- Do Not Disturb and switching the sound output use interfaces Windows doesn't document, so a Windows update may stop them working.
- With Windows' Location off, the Wi-Fi menu lists only the networks saved on the PC.
- Quick Look takes Space in File Explorer's file list, so a name with a space in it can't be typed there to jump to a file.

[All known limitations](https://ckagias.github.io/limani/docs/known-limitations/)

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
