# BlurBar — Technical Documentation

BlurBar is a native Windows 11 screen privacy overlay written in pure Rust (`windows` 0.58 + `serde`/`serde_json`). It compiles to a single standalone GUI executable with zero webviews, zero Electron/Chromium runtime, and zero external DLLs outside standard Windows components.

---

## Architecture

BlurBar uses a **3-window Win32 + DWM + Direct2D stack** (plus a hidden tray-owner window and an on-demand Settings window):

```text
Z-order (top → bottom)
┌────────────────────────────────────────────────────────┐
│ SettingsWindow (only when open, HWND_TOPMOST)          │
│   Direct2D + DirectWrite fluent UI (General/Auto-Apps) │
├────────────────────────────────────────────────────────┤
│ HitzoneWindow (44 DIP strip along bar, LWA_ALPHA = 1)  │
│   Handles hover, drag, hold-to-peek, native cursors    │
├────────────────────────────────────────────────────────┤
│ OverlayWindow (fullscreen, WS_EX_NOREDIRECTIONBITMAP   │
│   | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)              │
│   Windows.UI.Composition + Direct2D:                   │
│     • tint_visual  (linear RGBA tint / frost veil)     │
│     • grain_visual (128×128 wrapped acrylic micro-grain│
│     • bar_visual   (160 DIP strip: 2px line + Bezier)  │
│     • pill_visual  (floating bottom-center label)      │
├────────────────────────────────────────────────────────┤
│ BackdropWindow (exact covered rect, WS_EX_TRANSPARENT) │
│   SetWindowCompositionAttribute (WCA_ACCENT_POLICY)    │
│     • ACCENT_ENABLE_BLURBEHIND (3) / ACRYLIC (4)       │
│     • accent_flags = 0 (clean alpha on Win11 26300)    │
│     • Hidden in Tint mode and during Hold-to-Peek      │
└────────────────────────────────────────────────────────┘

TrayHostWindow (hidden WS_OVERLAPPED, owns Shell_NotifyIconW & popup menu)
```

### Why 3 windows?

1. **Click-through without global hooks**: `OverlayWindow` and `BackdropWindow` always carry `WS_EX_TRANSPARENT`. Only the 44 DIP `HitzoneWindow` strip accepts mouse input, so clicks everywhere else pass straight to underlying apps with zero hook latency.
2. **Real live desktop blur on Windows 11 Build 26300**: Empirical pixel testing on Win11 Build 26300 showed that `Compositor::CreateHostBackdropBrush()` renders solid black (`0x000000`) on an unpackaged Win32 `DesktopWindowTarget` popup window, whereas `SetWindowCompositionAttribute` with `accent_flags = 0` produces genuine live desktop blur (`ACCENT_ENABLE_BLURBEHIND` / `ACCENT_ENABLE_ACRYLICBLURBEHIND`) with exact pixel clipping at the window boundary and zero bleed past the divider bar.
3. **Decoupled blur and tint**: `BackdropWindow` handles only the DWM blur pass; `OverlayWindow` layers the tint, procedural acrylic grain, antialiased Bezier bar, and floating mode/peek pill on GPU. This gives smooth linear `0%–100%` intensity control across every mode without calling `SetWindowCompositionAttribute` on every mouse move.
4. **Reliable tray popup dismissal**: `TrayHostWindow` intentionally omits `WS_EX_NOACTIVATE` so `SetForegroundWindow` + `TrackPopupMenuEx` dismisses cleanly when clicking outside the menu.

---

## Source Layout

| File | Responsibility |
|---|---|
| `build.rs` | Pure-Rust x86_64 COFF `.rsrc` generator embedding `assets/blurbar.ico` (`RT_ICON`, `RT_GROUP_ICON`) and `PerMonitorV2` + ComCtl32 v6 manifest (`RT_MANIFEST`). Works on both GNU and MSVC without `rc.exe` or 64-bit `windres.exe`. |
| `src/main.rs` | Single-instance mutex (`Local\BlurBar_SingleInstance_Mutex`), `PerMonitorV2` DPI setup, WinRT `DispatcherQueue`, main Win32 message loop. |
| `src/modes.rs` | Definitions for all 6 modes (`Tint`, `Frost`, `Acrylic`, `Smoked`, `Ice`, `Warm`), DWM backdrop mapping, and intensity parameter curves. |
| `src/config.rs` | `%APPDATA%\BlurBar\config.json` atomic load/save, 4-way `ScreenSide`, monitor enumeration (`EnumDisplayMonitors` + `GetDpiForMonitor`), Windows startup registry helper (`HKCU\...\Run\BlurBar`), and watched-app normalization/matching. |
| `src/compositor.rs` | Direct3D 11 (hardware with WARP fallback), Direct2D/DirectWrite, `Windows.UI.Composition` visual tree, wrapped procedural acrylic grain surface, vertical/horizontal Bezier divider path builder, pill renderer, and `SetWindowCompositionAttribute` driver. |
| `src/overlay.rs` | Overlay/Hitzone/Backdrop window lifecycle, spring physics, 4-way coordinate transforms, Hold-to-Peek, native cursor safety guards, global hotkey (`Ctrl+Alt+B`), and `SetWinEventHook` foreground watcher integration. |
| `src/watcher.rs` | Native Win32 foreground window inspector (`GetForegroundWindow` → `QueryFullProcessImageNameW` + `GetWindowTextW`). Matches both desktop executables (`whatsapp.root`, `telegram`, `discord`) and browser tab titles (`WhatsApp Web`). |
| `src/tray.rs` | `Shell_NotifyIconW` icon, dynamic tooltip, `TaskbarCreated` recovery, and Windows Dark/Light-aware popup menu (`uxtheme.dll` ordinals 135/136). |
| `src/settings.rs` | Native Direct2D + DirectWrite tabbed Settings window (`General` and `Auto-Apps`), adaptive Dark/Light theme (`AppsUseLightTheme` + `DWMWA_USE_IMMERSIVE_DARK_MODE`), rounded Win11 corners (`DWMWCP_ROUND`), live sliders, orientation glyphs, and interactive app-chip editor. |

