# Changelog

All notable changes to this project will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.22] - 2027-01-01

A new look for Settings, and more Buddies to make your own. Win+Shift+D opens Settings, and Limani can be installed with winget.

### Added

- **Check for updates automatically**, under General in Limani Settings, off until you turn it on. Opening Settings then asks GitHub for the latest version, at most once a day, and says **Update Available** above the sidebar's pages when there is one. Nothing is downloaded or installed until you choose to.
- **Win+Shift+D opens Limani Settings** from anywhere, with a switch under Shortcuts & Switcher. Over a full-screen game or video the keys stay Windows' own.
- Limani can be installed with winget, by running `winget install ckagias.Limani`.
- Fourteen more Buddies: Dracula, Little Red Riding Hood, an otter, an axolotl, a robot, a baby dragon, a hooded statue, a mimic, a Cerberus pup, an anglerfish, a pocket reaper, a deep diver, a raven and a headless horseman.
- **Make the Buddy your own**, on its page in Limani Settings: give its outfit or fur one of eight colors, and a crown, cap, sunglasses, headphones, scarf or bow, with a preview of it strolling along a Dock. Buddies with a hat of their own take only the sunglasses and the scarf.

### Changed

- Limani Settings has a new look. The sidebar floats as a rounded panel, with the harbor Limani is named for at its foot and your Buddy on the quay; cards and buttons are rounder; General opens on a picture of the harbor with the version and the update check; and on the Buddy's page the Buddy strolls a Dock by the water.
- The Buddy has its own page in Limani Settings, under Appearance in the sidebar, where its picker was on the Appearance page itself.
- The shiba Buddy is now a capybara. If you had the shiba, you get the capybara.
- The knight Buddy is redrawn, in charred armor with a glowing visor and a burning sword.
- The other eleven Buddies from before are redrawn with more detail, and the gull now wears a sailor's cap.

## [0.9.21] - 2026-12-31

Fixes across the Dock, the menu bar, Spotlight and Quick Look. Uninstalling now asks what to keep, and Settings shows what's new after an update.

### Added

- After an update, Limani Settings shows what's new the next time you open it, once.

### Changed

- Uninstalling asks whether to keep your settings or remove everything, where it deleted the settings without asking and left your note behind.

### Fixed

- Spotlight's calculator reads a mark between thousands as that, so 1,000*3 is no longer 3, adds or takes a percentage of the number before it (50+24% is 62), and works out a power before its minus sign (-2^2 is -4).
- Spotlight keeps the result picked with the arrows or the pointer when more results come in, so it no longer opens another one.
- Clipboard history keeps long copies whole, where one over 10,000 characters was cut and pasted back cut. It holds 2 MB of text at most, and leaves out a copy bigger than that.
- Search finds Greek names without their accents and with either sigma, in Spotlight, the Apps view and clipboard history.
- Quick Look shows the names in an older zip in Windows' own code page, so Greek ones are no longer garbled on a Greek PC.
- Alt+F4 puts Spotlight, Apps and the screenshot crosshair away, where Spotlight then didn't open again until Limani restarted.
- The first tap of the Windows key after locking with Win+L opens what it is set to, not Windows' Start.
- A click with the pointer against the screen edge works on the Dock's icon above it.
- Music playing no longer pushes tray icons off the menu bar: Now Playing shortens its title to leave them room, or stays away.
- Changing the display scale in Windows resizes the Dock and the menu bar right away, where they kept their old size.
- Dock icons all come out at their full size, where at some sizes, as 40 pixels at 100%, many apps' were drawn smaller than the rest.
- Letting go over another icon after pressing Downloads, the Bin or a minimized window's tile in the Dock opens nothing, where it opened that other icon.
- Space opens Quick Look on a file on the desktop, where nothing happened.
- A Quick Look window you've moved stays where you put it as you go from file to file, in place of jumping back to the centre.
- The Display menu's brightness sliders have suns at their ends, where they had speakers.
- The menu bar's clock is right as soon as the PC wakes or the time is changed, where it could be up to a minute late.
- Restore Defaults also puts the usual icon back on the menu bar, where one you had picked stayed.
- Task Manager, and other apps running as administrator, minimize and come back from the Dock, where a click did nothing.
- With Location off, the Wi-Fi menu no longer shows every saved network at full strength: only the one in use shows its signal.
- Quick Look wraps long lines of a text file onto the next, where they were cut off with an ellipsis.
- Limani says when a change to the settings couldn't be saved, where the setting just flipped back.
- A timer ending with a menu or Control Center open closes it before the alert, where it stayed stuck behind.
- Choosing a menu bar icon that can't be used now says so, where nothing happened.
- Alt+Tab goes back to the app you used last, where a window kept always on top put the wrong one there.
- With Show windows from other desktops off, an app on another desktop is no longer counted as closed and listed with the recent apps.
- Quitting or uninstalling Limani puts Windows' taskbar auto-hide back as you had it, where a Dock set to hide left the taskbar hiding itself.
- An install that fails starts the Limani you had running again, and uninstalling deletes limani.exe however long its last message stays open.

## [0.9.20] - 2026-12-26

### Added

- Settings › Appearance › Seasons: Show over, Everything or Desktop and small windows. With the second, which it starts with, the effect goes while a window is maximized or windows fill the Dock's screen between them, and comes back after, so it falls over the desktop and smaller windows only. A full-screen app keeps it away with either. It counts while Only when I'm away is off, and is dim otherwise.
- The Buddy reacts to more. Clicked on the Dock, it sends a small pixel heart up from its head as it hops with its happy face, and clicked five times quickly it gets dizzy. It hops with a lightning bolt as the charger is plugged in, looks worn and sweats now and then on a low battery, bops with a note now and then while music plays, naps under a Zzz, and naps more often and longer from 11 at night to 6 in the morning. It jumps with a ! when a timer ends, and hops with one when an app bounces for your attention. Its stroll along the menu bar now goes all the way to the first item in its way, and back. On the menu bar there is no room for pictures over its head, so there it only hops and changes its face.
- A battery menu, as on macOS: clicking the menu bar's battery shows the charge, whether the PC runs on its battery or the power adapter and whether it is charging, the time remaining when Windows has an estimate, the charge of connected Bluetooth devices that tell it (with Bluetooth device battery on), and Battery Settings. It opens in place of Control Center or Windows' Quick Settings.

### Fixed

- Control Center has a brightness slider for a laptop's own screen, which was missing.

## [0.9.19] - 2026-12-23

### Fixed

