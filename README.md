# BlurBar

![Platform](https://img.shields.io/badge/platform-Windows%2011%20%7C%20macOS-blue)
![Rust](https://img.shields.io/badge/windows-Rust-orange)
![Swift](https://img.shields.io/badge/macOS-Swift%20AppKit-red)
![Version](https://img.shields.io/badge/version-2.0.0-gray)

A lightweight native screen privacy overlay for Windows 11 and macOS. No Electron, no WebView2, no runtime bloat.

---

## Install

### Windows 11
Download `BlurBar-Windows-x64.exe` from [Releases](../../releases) and run:

```powershell
.\BlurBar-Windows-x64.exe --install
```

This installs BlurBar to `%LOCALAPPDATA%\Programs\BlurBar\`, adds a Start Menu shortcut, registers it in **Settings > Apps > Installed apps**, and launches it.

Uninstall from Windows Settings, or run `BlurBar.exe --uninstall`.

### macOS
Download `BlurBar-macOS.zip` from [Releases](../../releases), unzip, and drag `BlurBar.app` into `/Applications`.

---

## Features

- Minimal divider bar with spring physics and full click-through underneath
- **4 orientations**: Left, Right, Top, Bottom (snaps cleanly when switched)
- **6 modes**: `Tint`, `Frost`, `Acrylic`, `Smoked`, `Ice`, `Warm`
- **Defrost to frost**: intensity smoothly ramps blur and tint from `0%` (clear) to `100%` (full frost)
- **Hold to peek**: press and hold on the bar briefly to temporarily turn off the layer
- **Auto-Apps**: shows only when watched apps or browser tabs (WhatsApp, Telegram, Discord, Slack, etc.) are focused
- **System tray / menu bar**: quick toggles, orientation, monitor selector, startup on boot, capture exclusion, and native Settings UI

---

## Usage

| Action | Result |
|---|---|
| Hover bar | Handle appears with default hand cursor |
| Drag across axis | Adjust coverage |
| Drag along bar | Adjust intensity (defrost to frost / tint opacity) |
| Hold on bar | Peek underneath until mouse release |
| Tray left-click | Toggle overlay on/off |
| Tray right-click | Mode, orientation, monitor, Auto-Apps, or Settings |
| `Ctrl + Alt + B` | Global toggle shortcut (Windows) |

---

## Build

Windows (Rust `stable-x86_64-pc-windows-gnu` or `msvc`):

```powershell
cargo test
cargo build --release
```

macOS (Xcode Command Line Tools):

```bash
cd macos && ./build.sh
```

---

## Branches

- `main`: Native Rust (Windows) + Swift AppKit (macOS)
- `electron`: Legacy Electron implementation

See [DOCUMENTATION.md](DOCUMENTATION.md) for technical details.