---

## Interaction Mechanics

### Spring Physics (DIP space)

Physics run in DIPs (CSS pixels) using a fixed `1/60s` accumulator (capped at 4 steps per wakeup) so feel is identical across 60/120/144 Hz displays and 100%–200% DPI scaling:

| Spring | Stiffness (`k`) | Damping (`d`) |
|---|---|---|
| Line position | `0.12` | `0.72` |
| Blob cross-axis position | `0.18` | `0.65` |
| Blob protrusion width | `0.20` | `0.62` |
| Blob span height | `0.20` | `0.62` |

- Idle target blob protrusion: `0` DIP (`0.40` line opacity)
- Hover target blob protrusion: `20` DIP (`0.85` line opacity)
- Drag target blob protrusion: `20 + min(speed_main * 3.0, 38)` DIP
- When all velocities settle below `0.005` and `!hovering && !dragging && !peeking` and pill is hidden, the animation timer stops completely (`0%` CPU idle).

### Orientation Axes

| Orientation | Covered Region | Drag Coverage | Drag Intensity |
|---|---|---|---|
| `Left` | `[0, line_x]` | Horizontal (`x`) | `1 - y/H` (up = stronger) |
| `Right` | `[line_x, W]` | Horizontal (`x`) | `1 - y/H` (up = stronger) |
| `Top` | `[0, line_y]` | Vertical (`y`) | `x/W` (right = stronger) |
| `Bottom` | `[line_y, H]` | Vertical (`y`) | `x/W` (right = stronger) |

### Hold-to-Peek

Pressing and holding on the bar for **380 ms** without moving more than `3 DIP` enters peek mode:
- Hides `BackdropWindow` and `backdrop_group` (tint + grain)
- Lowers the divider line to `0.22` alpha so the handle remains locatable
- Displays the `"peek"` pill
- Releasing the mouse immediately restores the active layer

Moving past `3 DIP` before 380 ms cancels the peek timer and begins normal dragging.

### Native Cursor & Stuck-Capture Prevention

BlurBar uses Windows default system cursors exclusively (`IDC_ARROW`, `IDC_HAND`, `IDC_SIZEWE`, `IDC_SIZENS`). To guarantee the cursor never gets stuck:
- `hitzone_hwnd` is registered with `IDC_ARROW` and stays strictly `44 DIP` thick.
- `WM_LBUTTONUP` executes state teardown before calling `ReleaseCapture()` (preventing synchronous `WM_CAPTURECHANGED` from swallowing state cleanup).
- `WM_CANCELMODE` and `WM_CAPTURECHANGED` cleanly reset dragging, peeking, and hover flags and restore `IDC_ARROW`.
- Both `WM_MOUSEMOVE` and `tick()` verify `GetAsyncKeyState(VK_LBUTTON)` as a safety net against missed mouse-up events (e.g., `Win+B`, `Alt+Tab`, focus loss).

### Auto-Apps Watcher

When **Auto-show for social apps** is enabled:
- An out-of-context `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` triggers immediate evaluation when switching windows (plus a 1 s timer to detect browser tab title switches such as `WhatsApp Web` or `Telegram Web`).
- BlurBar's own windows and Windows shell/menu classes (`#32768`, `Shell_TrayWnd`, `NotifyIconOverflowWindow`, `TopLevelWindowForOverflowXamlIsland`) are ignored so opening Settings or tray menus never hides the overlay.
- Visibility is computed as `config.enabled && (!config.auto_trigger_enabled || auto_app_matched)`, preserving your manual master toggle independently from auto-matching.

---

## Configuration

Stored atomically (`config.json.tmp` → rename) at:

```text
%APPDATA%\BlurBar\config.json
```

```json
{
  "enabled": true,
  "mode": "frost",
  "coverage": 30.0,
  "intensity": 0.4,
  "side": "left",
  "monitor": { "kind": "Primary" },
  "remember_settings": true,
  "exclude_from_capture": false,
  "hotkey_enabled": true,
  "auto_trigger_enabled": false,
  "watched_apps": [
    "whatsapp",
    "telegram",
    "discord",
    "signal",
    "slack",
    "teams",
    "instagram",
    "messenger"
  ]
}
```

- When `remember_settings` is `false`, volatile overlay state (`enabled`, `mode`, `coverage`, `intensity`) resets to defaults on relaunch while explicit preferences (`side`, `monitor`, `exclude_from_capture`, `hotkey_enabled`, `auto_trigger_enabled`, `watched_apps`) remain saved.
- `Start with Windows` reads/writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\BlurBar` pointing to the current executable path.

---

## Building & Testing

```powershell
# Run unit tests
cargo test

# Build optimized release binary (LTO, stripped, panic=abort)
cargo build --release
```

`rust-toolchain.toml` pins `stable-x86_64-pc-windows-gnu` (self-contained linker, no MSVC Build Tools required). Because `build.rs` emits a standard `IMAGE_FILE_MACHINE_AMD64` COFF `.rsrc` object, building on `x86_64-pc-windows-msvc` also works if Visual Studio C++ Build Tools are installed.