- Limani starts on a PC without Microsoft's Visual C++ Redistributable: the part of it that Limani needs is now built into the program.
- With the menu bar or the Dock set to hide over maximized apps, opening a smaller window on top of a maximized one no longer brings them back.

## [0.9.18] - 2026-12-22

### Added

- Settings › Desktop & Dock: a picture of the screen at the top shows the Dock as it is set up, and changes as you move the Size and Magnification sliders, pick a side, or turn on indicators, badges, recent apps, the Start button, Apps, Downloads and the Recycle Bin.
- Settings › Menu Bar: Show menu bar background is picked from two pictures, See-Through or Blurred, in place of a switch. It is dim without glass, as before.
- Settings › Menu Bar: the Music visualizer row shows a small Now Playing item beside its switch, with the bars when it is on and the play mark when it is off.
- Settings: six more rows show a small picture beside their switch of what it does, drawn as it is set now: Show the percentage (a battery, with 87% beside it when on), Shake the mouse to find the pointer (the pointer, grown and blurred when on), Animate opening applications and Bounce apps that need your attention (an icon that hops off the ground, the second with a badge), Glass (colours seen through a window when on, a solid one when off), and Tint window background with wallpaper color (a window that takes the wallpaper's hue).
- Settings › Hot Corners shows one picture of the screen with a pop-up in each of its four corners, saying what that corner does, in place of four rows: click a corner's pop-up to change it. A line says what a hot corner is.
- Settings › Appearance: the text highlight color is a row of dots, Automatic first (the accent's own) and then each colour, as the accent's already was, in place of a pop-up menu.
- Settings › Menu Bar › Clock Options: a preview at the top shows how the clock reads in the menu bar, and follows the switches under it, counting the seconds while Show seconds is on.
- A music visualizer for the menu bar's Now Playing item: four slim bars after the title that rise and fall with the music, bass to treble, in place of the pause mark while it plays (a triangle returns when it's paused, and the item keeps its width). It listens to what the PC plays through Windows' loopback, only while something plays and the bar shows, and keeps none of it. Settings › Menu Bar has a Music visualizer switch under Now Playing; it starts off.
- A Buddy: a small pixel character that lives on the Dock, as a mascot. It walks along the Dock, blinks, naps, hops when you hover over it or click it, steps aside when the pointer enters the Dock and comes back after, and now and then, while the menu bar is in sight, takes a stroll along it. On a Dock down the left or right side it sits on the top end of the bar instead, and keeps away while the bar is out of sight or has no room above it. There are thirteen to choose from: knight, wizard, Santa, elf, gull, cat, turtle, shiba, bunny, penguin, ghost, frog and octopus. Settings › Appearance has a row of pictures to pick one from, or Off, which it is to begin with.
- A season effect: snow falls over the screen the Dock is on, in front of your windows, and settles on top of them and on the Dock, in drifts that grow slowly and slump down at the ends. Move the pointer quickly through a drift and the snow flies off in a spray; moving, closing or minimizing a window drops the snow on it. Windows hide the drifts behind them, a window that fills the screen top gets none, and the Dock only gets snow along the bottom of the screen. The snow is a small picture for each flake that Windows' compositor moves, at the screen's refresh rate, and the window it lives in lets the pointer through and is left out of screenshots. It stays away while a full-screen app is in front, while the PC is locked and while battery saver is on, and everything it uses is let go when it ends. It is picked in Settings › Appearance › Seasons from pictures: Off, which it is to begin with, Auto, which follows the date, or one of the four seasons. Only when I'm away, on to begin with, starts it after two minutes without the keyboard or mouse and ends it at the first touch; off, it stays while you work.
- Autumn leaves, a second season effect: leaves in orange, red, yellow, brown and olive drift down over the screen, rocking and turning as they fall, and lie in a ragged litter along the tops of your windows and the Dock, which the pointer sweeps away in a spray as it does snow. They fall slower and further apart than snow does and the litter is lower.
- Spring petals, a third season effect: notched blossom petals in pinks and near-white float down more slowly than leaves, swaying wider and turning, and settle in a thin litter along the tops of your windows and the Dock, which the pointer sweeps away.
- Summer fireflies, a fourth season effect: small warm lights wander the screen and blink, and dart away from the pointer when it moves fast among them. They settle on nothing.
- Settings › Appearance: Liquid Glass, Clear or Tinted, as two pictures to pick from, as in System Settings. Tinted makes the glass more solid, so words on it read more easily. Clear, the default, looks as before. The see-through menu bar and the flat glass of panels over apps are the same in both. It is dim while Glass is off.
- Settings › Desktop & Dock and Windows & Animations: the Dock's position, the animation a window minimizes with and when hovering an app shows its windows are picked from small pictures of the screen, not from pop-up menus. Nothing about how they work changed.
- Settings › General: a Restore Defaults button puts every setting back as it was when Limani was new, after asking. The apps in your Dock, your notes and your own pictures stay. It is dim while everything is already at its default.
- Settings › Desktop & Dock and Menu Bar: when the Dock and the menu bar keep out of the way is picked from pictures, Always Visible, Automatic or Over Maximized Apps, one row for each, in place of the switches. The two no longer share the Over Maximized switch: the Dock and the menu bar each keep their own, and a settings file from before copies the old one to both, Automatic for the Dock is still Windows' own taskbar auto-hide, as before. Automatic for the menu bar, which it starts with, now keeps it away on the desktop too, as the Dock's does, until the pointer reaches the top of the screen; it used to show on the desktop and hide only over apps. With the settings as they come, the bar is therefore no longer on the desktop: pick Always Visible to keep it there.
- Settings › Desktop & Dock: Show the Dock on is picked from three pictures of two screens, Follows the Pointer, Every Screen or One Screen, in place of a pop-up menu. A Screen row under it, which shows only for One Screen, picks which: Main, Second or Third. Choosing One Screen keeps the screen the Dock was already fixed to, or takes the main one. Both are dim with only one screen, as before.
- Settings: Open stacks as, Sidebar icon size, what the Windows key opens, which screen the Dock stays on and when each extra menu bar item shows are a row of segments with every choice in view, one click each, in place of pop-up menus. An unticked menu bar item's segments wait dimmed for its box, as before.
- Settings: the chosen picture has a tick badge on its corner as well as the ring, for Appearance, Liquid Glass and each choice picked from pictures of the screen.
- Settings › Desktop & Dock: the two cards without a heading are called Position & Minimizing and Behavior.
- Settings: the pictures of the screen in Desktop & Dock, Windows & Animations and Menu Bar are drawn over your own wallpaper while Settings is open, in place of a blue gradient. A copy of Limani reads it and ends at once, so the Dock keeps none of what Windows loads for it; it is let go when Settings closes. With no picture as the wallpaper (a plain colour) the gradient stays. Changing the wallpaper while Settings is open changes the pictures, and a wallpaper kept without a file name's extension, as Windows Spotlight's is, is read too.
- Settings › General: a Backup & Support card. Export Settings saves your settings to a file you choose, Import Settings takes them from one (after asking, and only a file that holds Limani's settings), and Copy puts a report on the clipboard to paste when asking for help: the Limani and Windows versions, the screens and the settings, with no name or folder of yours in it. The file dialogs open in a short-lived copy of Limani, like the other pickers. Their alerts show Limani's own icon.
- The pointer is a hand over the buttons of Limani's pop-up windows (Shut Down, Restart, Log Out, Uninstall and the other alerts, About This PC and Force Quit), as it already is over the rest of Limani.

### Changed

- Quick Look looks like macOS's: no traffic lights, rounded corners, and a slim strip on top with the file's name. A close button shows in it while the pointer is over the window, and a double-click on the strip goes full screen and back. The window opens centred at a size that suits the file, a picture at its own proportions, a PDF at the height of its page, a small card with the icon for a file with nothing to preview, and keeps the size you give it once you drag an edge. The card has the icon above the name, kind, size and date.
- Quick Look shows `.txt`, `.csv`, `.log` and similar files in its own dark text view, which reads only the start of a big file, in place of Windows' white previewer.
- Settings is tidied so the same kind of thing looks the same everywhere. Rows of pictures (Dock position, minimizing, hiding, Show the Dock on, window previews, the menu bar's background) stand under their name when the window is too narrow for both, in place of cutting the name short. Cards are titled in Title Case, and Switching & Tools, Windows & Sidebar and Corner Actions replace three vaguer or repeated titles. Menu bar icon moved into the first Menu Bar card and Run as administrator into the Spotlight history card, ending two cards with one row each; Spotlight lists Search Results first. On Desktop & Dock, indicators sit with the badges under Icons, recent apps with Show the Apps button, and Click wallpaper to show desktop under Behavior. Renamed: Accent color, Glass effects, Menu bar background, Show the Apps button, Show recent apps in the Dock, Show delay, Slide-in time, Windows key. Liquid Glass hangs under Glass effects and folds away without it, and Search the web with does the same under Web search. The Timer has just its box, in place of a one-choice control. Restore Defaults says so while every setting is already at its default. The Liquid Glass and Uninstall notes are gone, Delete Search History is Delete…, and Page Up, Page Down, Home and End scroll a page. More words find rows (trash, startup, alt tab, snip, kill, zoom and others). The Clock Options preview is drawn as the menu bar over the sky, and the pictures beside switches share one width, with the bounce ones showing its springing. The rows under In the Dock and Icons on Desktop & Dock have an icon tile in front, as the menu bar items do, in place of the Group apps picture and the notes under Group apps and Show badges on icons, and so does every row on Shortcuts & Switcher. Names, buttons and segment names in Settings stand level with the icon, switch or control beside them (they sat about a point low), and on rows with a line under the name the icon and the switch or button are level with both lines.

### Fixed

- The Dock keeps moving while About This PC is open.
- With an app from a Dock group in front, Alt+click on another icon hides that app alone.
- With a stack or group open, one click on another Dock icon closes it and opens that icon.
- A timer's sound comes on time even while another alert is open.
- The Dock still slides in, animates and restores minimized windows while an alert or the Force Quit window is open. It used to stand still until that was closed.
- Shutting down or logging off with Limani running puts back Windows' taskbar on the other screens.
- Double-clicking a Dock icon of an app that isn't running starts one copy of it, not two.
- A timer that ends while another alert is waiting for an answer says so once that one is answered, instead of only making its sound.
- Clicking the icon of an open stack or group closes it. It used to close and open again.
- An alert that appears while a menu or panel is open, such as a timer ending, can be clicked: the clicks used to go to what was underneath.
- With an app from a Dock group in front, Quit, Force Quit, Hide and Alt+` act on that app alone, and the menu bar shows its name. They used to take every app in the group.
- Switching the Dock from Automatic to Always Visible or Over Maximized Apps in Settings no longer holds the Dock up for about a third of a second, and the Windows taskbar no longer shows for half a second behind it while it settles. The Dock now takes its place in about 0.4 seconds, not 1.2.
- Word, Excel or PowerPoint no longer stays running after Quick Look previews one of their files. It used to stay until you closed it yourself when the preview was left for another file, failed, or Limani quit. A file downloaded from the internet, which Office refuses to preview, no longer starts the app at all and shows the card with its explanation.
- Quick Look keeps less in memory: a big photo is kept at the size of the screen, not 4096 pixels (a 12000 by 9000 photo took 65 MB more than the Dock's usual, and now 12 MB), and the frames of a long GIF are kept smaller past 96 MB (300 frames of 640 by 480 took 355 MB).

## [0.9.17] - 2026-12-20

### Changed

- Settings › Shortcuts & Switcher now holds every shortcut, in a Launch card (Spotlight's Win+S, the Windows key, the extra shortcut, Ctrl+4 clipboard history, Win+1 to 9) and a Switching and other card. They were spread over Spotlight and Dock. The key combinations moved from the names into the explanations.
- Settings: the shake-to-find pointer moved to Windows & Animations, with the other animations.
- Settings: a row that depends on another switch hangs under it and folds away with it (peek under window previews, the menu bar on every screen under the menu bar). A row that needs something this PC lacks stays, dimmed, and says what: Show the Dock on and the menu bar on every screen need a second screen, and Glass needs Windows' Transparency effects.
- Settings › Menu Bar: the battery's percentage sits under the Battery item, and the tray arrow under Apps' tray icons, which they depend on.
- Settings: Genie duration for what was Time to pour, and no key combinations in the names of rows.
- Settings › General: the Restart button says Restarting… and goes dim once clicked, and a check that finds nothing newer says "You have the latest version." under its row instead of in an alert to click away. A newer version or a failed check still opens an alert. If Settings was closed while it checked, an alert says so, as before.
- Settings › Spotlight: Delete Search History is a button again, in a Spotlight Search History row, as in System Settings. Switching Remember what I open off no longer asks about it.
- Settings: most of the small explanations under rows are gone, as System Settings has few. What stays says something the name doesn't: a privacy note, a key to know, a restart that may be needed. Searching still finds a setting by the keys on its row.
- Settings now words its rows as System Settings does, with US spelling: Color and Text highlight color, Tint window background with wallpaper color, Dock position on screen, Animate opening applications, Show indicators for open applications, Show menu bar background, Recent documents and applications, Text Input, Menu Bar Controls, and Auto for the appearance that follows Windows.
- Settings › Appearance is a page of its own, after General, with Appearance and Glass, a Theme section (Color, Text highlight color) and a Windows section (Sidebar icon size, Tint window background). General keeps Limani (version and update, Restart, Uninstall) and Open Limani at login.
- Settings › Dock is now Desktop & Dock, in System Settings' order: Size and Magnification, then position, minimize animation and Minimize windows into application icon, then hiding, indicators and recent apps. Minimize windows into application icon is the old "own tiles" switch the other way round, on to begin with as on macOS. Shortcuts… and Hot Corners… buttons under the cards lead to those pages.
- Settings › Spotlight opens with a card saying what Spotlight is, and Search Results lists its sources with an icon each and a line under its title, as System Settings' lists do.
- Settings › Menu Bar: Recent documents and applications joined the first group, the apps' tray icons sit under Allow in the Menu Bar, and Focus, Bluetooth, Display and Screen Mirroring have a checkbox with a Show When Active / Always Show pop-up beside it, as on macOS, in place of a pop-up that included Don't Show. Timer has the checkbox and Always Show. Unticked, an item keeps what it showed for when it is ticked again.

### Fixed

- Task Manager shows less memory for Limani after Settings closes: its private working set a minute later is about 7 MB, where it was about 19. The memory Limani holds is unchanged, about 1 MB above idle.

## [0.9.16] - 2026-12-19

### Added

- A Restart button in Settings › General closes Limani and starts it again, instead of Quit and opening it from Start.
- Settings › Spotlight › Search the web with: the web search can use Google, DuckDuckGo, Bing, Brave Search or Ecosia, or by default the one your browser starts with (Brave Search for Brave, Bing for Edge, Google for the rest). It always used Google.
- Settings › Spotlight › Remember what I open: switch it off and Spotlight and Apps stop keeping what you open to rank it higher. Switching it off offers to delete what was already kept, which replaces the Delete Search History button.
- Settings › Spotlight › Another shortcut: click it and press keys such as Alt+Space or Ctrl+Shift+K to open Spotlight with them as well as Win+S. Esc cancels, Delete removes it. Only keys that don't get in the way of typing are taken: an F key, Space with Ctrl or Alt, or a letter or digit with two modifiers. Ctrl with Alt is left out, as it is AltGr on many keyboards.
- Ctrl+2 in Spotlight lists only files and folders, as Cmd+2 does on macOS, and Ctrl+2 again goes back. It follows the Folders and Documents switches.
- The Settings window pours into its Dock icon with the genie effect when minimized from its yellow button, as other apps' windows do.

### Fixed

- Choosing a picture for an icon, or a folder for the Dock, left some 4 to 5 MB of Windows' file dialog code loaded in Limani for good, a little more after each use. The picker now runs in a short-lived copy of Limani that takes it along when it ends.
- Spotlight forgot your files two minutes after it closed, so a search started the moment it opened found none until they were read again. The list of files is now kept in a file and is there as soon as Spotlight opens.
- One big folder could use up all of Spotlight's room for files, leaving the others unsearched. Each folder now has its own share, and one that is too big loses its deepest files first, not the ones at its top.
- Spotlight's results ran off the bottom of the screen on a small or highly scaled one. Documents, folders, settings and apps now give way, the least wanted first, until the list fits.
- Searching is quicker: names are put in lower case once, not again for every file on every key.

## [0.9.15] - 2026-12-19

### Fixed

- Starting Limani with a full-screen app in front showed the menu bar over it, where it stayed.
- A settings or Dock file that couldn't be read for a moment, or had been saved as UTF-16 or in Windows' own code page, was taken for an empty one, and the next save wrote the defaults over it. Such a file is now read as it is, or left alone until it can be, and only a missing one is made afresh. Spotlight's list of what you opened is kept the same way.
- A crash or power cut while Limani was saving could leave a settings or Dock file cut short. Files are now saved whole, or not at all.
- A program kept in the Dock by its path, or opened from Spotlight or a jump list, started in the wrong folder, so portable apps and games that look for their files beside the program failed. It now starts in its own folder, as it does through a shortcut.
- Two copies of Limani started within a moment of each other, as by login and a click together, could both run and fight over the screen. The second now hands over to the first.
- Start at login could show as on in Settings while Task Manager's Startup apps had Limani switched off. Switching it off there now turns it off in Settings too, and turning it on in Settings undoes the switch in Task Manager.
- A finished check for updates was lost if another alert, such as the countdown to restart, was open at that moment. It now waits and shows once the other one is answered.
- Limani closed for good on a few odd inputs: a click on a Dock with nothing in it, a Windows without `SystemSettings.dll` when Spotlight looked for Settings pages, a GIF that claimed a screen tens of thousands of pixels wide in Quick Look, and thousands of brackets, minus signs or powers typed into Spotlight's calculator. Each is now met with nothing shown.
- After a run of quick screen or taskbar changes, Limani gave up on keeping maximized windows clear of the Dock, which then overlapped them or left a gap until something else changed. It now looks once more a few seconds later.
- When the Dock was busy at the instant one of its timers went off, that timer's work was dropped for good: the check for a full-screen game (so the Dock stayed over it), a changed settings file that was never applied, and the menu bar's animation, which stopped. Those timers now try again on their next tick.
- After an icon was dragged to a new place in the Dock, Hide, Quit, Force Quit and the window switch for the front app could act on the app that now stood where it had been, so Force Quit could end the wrong app. A small spacer dragged, or an app dragged past one, also left its narrow slot behind, with icons overlapping and clicks landing on the wrong one.
- A slow moment in the Dock, such as a Display menu opening or a Quick Look load, could make Windows take away Limani's keyboard hook for good. The Windows key, Win+S, Alt+Tab and Force Quit then stopped working until Limani was restarted. The hook now runs on a thread of its own.
- A Dock along the bottom never shrank its icons to fit: with about 33 icons or more, the ones at each end ran off the screen. It now shrinks them, as a Dock down a side already did, and keeps the Dock to nine tenths of the screen's length so it never reaches the corners.
- An auto-hiding Dock stayed up while the pointer was on another screen, as long as it was as far down (or, down a side, as far across) as the Dock's own edge. It now goes down once the pointer has left its screen.
- With the Settings window open, hiding the taskbar from the Dock's menu (or in Windows' settings) and then flipping any switch in Settings switched the hiding back, as the window still held the old value. It now shows the change as it happens.
- A slider in Settings kept following the pointer after Alt+Tab, or anything else that takes the mouse, came in the middle of dragging it. It is now let go where it was.
- In Quick Look, moving to another file while the one before was still loading could leave the new one waiting for good, when the slower load finished first. Each load now keeps its own result.
- Quick Look drew up to 60 pages of a PDF at once, hundreds of megabytes in a wide window, and Windows' PDF renderer then kept some 45 MB in Limani for good. Pages are now drawn as they come into view, a few at a time, by a helper that ends with the preview, and a PDF can have up to 400 pages.
- While Quick Look was showing, Space was swallowed in every program, closing it instead of typing a space, as was Esc. They now belong to Quick Look only in File Explorer's file list, the desktop and Quick Look's own window.
- If the release of a key used for a shortcut, such as a Win+number, went unseen (behind Ctrl+Alt+Del, say), the next press of that key was swallowed too. A press of that key long after its last repeat now counts as a new one.
- Shaking the mouse to find the pointer stopped for the rest of the session if Windows refused, even once, to say when the mouse moved. It now asks again after a few seconds.
- On a screen too short for every widget, dragging a widget below the others sent it to the end of the whole list, out of sight. It now goes to the last place in view.
- In Control Center, clicking the Wi-Fi or Bluetooth switch before the radios had been read opened Windows' settings instead. It now waits for them.
- The menu bar's battery showed green, as if charging, whenever the computer was plugged in, even with the battery full. It is green only while Windows says it is charging.
- After the Dock's apps changed (one added, removed or put in another place), the glow under the app in front could stay at the old place, under another app, until the front window changed. It now follows its app.

## [0.9.14] - 2026-12-17

### Added

- The menu bar can show how busy the processor is, the memory in use and the network's upload and download speed. Click for the figures and Task Manager. Settings › Menu Bar turns it on; it starts off.
- The charge of connected Bluetooth devices that report it, in the menu bar and the Bluetooth menu, with an icon for each kind: mouse, keyboard, headphones, speaker, game controller, phone or other. Settings › Menu Bar can turn it off.
- Settings › Menu Bar › Menu bar icon puts a picture of your own at the far left of the menu bar. A black or white shape takes the colour of the bar's text.

### Changed

- The mark at the far left of the menu bar is an anchor instead of four squares, and so is the Limani Settings icon in its menu.
- Now Playing is a pill with the track's picture, and a click opens a panel with its progress in place of a menu. Click or drag along the bar to seek, in apps that allow it.
- The clock widget's ticks count the seconds, and its figures are tall and heavy.
- In Control Center, only Do Not Disturb's moon switches it on and off; the rest of its button opens Windows' notification settings.

### Fixed

- With Windows' Location off, the Wi-Fi menu didn't mark the network in use or show which saved ones are locked, and had no way to the others.
- Choosing a file with no picture in it as an app's icon no longer replaces the icon with a blank one.

### Removed

- The dimming of the menu bar on screens you aren't using.

## [0.9.13] - 2026-12-17

### Added

- A menu bar on every screen, dimmed on the ones not being used. Each slides away over apps and hides for full-screen ones on its own screen. Settings › Menu Bar can keep it to the main screen.
- Settings › Dock picks the screen the Dock is on: the one with the pointer, every screen, or the main, second or third one. On every screen, each copy hides for maximized and full-screen apps on its own screen. It replaces the switch that moved the Dock after the pointer.
- Settings › Dock sets how long the genie effect takes to pour a window into its icon, from a quarter of a second to 2 seconds. It was always half a second.
- App groups: drop an app in the Dock onto another to make a group, one icon holding a tile of its apps that opens a grid of them. Right-click the group to ungroup it, or an app in the grid to take it out. Settings › Dock turns it off.
- A Start button in the Dock that opens Windows' Start menu. Settings › Dock turns it on; it starts off.
- The Dock can sit along the left or right edge of the screen: Settings › Dock › Position on screen. Names, menus, previews and stacks open beside it, the genie pours sideways, and a stack set to Fan shows as a Grid. With more icons than the screen is tall, they shrink to fit.

### Fixed

- Resting on an app with very many open windows could close Limani as their previews opened.
- Dragging a slider in Settings was choppy: the Dock loaded every icon again at each step and the window drew all its text again. The delays now follow the pointer at once, and Size and Magnification resize the icons as you drag, then load them sharp when you let go.

### Removed

- Faded icons for apps with every window minimized.
- Scrolling on a Dock icon to show its windows: resting on it already does.
- Clicking a Dock icon to pick one of its windows.
- The setting for the space between the Dock's icons.
- Unpinning from the taskbar when an app leaves the Dock, and its setting: it now only leaves the Dock. Unpinning made Windows forget the app's recent items, and unpinning File Explorer emptied Quick access's pinned folders.
- Switches for things macOS simply always does, which are now always on: app names on hover, genie from the title bar, progress bars, jump lists, rearranging by dragging, Ctrl and Alt clicks, resizing by the divider, folder stacks, spacers, headphones in place of the speaker, the Sound and Ethernet menus, the Edit Controls and Edit Widgets buttons, widgets in Notification Center, the emoji panel and keyboard in the language menu, the microphone and camera dots, the system menu's icons, shortcuts, user name and Microsoft Store, Limani's About This PC window and the shutdown countdown.

### Changed

- The menu bar's battery percentage can be shown inside its icon or left out, as on macOS; it can no longer sit beside the icon.
- Recent Items has no switch of its own: choose None for the number of items.
- Hot corners have no main switch: set a corner to Nothing.
- The Dock and menu bar also slide away over snapped windows that fill a screen between them, as over a maximized one.

## [0.9.12] - 2026-12-13

### Added

- Rest on a window's preview above the Dock to peek at that window, minimized ones too, with the others turned to outlines, as Windows' taskbar does. Settings › Windows & Animations can turn it off.
- Settings › Windows & Animations picks which apps show window previews on hover: every app, only those with several windows, or none.
- Settings › Windows & Animations can make a click on an app with several windows show their previews to pick one, as the taskbar does. It starts off.
- Apps and windows on other virtual desktops show in the Dock, its previews and the app switcher, and choosing one goes to its desktop, as macOS does with Spaces. Settings › Windows & Animations can turn it off.

### Fixed

- A hiding Dock stayed up after switching to a window from its preview.
- With window previews on hover turned off, previews opened by scrolling on an icon could close on their own when a window changed.

## [0.9.11] - 2026-12-13

### Added

- Switches in Settings › Spotlight for the results it shows: applications, system settings, folders, documents, calculator and web search.
- Delete Search History in Settings › Spotlight: forgets what you've opened often, so it stops ranking higher in Spotlight and Apps.
- Edit Widgets under Notification Center's widgets, as on macOS: remove, move and add them back, or reset them. Its button can be turned off in Settings › Menu Bar › Clock Options.
- A Notes widget, added with Edit Widgets: it shows the first lines of a note kept on your PC, and a click opens it in Notepad. Uninstalling Limani keeps the note.
- Edit Controls under Control Center, as on macOS: remove, move and add back its controls, or reset them. Its button can be turned off in Settings › Menu Bar.

### Changed

- Control Center opens in the top right corner of the screen, as on macOS, whichever menu bar icon opens it.
- Clicking Nearby in Control Center lists Off, My devices only and Everyone nearby, as macOS does for AirDrop, in place of opening Windows' Settings.
- A new app icon in place of the gear: a glass anchor standing in water, in the style of macOS Tahoe's icons.
- Windows' Quick Settings button is added to Control Center with Edit Controls; the setting that put it in the screenshot button's place is gone, and a choice made there is kept.

## [0.9.10] - 2026-12-12

### Added

- Volume, the network and the battery can each be left out of the menu bar, in Settings → Menu Bar.
- Back and forward arrows in Settings, beside the page's title.
- A search field in Settings' sidebar (or Ctrl+F) that finds any setting and shows its row lit.
- A screenshot button in Control Center, as on macOS, which opens the screenshot toolbar. It takes the place of the Quick Settings button (Win+A still opens those); switch it off in Settings → Menu Bar to get that back.
- Apps' tray icons can be tucked behind an arrow in the menu bar; click it to show or hide them. Off until you switch it on in Settings → Menu Bar.
- A magnifying glass in the menu bar, left of Control Center as on macOS: click it to open Spotlight, and again to close it. Switch it off in Settings → Menu Bar.
- Headphones take the menu bar speaker's place while sound plays on them, as on macOS. Where Windows takes them for speakers, tick These Are Headphones in the Sound menu. Switch it off in Settings → Menu Bar.
- Show Emoji & Symbols and Show Keyboard Viewer in the keyboard language menu, as on macOS: they open Windows' emoji panel and on-screen keyboard. Switch them off in Settings → Menu Bar.
- Keyboard shortcuts beside the system menu's items, and your name beside Log Out, as on macOS. Each has a switch in Settings → Menu Bar.
- Settings → Menu Bar chooses how many apps and documents Recent Items lists: 5, 10, 15 or 20.
- Text highlight colour and Sidebar icon size in Settings → General, as on macOS.
- The settings window takes a little of your wallpaper's colour, as on macOS. Switch it off in Settings → General.
- Click the wallpaper to show the desktop, and again to bring your windows back. Off until you switch it on in Settings → Dock.
- Focus, Bluetooth, Display, Screen Mirroring and a timer can be shown in the menu bar, as on macOS. Settings → Menu Bar has each one as Don't Show, Show When Active or Always Show (the timer: Don't Show or Always Show). Focus and Screen Mirroring show while active unless you choose otherwise.

### Changed

- Control Center's Do Not Disturb turns it on and off; it used to open Windows' notifications.
- The menu bar's battery has its percentage inside the icon, as on macOS. Settings → Menu Bar can put it beside the icon again.
- In the Wi-Fi menu, Other Networks folds away as on macOS: click it to show or hide them.
- With an app in front, the system menu's Force Quit is named after it, as on macOS, and asks before quitting that app. With the desktop in front, and from Ctrl+Alt+Esc, it opens the list of apps as before.
- Settings looks more like macOS's System Settings: shorter rows, smaller switches, pop-ups without boxes and bolder section titles.
- Settings' pages stand in groups, with General first.
- Light or dark and the accent colour are picked from small pictures and colour dots on General, not from pop-ups.
- Settings → Dock has Size and Magnification side by side, marked Small and Large, with Off at Magnification's left end in place of its switch.
- Genie Effect, Scale Effect or Off is picked from one pop-up, Minimized window animation. It moved to Settings → Dock, with the title bar genie and minimized windows' own tiles.
- Settings → Menu Bar lists what's in the bar as macOS does, each item with its icon, and a checkbox for those that can be left out. The clock's settings are behind Clock Options….

### Fixed

- Force quitting a Store app, such as Settings or Calculator, ends that app alone. It used to close every Store app's window, and could leave a frozen one running.
- Force quitting File Explorer closes all its windows, not only one.
- When Windows doesn't let Limani force quit an app, such as one running as administrator, it now says so.
- Choosing a language in the menu bar's keyboard language menu didn't switch to it.
- The menu bar's menus, Control Center and Notification Center kept the keyboard after closing; you're now back in the app you were using.
- After a Dock icon was dragged or removed, the front app's menu in the menu bar could hide or quit a different app.
- A long description in Settings, such as Glass's, was cut off; it now wraps.

## [0.9.9] - 2026-12-12

### Added

- Accent colour, in Settings → General: Blue, Purple, Pink, Red, Orange, Yellow, Green, Graphite or your Windows accent colour. It colours switches, the sliders in Settings, highlighted menu rows, default buttons, selections, text cursors, the screenshot highlight and the calendar's month and today. Blue stays the default.

### Changed

- The sliders in Settings look as macOS's do: a thin track filled up to a rounded knob, with the marks below it.
- The calendar in Notification Center marks the month and today in the accent colour, blue by default, in place of red.

### Fixed

- The Dock and menu bar show on the desktop with a game left open behind it. A game that Show Desktop can't minimize still counted as the app in front, so they stayed away until the pointer reached an edge.
- Apps opened from the Dock, Apps, Spotlight or Limani's menus, as administrator or from a jump list too, are listed on their own in Task Manager. They were grouped under Limani, which then seemed to use all their memory.

## [0.9.8] - 2026-12-11

### Added

- Glass, as macOS's Liquid Glass: what's behind the Dock, the menu bar and Limani's panels shows through, blurred and bent at the edges. Over apps, panels are flat, nearly solid glass and the Dock and menu bar are solid. It needs Windows' Transparency effects, and Settings → General can turn it off.
- See-through menu bar, as on macOS: with Glass on, the wallpaper shows through under a soft shade, and the text turns black or white to suit it. Over apps the bar is solid. Settings → Menu Bar → Menu bar background gives it a blurred background instead. Apps' tray icons keep their own colour.
- Sound menu: clicking the menu bar's speaker shows a volume slider and the speakers and headphones sound can play on, and switches between them. The network, speaker and battery icons are now clicked one by one. A switch in Settings → Menu Bar turns the menu off. Menus keep a small gap from the sides of the screen.
- Wi-Fi menu: on a PC with Wi-Fi, its own menu bar icon turns Wi-Fi on or off and joins saved networks. A switch in Settings → Menu Bar hides it.
- Ethernet menu: on a cable, clicking the network icon shows the connection, its speed and your IPv4 address. A switch in Settings → Menu Bar turns it off.
- Widgets in Notification Center: processor and memory, storage, the month's calendar and a clock. A switch in Settings → Menu Bar shows the calendar alone instead.
- Microsoft Store in the menu bar's system menu, with a switch in Settings → Menu Bar.

### Changed

- Control Center is laid out like macOS's: round buttons and pills, the track's album art, Nearby Sharing, Task View, Screen Mirroring and Dark Mode.
- The menu bar's symbols are drawn as macOS draws them and stand in its order: keyboard language, network, sound, Control Center, the microphone and camera dots, then the clock.
- Everything at the right of the menu bar stands the same distance apart, and the speaker's waves that aren't lit are drawn faint, so it stays as wide.

### Removed

- Notification Center no longer shows or reads Windows' notifications, so Limani no longer needs access to them. Clicking the calendar still opens Windows' own calendar and notifications.

### Fixed

- On Wi-Fi with Windows' Location off, the menu bar showed the cable icon instead of Wi-Fi.
- With the genie on, a window coming back from the Dock no longer flashes or goes blurry as it lands; Limani's Settings showed its traffic lights blown up for a moment.

## [0.9.7] - 2026-12-09

### Added

- Appearance: Limani can look light or dark, or follow Windows' mode, from Settings → General. The Dock, menu bar, menus, Spotlight, Apps, Control Center, notifications and Limani's own windows all change at once.
- The space between the Dock's icons can be set in Settings → Dock, from tight to twice the usual.

### Changed

- Text is drawn by DirectWrite, the engine Windows 11's own apps use, so it's smoother and better spaced, in light and dark.
- Limani uses less than half the memory it did: about 20 MB instead of 50. Apps' icons are loaded by a short-lived helper, so the shell's cache of large icons goes with it, and Spotlight lets go of its index two minutes after it closes.
- The pointer turns into a hand over everything that can be clicked in the Dock, its window previews, Settings, Spotlight and Apps, and into the text pointer over Spotlight's and Apps' search fields.

### Fixed

- With an app full screen on one screen, the Dock no longer disappears for good, along with the menu bar, when the pointer brings it to another screen. It now shows there, and stays away only from the full-screen screen.
- Each opening of Settings no longer leaves a copy of Limani's icon behind in memory.
- In Apps, an app no longer stays highlighted after the pointer moves off it or out of the window, and a press dragged out of Apps no longer stays pressed.

## [0.9.6] - 2026-12-09

### Added

- Jump lists: right-clicking an app in the Dock shows what the taskbar shows there, the app's pinned and recent files and its own tasks, such as Brave's New private window or Steam's Library. A file opens in the app whose list it's in. Settings → Dock can turn them off.
- Any app in the Dock can have an icon of your own, from a picture, an icon or a program: Options → Change Icon… in its menu, and Use Default Icon to go back. Settings → Dock can turn custom icons off.
- Quick Look draws many more files itself: pictures at full size (GIFs move, and photos stand the way they were taken), SVGs, text and code, and what's in a zip. Anything else shows its icon with its kind, size and date, as on macOS.

### Changed

- Settings looks like a macOS app: traffic lights, a sidebar of seven pages and cards of options. It can be resized and made full screen.
- Quick Look has traffic lights and a title bar of its own, and can be resized and made full screen.

### Fixed

- Quick Look didn't preview Word or PowerPoint files, nor audio or video when another app opens them by default, such as VLC for MP3s.
- The Dock no longer stops while Word or PowerPoint start a preview in Quick Look.

## [0.9.5] - 2026-12-09

### Added

- An update button: Settings → General → Check for Updates…. It asks GitHub for the latest version and can download and install it. Limani goes online only when you click it. Copies that weren't installed, only unzipped, are taken to the download page instead.
- Right-clicking an app in Apps offers Open, Run as administrator, Keep in Dock, Show in File Explorer and Uninstall….
- Spotlight and Apps find apps when a letter is left out, such as `chrme` for Chrome.
- Apps finds apps by their initials, such as `vsc` for Visual Studio Code, and by words in any order, as Spotlight does.

### Changed

- The genie effect is much smoother: Windows now animates one picture of the window at the screen's full refresh rate. A window minimized before Limani started, or while the genie was off, comes back without it.

## [0.9.4] - 2026-12-08

### Added

- Badges, such as Discord's unread count, show on apps' icons in the Dock. An app opened before Limani may need a restart first; Discord shows a plain dot until then. Settings → Dock can turn them off.
- Progress bars, such as a download's or a file copy's, show on apps' icons in the Dock. Settings → Dock can turn them off.
- Shaking the mouse makes the pointer big for a moment, to find it. Settings → General can turn it off.

## [0.9.3] - 2026-12-08

### Changed

- Removing an app from the Dock unpins it from the taskbar too. Settings → Dock can turn this off, so it only leaves the Dock.
- The genie effect is off for new users, as it can lag on some PCs. Settings → Dock turns it on.

### Fixed

- Limani crashed when it had empty text to draw.
- Quitting Limani could leave the taskbar behind maximized windows, and missing from other screens.
- The taskbar stayed hidden if Limani crashed or was ended in Task Manager. It now comes back by itself.
- An app that stopped responding could freeze the Dock when its window was minimized or brought back.
- Dropping a whole drive, such as C:, on a Dock icon with other files could give the app a broken path.
- Some Store apps, such as Notepad, went by their file's name in the Dock ("notepad"), and one kept there would have stopped opening after the app updated.

## [0.9.2] - 2026-12-06

### Added

- An installer, `limani-0.9.2-setup.exe`: it installs Limani for your account, without administrator rights, with a Start menu shortcut and an entry in Windows' Installed apps.
- An uninstaller, from Installed apps, Limani Settings (General → Uninstall…) or the setup file. It brings the taskbar back and deletes Limani and its settings. The setup file also removes copies that were only unzipped, including older versions. Added to this release on 2026-12-07.

### Changed

- The exe in the release zip is about 25% smaller, 1.6 MB instead of 2.1 MB: release builds now optimize the whole program at once and stop at once on a crash instead of unwinding (Limani still gives the taskbar back first).

### Fixed

- A folder stack tall enough to reach the top of the screen could slide under the menu bar or the Dock. Stacks now stay inside the space the menu bar and the Dock leave free.
- Spotlight could crash Limani if its state was read again while already in use. It now skips that read, as the other panels do.
- A search too long for Spotlight's or Apps' field ended in “…”, hiding what was just typed. The field now shows the end of the search, cut off at the left, as a text field does.
- The menu bar slid down in uneven steps, jumping about a third of the way at the start. It now slides one step per screen refresh, as the Dock does.
- Limani woke many times a second while nothing happened: a hidden menu bar checked the pointer about 20 times a second, and the tray icons about 10 times. A hidden menu bar now waits for the pointer to touch the top of the screen, and the tray icons are checked once a second and whenever Explorer shows a window.

## [0.9.1] - 2026-12-06

### Added

- In the app switcher, ↓ lists the chosen app's windows by title, as App Exposé does on macOS: ↑ and ↓ move through them, and letting go of Alt brings just that window forward. Minimized windows are shown dimmed.

### Changed

- Internal cleanup: about 1,600 lines of repeated code were folded into shared helpers. Nothing looks or works differently.

### Fixed

- Choosing an app in the app switcher brought only its last-used window forward, leaving its other windows behind other apps. All of the app's open windows now come forward together, in their previous order, as on macOS.
- Clicking a Dock icon brought forward only one of the app's windows. When another app is in front, all of the app's open windows now come forward together, as in the app switcher and on macOS. Clicking again while the app is in front still steps through its windows.
- With Control Center, Notification Center or a menu bar menu open, clicking another item in the menu bar only closed the open one, so it took a second click to open the other. The click now opens the other item straight away, as on macOS; clicking the same item again still closes it.
- Apps often showed blank tiles instead of icons, sometimes for as long as it stayed open. Closing Apps and opening it again while the icons were still loading left the new window waiting for icons that were sent to the old one. The icons now also load in the background shortly after Limani starts, so they're there the first time Apps opens.

## [0.9.0] - 2026-12-05

The first release, a pre-release: every main feature is in, and some are new. Please [report anything](https://github.com/ckagias/limani/issues) that misbehaves.

### Added

#### Dock

- The taskbar's pinned and running apps, with magnification, app names, running dots and live window previews
- Launch and attention bounces, faded icons for apps with every window minimized, and up to three recently closed apps past the divider
- The genie effect, both ways: windows pour into their icon however they're minimized (the Dock, the title bar, Win+Down, Hide) and flow back out when their icon is clicked
- Minimized windows can get tiles of their own past the divider (off by default)
- Downloads as a fan, grid or list stack, any folder as a stack, the Recycle Bin, spacers, and dividers that resize the Dock
- Ctrl-, Alt- and right-click actions, drag to reorder or remove, drop files on an app to open them
- Win+1…9 and Win+0 open the Dock's apps; the Dock follows the pointer across screens and slides away over maximized apps

#### Menu bar

- The front app's name with Hide, Hide Others and Show All; the clock, status icons, tray icons and the keyboard language
- The system menu with About This PC, Recent Items, Force Quit and macOS-style Restart, Shut Down and Log Out alerts
- Control Center with Wi-Fi, Bluetooth, volume, Now Playing and per-display brightness
- Now Playing, and orange and green dots while the microphone or camera is in use
- Notification Center from the clock, with the month's calendar

#### Apps and Spotlight

- Apps, as on macOS Tahoe: most-used apps first, then A to Z, with categories and grid or list views
- Spotlight (Win+S) for apps, settings, files, sums and web searches; Ctrl+1 for Apps and Ctrl+4 for clipboard history

#### Windows and shortcuts

- An app switcher with one icon per app on Alt+Tab (off by default), and Alt+\` to cycle the front app's windows
- Hide (Win+H) and Hide Others (Win+Alt+H)
- The Force Quit Applications window (Ctrl+Alt+Esc)
- Screenshots: Win+Shift+3, 4 and 5, with a floating thumbnail; Ctrl copies to the clipboard
- Quick Look: Space in File Explorer previews the selected file, PDFs included
- Hot corners

#### Settings

- A settings window with a switch for every feature, kept in `%APPDATA%\Limani\settings.ini`

[Unreleased]: https://github.com/ckagias/limani/compare/v0.9.22...HEAD
[0.9.22]: https://github.com/ckagias/limani/compare/v0.9.21...v0.9.22
[0.9.21]: https://github.com/ckagias/limani/compare/v0.9.20...v0.9.21
[0.9.20]: https://github.com/ckagias/limani/compare/v0.9.19...v0.9.20
[0.9.19]: https://github.com/ckagias/limani/compare/v0.9.18...v0.9.19
[0.9.18]: https://github.com/ckagias/limani/compare/v0.9.17...v0.9.18
[0.9.17]: https://github.com/ckagias/limani/compare/v0.9.16...v0.9.17
[0.9.16]: https://github.com/ckagias/limani/compare/v0.9.15...v0.9.16
[0.9.15]: https://github.com/ckagias/limani/compare/v0.9.14...v0.9.15
[0.9.14]: https://github.com/ckagias/limani/compare/v0.9.13...v0.9.14
[0.9.13]: https://github.com/ckagias/limani/compare/v0.9.12...v0.9.13
[0.9.12]: https://github.com/ckagias/limani/compare/v0.9.11...v0.9.12
[0.9.11]: https://github.com/ckagias/limani/compare/v0.9.10...v0.9.11
[0.9.10]: https://github.com/ckagias/limani/compare/v0.9.9...v0.9.10
[0.9.9]: https://github.com/ckagias/limani/compare/v0.9.8...v0.9.9
[0.9.8]: https://github.com/ckagias/limani/compare/v0.9.7...v0.9.8
[0.9.7]: https://github.com/ckagias/limani/compare/v0.9.6...v0.9.7
[0.9.6]: https://github.com/ckagias/limani/compare/v0.9.5...v0.9.6
[0.9.5]: https://github.com/ckagias/limani/compare/v0.9.4...v0.9.5
[0.9.4]: https://github.com/ckagias/limani/compare/v0.9.3...v0.9.4
[0.9.3]: https://github.com/ckagias/limani/compare/v0.9.2...v0.9.3
[0.9.2]: https://github.com/ckagias/limani/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/ckagias/limani/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/ckagias/limani/releases/tag/v0.9.0
