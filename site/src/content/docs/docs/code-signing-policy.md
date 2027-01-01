---
title: Code signing policy
description: "Who builds and approves Limani's releases, what it sends, and what it changes."
---

## Signing

Limani's releases aren't signed yet. GitHub Actions builds a release from the [public source](https://github.com/ckagias/limani) when its version is tagged, using [release.yml](https://github.com/ckagias/limani/blob/main/.github/workflows/release.yml).

## Team

| Role | What it means | Members |
|---|---|---|
| Committers and reviewers | Change the source, and review changes from anyone else | [ckagias](https://github.com/ckagias) |
| Approvers | Approve each release before it is signed | [ckagias](https://github.com/ckagias) |

## Privacy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Limani goes online only to ask GitHub for the latest release, when you click **Check for Updates…** or, with **Check for updates automatically** on, when you open Settings. It downloads an update only if you agree. [GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) covers that request. Web searches from Spotlight open in your browser. [Privacy](../privacy/) lists what Limani keeps on your PC.

## What it changes in Windows

- It hides the taskbar while it runs, and brings it back when you quit.
- It takes the Windows key, Win+S and other [shortcuts](../shortcuts/). Settings can turn each one off.
- It opens when you sign in. Settings can turn that off.
- If you have the Dock hide automatically, it turns on Windows' own taskbar auto-hide, and puts your own choice back when you quit or uninstall.
- While it runs, it turns off Windows' **Show my taskbar on all displays**, and puts your choice back.
- It reserves room on the screen for the Dock and menu bar, so windows fit around them.
- While the genie effect is on, it turns off Windows' own minimize animation.
- Controls such as **Dark Mode** and **Nearby Sharing** change that Windows setting when you click them.
- With [Find the pointer](../find-the-pointer/) on, shaking the mouse enlarges the pointer for a moment.
- The setup file adds Limani to the Start menu and to **Installed apps**.

It needs no administrator rights and installs no drivers or services.

## Uninstall

Use **Installed apps** in Windows, **Uninstall…** in Limani Settings, or the setup file. Each brings the taskbar back and removes Limani, and asks whether to keep your settings or remove everything. [Update and uninstall](../update-uninstall/) has the details.
