---
title: Known limitations
description: "What does not work, and why."
---

## Dock and menu bar

- An app that was already open when Limani started may have to be restarted before its badge or progress bar shows in the Dock. Discord shows a plain dot until then.
- Apps' own icons in the menu bar stay as Windows draws them for its own mode, so with Limani light and Windows dark (or the other way round) they can be hard to see.
- Over a moving wallpaper the Dock's glass doesn't bend, and the see-through menu bar's text keeps its colour rather than following it.
- While the genie plays for windows minimized from their title bar, Windows' own minimize animation is turned off, so windows restored some other way (such as with Alt+Tab) appear without one.

## Where Windows has no official way

- Windows documents no way for other apps to switch Do Not Disturb. Limani uses the interface Windows' own settings use, so a Windows update may stop it working.
- There is no official way for a program to switch the sound output, so the Sound menu uses an undocumented one. If a Windows update breaks it, choosing a device opens Windows' Sound settings instead.
- Windows names the Wi-Fi networks around only to apps while Location is on. With it off, the Wi-Fi menu lists the networks saved on the PC and links to Location settings.

## Quick Look

- It takes Space in File Explorer's file list, so a name with a space in it can't be typed there to jump to a file.
- Office won't preview a file downloaded from the internet, in Quick Look or in File Explorer's preview pane. If you trust the file, tick **Unblock** in its Properties.
- Word and PowerPoint take a moment to start their previews.
- SVGs show without the text in them.
