---
title: How memory was measured
description: "What the memory figure counts, and how to check it."
---

Limani uses about 20 MB of memory when idle.

## What counts

Limani runs as two `limani.exe` processes, the Dock and a sleeping one that brings the taskbar back after a crash. Both are added together.

The figure is their **private working set**: the memory no other program shares that is in physical memory now. **Private bytes** also count what Limani has asked for that isn't in physical memory, so they are higher.

Panels, previews and effects that are open or switched on can raise the figure.

## Measure it yourself

In PowerShell, private bytes of both processes together:

```powershell
(Get-Process limani | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
```

The private working set of each (on an English-language Windows):

```powershell
(Get-Counter '\Process(limani*)\Working Set - Private').CounterSamples |
  ForEach-Object { '{0:N1} MB' -f ($_.CookedValue / 1MB) }
```
