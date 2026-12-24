use crate::config::{enumerate_monitors, set_startup_enabled, MonitorTarget, ScreenSide};
use crate::modes::BlurMode;
use crate::overlay::{AppState, WM_APP_OPEN_SETTINGS, WM_APP_QUIT, WM_APP_TRAY};
use std::cell::RefCell;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const TRAY_ICON_UID: u32 = 1;

const ID_TOGGLE_ENABLED: usize = 100;
const ID_MODE_BASE: usize = 200; // 200..205
const ID_SIDE_LEFT: usize = 301;
const ID_SIDE_RIGHT: usize = 302;
const ID_SIDE_TOP: usize = 310;
const ID_SIDE_BOTTOM: usize = 311;
const ID_RESET_POS: usize = 303;
const ID_HIDE_CAPTURE: usize = 304;
const ID_HOTKEY: usize = 305;
const ID_REMEMBER: usize = 306;
const ID_STARTUP: usize = 307;
const ID_AUTO_APPS: usize = 312;
const ID_OPEN_SETTINGS: usize = 308;
const ID_QUIT: usize = 309;
const ID_MON_PRIMARY: usize = 400;
const ID_MON_DEVICE_BASE: usize = 401;

pub struct TrayHost {
    pub hwnd: HWND,
    icon: HICON,
}

impl TrayHost {
    pub fn new(state: Rc<RefCell<AppState>>) -> Result<Self> {
        unsafe {
            enable_dark_mode_menus();

            let hinst = GetModuleHandleW(None)?;
            let cls = w!("BlurBarTrayHostClass");
            let ptr = Rc::into_raw(state.clone()) as isize;
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wndproc),
                hInstance: hinst.into(),
                lpszClassName: cls,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cls,
                w!("BlurBarTray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                hinst,
                Some(ptr as *const _),
            )?;

            let tb_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            state.borrow_mut().taskbar_created_msg = tb_msg;
            state.borrow_mut().notify_hwnd = hwnd;

            let cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let icon = LoadImageW(
                hinst,
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                cx,
                cy,
                LR_DEFAULTCOLOR,
            )
            .ok()
            .filter(|h| !h.is_invalid())
            .map(|h| HICON(h.0))
            .unwrap_or_else(|| LoadIconW(hinst, PCWSTR(1 as *const u16)).unwrap_or_default());

            let host = Self { hwnd, icon };
            host.add_icon(&state.borrow());

            let hwnd_for_cb = hwnd;
            let icon_for_cb = icon;
            state.borrow_mut().on_state_changed = Some(Box::new(move |st| {
                modify_tray_tooltip(hwnd_for_cb, icon_for_cb, st);
            }));

            Ok(host)
        }
    }

    fn add_icon(&self, st: &AppState) {
        let mut nid = build_nid(self.hwnd, self.icon, st);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &mut nid);
        }
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        unsafe {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ICON_UID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if !self.icon.is_invalid() {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

fn build_nid(hwnd: HWND, icon: HICON, st: &AppState) -> NOTIFYICONDATAW {
    let tip_text = if !st.config.enabled {
        "BlurBar (Off)".to_string()
    } else if st.config.auto_trigger_enabled && !st.auto_app_matched {
        "BlurBar (Waiting for app)".to_string()
    } else {
        format!(
            "BlurBar — {} ({})",
            st.config.mode.display_name(),
            st.config.side.label()
        )
    };
    let mut tip = [0u16; 128];
    for (dst, src) in tip.iter_mut().zip(tip_text.encode_utf16()) {
        *dst = src;
    }
    tip[127] = 0;

    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_UID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        szTip: tip,
        ..Default::default()
    }
}

fn modify_tray_tooltip(hwnd: HWND, icon: HICON, st: &AppState) {
    let mut nid = build_nid(hwnd, icon, st);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &mut nid);
    }
}

pub fn recreate_tray(cell: &RefCell<AppState>) {
    let Ok(st) = cell.try_borrow() else {
        return;
    };
    if st.notify_hwnd.is_invalid() {
        return;
    }
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);
        let icon = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        let mut nid = build_nid(st.notify_hwnd, icon, &st);
        let _ = Shell_NotifyIconW(NIM_ADD, &mut nid);
        if !icon.is_invalid() {
            let _ = DestroyIcon(icon);
        }
    }
}

pub fn handle_tray_message(cell: &RefCell<AppState>, lparam: LPARAM) {
    let event = (lparam.0 & 0xFFFF) as u32;
    match event {
        WM_LBUTTONUP => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let next = !st.config.enabled;
                st.set_enabled(next);
            }
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            show_tray_menu(cell);
        }
        _ => {}
    }
}

