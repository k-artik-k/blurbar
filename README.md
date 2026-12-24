# BlurBar

![Platform](https://img.shields.io/badge/platform-Windows%2011-blue)
![Rust](https://img.shields.io/badge/built%20with-Rust-orange)
![Version](https://img.shields.io/badge/version-1.0.0-gray)

A lightweight native screen privacy overlay for Windows 11. Built in pure Rust — no Electron, no WebView2, no runtime bloat.

---

## Features

- **Minimal divider bar** with spring physics and click-through everywhere except the bar itself
- **4 orientations** — Left, Right, Top, and Bottom
- **6 live modes** — `Tint`, `Frost`, `Acrylic`, `Smoked`, `Ice`, and `Warm`
- **Hold to peek** — press and hold the bar briefly to temporarily turn off the layer and see underneath
- **Auto-Apps** — automatically shows only when watched apps or browser tabs (WhatsApp, Telegram, Discord, Slack, etc.) are focused
- **System tray & native Settings** — quick controls, startup toggle, screen-capture visibility, multi-monitor support, and persistent config
- **Single ~450 KB binary** using native Win32, Direct2D, DirectWrite, and DWM

---

## Usage

| Action | Result |
|---|---|
| **Hover** the bar | Handle emerges with Windows hand cursor |
| **Drag** across axis | Adjust screen coverage (`Left`/`Right` or `Top`/`Bottom`) |
| **Drag** along bar | Adjust blur/tint intensity |
| **Hold** on bar | Temporarily peek underneath (releases back on mouse up) |
| **Tray left-click** | Toggle overlay on/off |
| **Tray right-click** | Switch mode, orientation, monitor, or open **Settings** |
| **`Ctrl + Alt + B`** | Global toggle shortcut |

---

## Modes

| Mode | Description |
|---|---|
| **Tint** | Classic solid dark privacy shade (`10%–100%`) |
| **Frost** | Clean live Gaussian blur with subtle frost veil |
| **Acrylic** | Windows 11 acrylic blur with fine procedural micro-grain |
| **Smoked** | Deep blur with high-privacy dark veil |
| **Ice** | Light milky frosted glass |
| **Warm** | Eye-friendly warm amber night blur |

---

## Build

Requires Rust (`stable-x86_64-pc-windows-gnu` via `rust-toolchain.toml`, or MSVC with VS C++ Build Tools):

```powershell
cargo build --release
```

Output: `target/release/blurbar.exe`

Run unit tests:

```powershell
cargo test
```

---

## Branches

- `main` — Native Rust implementation
- `electron` — Legacy Electron implementation

---

## Documentation

See [DOCUMENTATION.md](DOCUMENTATION.md) for architecture, rendering internals, configuration schema, and design decisions.

---

Made by [Kartikeya](https://github.com/k-artik-k)
