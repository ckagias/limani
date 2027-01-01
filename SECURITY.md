# Security

## Reporting a vulnerability

**Please don't open a public issue.** [Report it privately on GitHub](https://github.com/ckagias/limani/security/advisories/new) instead, where only you and the maintainer can see it.

It helps to include:

- What someone could do with it
- The steps to reproduce it
- Your Windows version, and Limani's (right-click `limani.exe` → Properties → Details)
- Any logs or example code

You'll get a reply as soon as possible, and news as the fix comes along. Once it's out, the release notes will credit you, unless you'd rather they didn't.

## Supported versions

| Version | Security fixes |
|---|---|
| The [latest release](https://github.com/ckagias/limani/releases/latest) | Yes |
| Anything older | No, please update |

## What Limani can see

Replacing the taskbar takes more access than most apps need. This is what Limani uses it for:

| Access | Why | Where it goes |
|---|---|---|
| Key presses | To catch its own shortcuts, such as Win+S | Nowhere: keys that aren't shortcuts are passed on and not kept |
| Left mouse clicks | Click wallpaper to show desktop, only while it's switched on | Where the button went down and up, not kept |
| Text you copy | Clipboard history (Ctrl+4 in Spotlight) | Memory only, until Limani quits. Text that apps mark as private is left out |
| What you open from Spotlight and Apps | To list what you open most first | `%APPDATA%\Limani\spotlight.txt`: each app, setting, file or folder and how often, never what you typed. Settings › Spotlight can stop that and delete what is kept |
| The names of files and folders in the folders Spotlight searches | So Spotlight finds them the moment it opens | `%APPDATA%\Limani\search-index.txt`: their names and places, never what is inside them. It is rewritten when a folder changes |
| Your open windows | The Dock, window previews and the app switcher | Stays in Limani |
| Pictures of your wallpaper, and of what's behind a panel as it opens | Glass, which bends them at the panel's edges | Memory only, while they're needed |
| Your wallpaper's file | The small pictures of the screen in Settings | Memory only, while Settings is open; a short-lived copy of Limani reads it |
| A report of your settings | Copy under Settings › General, to paste when asking for help | The clipboard, only when you press it. The Limani and Windows versions, the screens and the settings; no name or folder of yours |
| Pictures of windows you minimize | The genie effect, if you turn it on | Memory only, until Limani quits at the latest |
| The sound the PC plays | The music visualizer in the menu bar, off until you switch it on, only while something plays and its bars show | Memory only, never kept or sent |
| Your IP address on the cable | The Ethernet menu, while it is open | Stays in Limani |
| Wi-Fi network names | The menu bar, Control Center and the Wi-Fi menu | Stays in Limani |
| Paired Bluetooth devices' names | The Bluetooth menu, only while its menu bar item is switched on | Stays in Limani |
| Your account's name | Beside Log Out in the system menu | Stays in Limani |
| Tray icons | The menu bar, by standing in for the taskbar | Passed on to Windows unchanged |

Limani goes online only when you click **Check for Updates…** in Settings or, if you turn on **Check for updates automatically**, when you open Settings (at most once a day). Either way it talks only to GitHub, over HTTPS. Before it runs an update, it checks that the file's SHA-256 is the one GitHub lists. Limani runs without administrator rights, and doesn't inject code into other programs. The [README](README.md#privacy) lists what it saves on your PC.

## Checking a download

Limani isn't signed, which is why Windows warns about it. From 0.9.3 on, GitHub builds each release from the code in this repository, using [this workflow](.github/workflows/release.yml).

To check that your download is the same file, compare its SHA-256 with the one listed beside it on the [release page](https://github.com/ckagias/limani/releases/latest). In PowerShell:

```powershell
Get-FileHash .\limani-0.9.22-setup.exe
```

## Scope

In scope is anything that lets another program, a file or a web page use Limani to do something it otherwise couldn't, such as:

- Running a program or command you didn't choose
- Getting Quick Look, Spotlight or a Dock stack to open a file you didn't ask for
- Reading the clipboard history or your key presses through Limani
- Making the update button install anything but a Limani release
- Making the installer or uninstaller replace or delete anything that isn't Limani's

Problems in Windows, or in the previewers Quick Look uses, belong with their makers. So do problems in the Rust crates Limani depends on.