fn show_tray_menu(cell: &RefCell<AppState>) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let Ok(settings_sub) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            return;
        };
        let Ok(side_sub) = CreatePopupMenu() else {
            let _ = DestroyMenu(settings_sub);
            let _ = DestroyMenu(menu);
            return;
        };
        let Ok(mon_sub) = CreatePopupMenu() else {
            let _ = DestroyMenu(side_sub);
            let _ = DestroyMenu(settings_sub);
            let _ = DestroyMenu(menu);
            return;
        };

        let monitors = enumerate_monitors();
        let tray_hwnd;
        let overlay_hwnd;
        {
            let Ok(st) = cell.try_borrow() else {
                let _ = DestroyMenu(mon_sub);
                let _ = DestroyMenu(side_sub);
                let _ = DestroyMenu(settings_sub);
                let _ = DestroyMenu(menu);
                return;
            };
            tray_hwnd = st.notify_hwnd;
            overlay_hwnd = st.overlay_hwnd;

            let toggle_lbl = if st.config.hotkey_enabled {
                "BlurBar On\tCtrl+Alt+B"
            } else {
                "BlurBar On"
            };
            append_check(menu, ID_TOGGLE_ENABLED, toggle_lbl, st.config.enabled);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

            for (idx, mode) in BlurMode::ALL.iter().enumerate() {
                append_radio(
                    menu,
                    ID_MODE_BASE + idx,
                    mode.display_name(),
                    st.config.mode == *mode,
                );
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

            // 4-way Orientation submenu
            append_radio(side_sub, ID_SIDE_LEFT, "Left to Right", st.config.side == ScreenSide::Left);
            append_radio(side_sub, ID_SIDE_RIGHT, "Right to Left", st.config.side == ScreenSide::Right);
            append_radio(side_sub, ID_SIDE_TOP, "Top to Bottom", st.config.side == ScreenSide::Top);
            append_radio(side_sub, ID_SIDE_BOTTOM, "Bottom to Top", st.config.side == ScreenSide::Bottom);

            // Monitor submenu
            append_radio(
                mon_sub,
                ID_MON_PRIMARY,
                "Primary (Auto)",
                st.config.monitor == MonitorTarget::Primary,
            );
            for (idx, m) in monitors.iter().enumerate() {
                let checked =
                    matches!(&st.config.monitor, MonitorTarget::Device(d) if d == &m.device_name);
                append_radio(mon_sub, ID_MON_DEVICE_BASE + idx, &m.label(idx), checked);
            }

            append_submenu(settings_sub, side_sub, "Orientation");
            append_submenu(settings_sub, mon_sub, "Monitor");
            append_item(settings_sub, ID_RESET_POS, "Reset Position (30%)");
            let _ = AppendMenuW(settings_sub, MF_SEPARATOR, 0, None);
            append_check(
                settings_sub,
                ID_AUTO_APPS,
                "Auto-Show for Social Apps",
                st.config.auto_trigger_enabled,
            );
            append_check(
                settings_sub,
                ID_HIDE_CAPTURE,
                "Hide from Screen Capture",
                st.config.exclude_from_capture,
            );
            append_check(
                settings_sub,
                ID_HOTKEY,
                "Global Hotkey (Ctrl+Alt+B)",
                st.config.hotkey_enabled,
            );
            append_check(
                settings_sub,
                ID_REMEMBER,
                "Remember Position & Mode",
                st.config.remember_settings,
            );
            append_check(
                settings_sub,
                ID_STARTUP,
                "Start with Windows",
                st.start_with_windows,
            );

            append_submenu(menu, settings_sub, "Settings");
            append_item(menu, ID_OPEN_SETTINGS, "Open Settings...");
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            append_item(menu, ID_QUIT, "Quit");
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(tray_hwnd);
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY).0,
            pt.x,
            pt.y,
            tray_hwnd,
            None,
        );
        let _ = PostMessageW(tray_hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        let id = cmd.0 as usize;
        if id == 0 {
            return;
        }
        if id == ID_TOGGLE_ENABLED {
            let mut st = cell.borrow_mut();
            let next = !st.config.enabled;
            st.set_enabled(next);
        } else if (ID_MODE_BASE..ID_MODE_BASE + BlurMode::ALL.len()).contains(&id) {
            if let Some(mode) = BlurMode::from_index(id - ID_MODE_BASE) {
                let mut st = cell.borrow_mut();
                if !st.config.enabled {
                    st.set_enabled(true);
                }
                st.set_mode(mode, true);
            }
        } else if id == ID_SIDE_LEFT {
            cell.borrow_mut().set_side(ScreenSide::Left);
        } else if id == ID_SIDE_RIGHT {
            cell.borrow_mut().set_side(ScreenSide::Right);
        } else if id == ID_SIDE_TOP {
            cell.borrow_mut().set_side(ScreenSide::Top);
        } else if id == ID_SIDE_BOTTOM {
            cell.borrow_mut().set_side(ScreenSide::Bottom);
        } else if id == ID_RESET_POS {
            cell.borrow_mut().reset_defaults();
        } else if id == ID_AUTO_APPS {
            let mut st = cell.borrow_mut();
            st.config.auto_trigger_enabled = !st.config.auto_trigger_enabled;
            st.sync_auto_watcher();
            st.config.save();
            st.notify_changed();
        } else if id == ID_HIDE_CAPTURE {
            let mut st = cell.borrow_mut();
            st.config.exclude_from_capture = !st.config.exclude_from_capture;
            st.sync_capture_affinity();
            st.config.save();
            st.notify_changed();
        } else if id == ID_HOTKEY {
            let mut st = cell.borrow_mut();
            st.config.hotkey_enabled = !st.config.hotkey_enabled;
            st.sync_hotkey();
            st.config.save();
            st.notify_changed();
        } else if id == ID_REMEMBER {
            let mut st = cell.borrow_mut();
            st.config.remember_settings = !st.config.remember_settings;
            st.config.save();
            st.notify_changed();
        } else if id == ID_STARTUP {
            let mut st = cell.borrow_mut();
            let target = !st.start_with_windows;
            if set_startup_enabled(target) {
                st.start_with_windows = target;
            }
            st.notify_changed();
        } else if id == ID_MON_PRIMARY {
            let mut st = cell.borrow_mut();
            st.config.monitor = MonitorTarget::Primary;
            st.refresh_monitor();
            st.config.save();
            st.notify_changed();
        } else if id >= ID_MON_DEVICE_BASE && id < ID_MON_DEVICE_BASE + monitors.len() {
            let dev = monitors[id - ID_MON_DEVICE_BASE].device_name.clone();
            let mut st = cell.borrow_mut();
            st.config.monitor = MonitorTarget::Device(dev);
            st.refresh_monitor();
            st.config.save();
            st.notify_changed();
        } else if id == ID_OPEN_SETTINGS {
            let _ = PostMessageW(overlay_hwnd, WM_APP_OPEN_SETTINGS, WPARAM(0), LPARAM(0));
        } else if id == ID_QUIT {
            let _ = PostMessageW(overlay_hwnd, WM_APP_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn append_item(menu: HMENU, id: usize, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(wide.as_ptr()));
}

unsafe fn append_check(menu: HMENU, id: usize, text: &str, checked: bool) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = if checked {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING | MF_UNCHECKED
    };
    let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
}

unsafe fn append_radio(menu: HMENU, id: usize, text: &str, checked: bool) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let mut flags = MF_STRING | MF_BYCOMMAND;
    if checked {
        flags |= MF_CHECKED;
    }
    let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
    if checked {
        let mii = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE,
            fType: MFT_RADIOCHECK,
            fState: MFS_CHECKED,
            ..Default::default()
        };
        let _ = SetMenuItemInfoW(menu, id as u32, false, &mii);
    }
}

unsafe fn append_submenu(parent: HMENU, sub: HMENU, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let _ = AppendMenuW(parent, MF_POPUP, sub.0 as usize, PCWSTR(wide.as_ptr()));
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AppState>;
    if !ptr.is_null() {
        let cell = &*ptr;
        if msg == WM_APP_TRAY {
            handle_tray_message(cell, lparam);
            return LRESULT(0);
        }
        let tb_msg = cell
            .try_borrow()
            .map(|st| st.taskbar_created_msg)
            .unwrap_or(0);
        if tb_msg != 0 && msg == tb_msg {
            recreate_tray(cell);
            return LRESULT(0);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn enable_dark_mode_menus() {
    unsafe {
        if let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) {
            if let Some(p) = GetProcAddress(ux, PCSTR(135 as *const u8)) {
                let set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32 =
                    std::mem::transmute(p);
                set_preferred_app_mode(1);
            }
            if let Some(p) = GetProcAddress(ux, PCSTR(136 as *const u8)) {
                let flush_menu_themes: unsafe extern "system" fn() = std::mem::transmute(p);
                flush_menu_themes();
            }
        }
    }
}
