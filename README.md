<div align="center">

<img src="assets/limani.png" alt="" width="112">

# Limani

**A macOS-style Dock, menu bar and Spotlight for Windows 11**

[![Latest release](https://img.shields.io/github/v/release/ckagias/limani?label=release&color=0a84ff)](https://github.com/ckagias/limani/releases/latest)
[![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)](#install)
[![Written in Rust](https://img.shields.io/badge/Rust-CE422B?logo=rust&logoColor=white)](#building-from-source)
[![MIT license](https://img.shields.io/badge/license-MIT-34c759)](LICENSE)

### [Download for Windows 11](https://github.com/ckagias/limani/releases/latest)

[Website](https://ckagias.github.io/limani/) • [Tour](#tour) • [Features](#features) • [Install](#install) • [Shortcuts](#keyboard-shortcuts) • [Privacy](#privacy) • [Contributing](#contributing) • [Documentation](https://ckagias.github.io/limani/docs/)

<br>

<img src="docs/desktop.webp" alt="Limani on a Windows 11 desktop: the menu bar along the top, the Dock at the bottom" width="100%">

</div>

Limani takes the place of the Windows taskbar, in one lightweight program that uses under 20 MB of memory when idle. It needs no administrator rights and only goes online to check for updates.

*Limani (λιμάνι) is Greek for harbor. It's where you dock.*

## Tour

<table>
<tr>
<td width="50%" valign="top" align="center">
<img src="docs/dock-clip.webp" alt="A window pouring into its Dock icon and back out, with the icons magnified under the pointer" width="100%">
<br><b>Dock</b><br>
Icons magnify under the pointer, and minimized windows can pour into them.
</td>
<td width="50%" valign="top" align="center">
<img src="docs/quick-look-clip.webp" alt="Quick Look opening a picture, a text file and a zip from File Explorer" width="100%">
<br><b>Quick Look</b><br>
Select a file in File Explorer and press Space to see it without opening it.
</td>
</tr>
</table>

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
A calendar, a clock, disk space, CPU and memory.
</td>
</tr>
</table>

## Features

- **[Dock](https://ckagias.github.io/limani/docs/dock/):** your taskbar's apps, live window previews, jump lists, badges, folder stacks, app groups and the genie effect, at the bottom or either side.
- **[Menu bar](https://ckagias.github.io/limani/docs/menu-bar/):** the app menu, Wi-Fi, sound, battery (Bluetooth devices too), keyboard language, Now Playing and your tray icons.
- **[Control Center](https://ckagias.github.io/limani/docs/control-center/) and [Notification Center](https://ckagias.github.io/limani/docs/notification-center/):** quick switches, sliders and widgets, both editable.
- **[Spotlight](https://ckagias.github.io/limani/docs/spotlight/):** apps, settings, files and sums, with [clipboard history](https://ckagias.github.io/limani/docs/clipboard-history/) on Ctrl+4.
- **[Apps](https://ckagias.github.io/limani/docs/apps/):** tap the Windows key for everything installed, A to Z or by category.
- **[Quick Look](https://ckagias.github.io/limani/docs/quick-look/):** pictures, PDFs, text, zips, Office files and media without opening them.
- **[Screenshots](https://ckagias.github.io/limani/docs/screenshots/):** Win+Shift+3, 4 and 5, as on a Mac.
- **[App switcher](https://ckagias.github.io/limani/docs/app-switcher/):** an Alt+Tab with one icon per app.
- **[Hot corners](https://ckagias.github.io/limani/docs/hot-corners/) and [shake to find the pointer](https://ckagias.github.io/limani/docs/find-the-pointer/).**
- **[Buddies](https://ckagias.github.io/limani/docs/buddy/) and [seasons](https://ckagias.github.io/limani/docs/seasons/):** a small pixel character on your Dock, and snow, leaves, petals or fireflies over the screen.
- **Appearance:** [Liquid Glass](https://ckagias.github.io/limani/docs/glass/), light or dark, accent colors and more than one screen.

## Install

You need Windows 11 on an x64 PC.

1. Download the **setup file** from the [latest release](https://github.com/ckagias/limani/releases/latest) and run it.
2. Windows may warn you, because Limani isn't signed. Click **More info**, then **Run anyway**.
3. Click **Install**. The taskbar hides, and the Dock takes its place; the menu bar comes down when the pointer reaches the top of the screen.

Or install it with winget: `winget install ckagias.Limani`.

Limani opens when you sign in; **Limani Settings**, in the menu at the top left, can change that.

**To get the taskbar back,** right-click an empty part of the Dock and choose **Quit Limani**. The taskbar is only hidden, so it comes straight back. It also comes back if Limani crashes: a second, sleeping `limani.exe` is there to see to it.

<details>
<summary>Use it without installing</summary>
<br>

Download the zip from the [latest release](https://github.com/ckagias/limani/releases/latest) instead, unzip it anywhere and run `limani.exe`.

</details>

<details>
<summary>Update</summary>
<br>

In Limani Settings, click **Check for Updates…** under General. If there's a newer version, **Update** downloads and installs it, and your settings stay. If you use the zip, it takes you to the download instead. To be told about a new version, turn on **Check for updates automatically** there.

</details>

<details>
<summary>Uninstall</summary>
<br>

Any of these works. Each asks whether to keep your settings and notes or remove everything, then brings the taskbar back:

- In Windows Settings → Apps → Installed apps, uninstall **Limani** (if you used the setup file).
- In Limani Settings, click **Uninstall…** under General.
- Run the setup file again and click **Uninstall Limani**. This also removes a copy that was only unzipped, if it's running or opens at login.

</details>

## Keyboard shortcuts

| Shortcut | What it does |
|---|---|
| Windows key (tap) | Apps (or Spotlight or Start, in Settings) |
| Win+S | Spotlight |
| Space (File Explorer) | Quick Look |
| Alt+\` | The front app's next window |
| Ctrl+Alt+Esc | Force Quit |
| Win+Shift+D | Limani Settings |

<details>
<summary>More shortcuts</summary>
<br>

| Shortcut | What it does |
|---|---|
| Alt+Tab | The app switcher, when it's on |
| Alt+Shift+\` | The front app's previous window |
| Win+1…9, Win+0 | Open the Dock's apps |
| Win+H | Hide the app in front |
| Win+Alt+H | Hide every other app |
| Win+Shift+3, 4, 5 | Screenshots (with Ctrl: to the clipboard) |
| Ctrl+1, Ctrl+2, Ctrl+4 (in Spotlight) | Apps, files only, clipboard history |

</details>

The shortcuts Limani takes each have a switch or a choice in Settings. While a full-screen game or video is in front, Limani leaves every key to Windows, except Ctrl+Alt+Esc for Force Quit, and hot corners do nothing. [All shortcuts](https://ckagias.github.io/limani/docs/shortcuts/).

## Privacy

Limani runs entirely on your PC. It goes online only to ask GitHub for the latest release, when you click **Check for Updates…** in Settings or, with **Check for updates automatically** on, when you open Settings. It downloads an update only if you agree. Web searches from Spotlight open in your browser. The clipboard history stays in memory and is never written to disk.

<details>
<summary>What it keeps on your PC</summary>
<br>

In `%APPDATA%\Limani`:

- Your settings and the Dock's order.
- What you've opened from Spotlight and Apps and how often (file and folder paths included, never what you typed). Settings › Spotlight can stop that and delete it.
- The list of files and folders Spotlight searches, so it has them the moment it opens.
- Recent Items and the Apps view's layout.
- The Notes widget's note.
- The outputs you've ticked as headphones.
- The last version whose news you've seen.
- When Limani last checked for updates, and the version it found.
- Copies of the pictures you've chosen as icons.
- Your own "Show my taskbar on all displays" choice while Limani has it off, so it can be put back.
- Your own taskbar auto-hide choice once Limani has changed it, so it can be put back.

</details>

## Known limitations

- Do Not Disturb and switching the sound output use interfaces Windows doesn't document, so a Windows update may stop them working.
- With Windows' Location off, the Wi-Fi menu lists only the networks saved on the PC.
- Quick Look takes Space in File Explorer's file list, so a name with a space in it can't be typed there to jump to a file.

[All known limitations](https://ckagias.github.io/limani/docs/known-limitations/)

## Building from source

You need [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```
git clone https://github.com/ckagias/limani.git
cd limani
cargo build --release
target\release\limani.exe
```

## Contributing

Bug reports and ideas are welcome: [open an issue](https://github.com/ckagias/limani/issues/new/choose). If something's broken, you can probably turn that feature off in Settings in the meantime.

[CONTRIBUTING.md](CONTRIBUTING.md) explains how the code is laid out and how to send a pull request, and [CHANGELOG.md](CHANGELOG.md) lists what changed in each release.

## Security

Please report a vulnerability privately, as [SECURITY.md](SECURITY.md) describes.

## License

[MIT](LICENSE). macOS, Dock and Spotlight are Apple's names. Limani isn't affiliated with Apple or Microsoft.

[Code signing policy](https://ckagias.github.io/limani/docs/code-signing-policy/)
