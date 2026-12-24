use crate::config::{
    default_watched_apps, enumerate_monitors, set_startup_enabled, MonitorTarget, ScreenSide,
};
use crate::modes::BlurMode;
use crate::overlay::{AppState, WM_APP_STATE_SYNC};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory1, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, UpdateWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WIN_W_DIP: f32 = 440.0;
const WIN_H_DIP: f32 = 684.0;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_CHAR_MSG: u32 = 0x0102;
const WM_KEYDOWN_MSG: u32 = 0x0100;
const TIMER_CARET_ID: usize = 10;

const SUGGESTIONS: [&str; 8] = [
    "zoom", "outlook", "reddit", "x.com", "notion", "messages", "wechat", "skype",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    AutoApps,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlId {
    ToggleEnabled,
    TabGeneral,
    TabAutoApps,
    Mode(usize),
    SliderCoverage,
    SliderIntensity,
    Side(usize),
    CycleMonitor,
    ToggleRemember,
    ToggleStartup,
    ToggleCapture,
    ToggleHotkey,
    ToggleAutoApps,
    RemoveApp(usize),
    InputBox,
    AddAppBtn,
    QuickAdd(usize),
    FooterAction,
}

struct HitRect {
    id: ControlId,
    rect: D2D_RECT_F,
}

struct SettingsUi {
    app: Rc<RefCell<AppState>>,
    hwnd: HWND,
    dpi: f32,
    dark: bool,
    tab: Tab,
    d2d: ID2D1Factory1,
    dwrite: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    hover: Option<ControlId>,
    active_slider: Option<ControlId>,
    tracking_leave: bool,
    input_focused: bool,
    input_text: String,
    caret_epoch: Instant,
    hits: Vec<HitRect>,
}

struct Theme {
    bg: D2D1_COLOR_F,
    surface: D2D1_COLOR_F,
    card: D2D1_COLOR_F,
    card_hover: D2D1_COLOR_F,
    card_selected: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    divider: D2D1_COLOR_F,
    accent: D2D1_COLOR_F,
    accent_text: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    muted: D2D1_COLOR_F,
    track: D2D1_COLOR_F,
    thumb: D2D1_COLOR_F,
    switch_off: D2D1_COLOR_F,
    ok: D2D1_COLOR_F,
}

impl Theme {
    fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                bg: rgba(17, 18, 22, 1.0),
                surface: rgba(24, 26, 32, 1.0),
                card: rgba(31, 34, 41, 1.0),
                card_hover: rgba(40, 44, 53, 1.0),
                card_selected: rgba(37, 52, 82, 0.90),
                border: rgba(49, 53, 64, 1.0),
                divider: rgba(40, 43, 52, 1.0),
                accent: rgba(96, 165, 250, 1.0),
                accent_text: rgba(14, 20, 32, 1.0),
                text: rgba(242, 244, 248, 1.0),
                muted: rgba(144, 151, 166, 1.0),
                track: rgba(50, 54, 65, 1.0),
                thumb: rgba(248, 250, 252, 1.0),
                switch_off: rgba(58, 62, 74, 1.0),
                ok: rgba(74, 222, 128, 1.0),
            }
        } else {
            Self {
                bg: rgba(244, 246, 250, 1.0),
                surface: rgba(255, 255, 255, 1.0),
                card: rgba(249, 250, 253, 1.0),
                card_hover: rgba(237, 241, 248, 1.0),
                card_selected: rgba(224, 237, 255, 1.0),
                border: rgba(214, 220, 230, 1.0),
                divider: rgba(230, 234, 240, 1.0),
                accent: rgba(37, 99, 235, 1.0),
                accent_text: rgba(255, 255, 255, 1.0),
                text: rgba(20, 23, 30, 1.0),
                muted: rgba(98, 108, 124, 1.0),
                track: rgba(212, 218, 228, 1.0),
                thumb: rgba(255, 255, 255, 1.0),
                switch_off: rgba(188, 195, 208, 1.0),
                ok: rgba(22, 163, 74, 1.0),
            }
        }
    }
}

pub fn open_settings(cell: &RefCell<AppState>) {
    unsafe {
        let existing = cell.borrow().settings_hwnd;
        if !existing.is_invalid() && IsWindow(existing).as_bool() {
            let _ = ShowWindow(existing, SW_SHOWNORMAL);
            let _ = SetWindowPos(existing, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(existing);
            let _ = InvalidateRect(existing, None, false);
            return;
        }

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls = w!("BlurBarSettingsClass");
        let icon = LoadIconW(hinst, PCWSTR(1 as *const u16)).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(settings_wndproc),
            hInstance: hinst.into(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: cls,
            ..Default::default()
        });

        let mon = cell.borrow().monitor.clone();
        let dpi = mon.dpi as f32;
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let ex_style = WS_EX_TOPMOST;

        let mut wr = RECT {
            left: 0,
            top: 0,
            right: (WIN_W_DIP * dpi / 96.0).round() as i32,
            bottom: (WIN_H_DIP * dpi / 96.0).round() as i32,
        };
        let _ = AdjustWindowRectExForDpi(&mut wr, style, false, ex_style, mon.dpi);
        let win_w = wr.right - wr.left;
        let win_h = wr.bottom - wr.top;
        let x = mon.rect.left + (mon.width() - win_w) / 2;
        let y = mon.rect.top + (mon.height() - win_h) / 2;

        let overlay_hwnd = cell.borrow().overlay_hwnd;
        let raw_ptr = GetWindowLongPtrW(overlay_hwnd, GWLP_USERDATA) as *const RefCell<AppState>;
        if raw_ptr.is_null() {
            return;
        }
        let app_rc = Rc::from_raw(raw_ptr);
        let app_clone = app_rc.clone();
        std::mem::forget(app_rc);

        let ui = Box::new(SettingsUi {
            app: app_clone,
            hwnd: HWND::default(),
            dpi,
            dark: system_uses_dark_mode(),
            tab: Tab::General,
            d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap(),
            dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap(),
            rt: None,
            hover: None,
            active_slider: None,
            tracking_leave: false,
            input_focused: false,
            input_text: String::new(),
            caret_epoch: Instant::now(),
            hits: Vec::new(),
        });
        let ui_ptr = Box::into_raw(ui);

        if let Ok(hwnd) = CreateWindowExW(
            ex_style,
            cls,
            w!("BlurBar Settings"),
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            hinst,
            Some(ui_ptr as *const _),
        ) {
            if !icon.is_invalid() {
                let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(icon.0 as isize));
                let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon.0 as isize));
            }
            apply_dwm_theme(hwnd, (*ui_ptr).dark);
            cell.borrow_mut().settings_hwnd = hwnd;
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
            let _ = UpdateWindow(hwnd);
        } else {
            let _ = Box::from_raw(ui_ptr);
        }
    }
}

unsafe fn apply_dwm_theme(hwnd: HWND, dark: bool) {
    let val: i32 = if dark { 1 } else { 0 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &val as *const _ as *const _,
        std::mem::size_of::<i32>() as u32,
    );
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        &corner as *const _ as *const _,
        std::mem::size_of::<i32>() as u32,
    );
}

fn system_uses_dark_mode() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return true;
        }
        let mut val: u32 = 0;
        let mut sz: u32 = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            None,
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut sz),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok {
            val == 0
        } else {
            true
        }
    }
}

impl SettingsUi {
    fn ensure_rt(&mut self) -> Result<&ID2D1HwndRenderTarget> {
        if self.rt.is_none() {
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(self.hwnd, &mut rc);
            }
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: self.hwnd,
                pixelSize: D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = unsafe { self.d2d.CreateHwndRenderTarget(&rt_props, &hwnd_props)? };
            unsafe {
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
            self.rt = Some(rt);
        }
        Ok(self.rt.as_ref().unwrap())
    }

    fn push_hit(&mut self, id: ControlId, rect: D2D_RECT_F) {
        self.hits.push(HitRect { id, rect });
    }

    fn render(&mut self) {
        self.dark = system_uses_dark_mode();
        self.hits.clear();
        if self.ensure_rt().is_err() {
            return;
        }
        let rt = self.rt.as_ref().unwrap().clone();
        let t = Theme::for_mode(self.dark);

        let st = self.app.borrow();
        let enabled = st.config.enabled;
        let active_mode = st.config.mode;
        let coverage = st.config.coverage;
        let intensity = st.config.intensity;
        let side = st.config.side;
        let remember = st.config.remember_settings;
        let startup = st.start_with_windows;
        let capture = st.config.exclude_from_capture;
        let hotkey = st.config.hotkey_enabled;
        let auto_enabled = st.config.auto_trigger_enabled;
        let watched_apps = st.config.watched_apps.clone();
        let active_app = st.active_app_name.clone();
        let mon_label = match &st.config.monitor {
            MonitorTarget::Primary => "Primary (Auto)".to_string(),
            MonitorTarget::Device(d) => {
                let mons = enumerate_monitors();
                mons.iter()
                    .enumerate()
                    .find(|(_, m)| &m.device_name == d)
                    .map(|(i, m)| m.label(i))
                    .unwrap_or_else(|| "Primary (Auto)".to_string())
            }
        };
        drop(st);

        let f_title = self.text_format(19.0, DWRITE_FONT_WEIGHT_SEMI_BOLD);
        let f_sub = self.text_format(11.5, DWRITE_FONT_WEIGHT_NORMAL);
        let f_sec = self.text_format(10.0, DWRITE_FONT_WEIGHT_SEMI_BOLD);
        let f_lbl = self.text_format(12.5, DWRITE_FONT_WEIGHT_MEDIUM);
        let f_small = self.text_format(11.0, DWRITE_FONT_WEIGHT_NORMAL);
        let f_chip = self.text_format(11.5, DWRITE_FONT_WEIGHT_MEDIUM);

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&t.bg));

            let b_text = rt.CreateSolidColorBrush(&t.text, None).unwrap();
            let b_muted = rt.CreateSolidColorBrush(&t.muted, None).unwrap();
            let b_accent = rt.CreateSolidColorBrush(&t.accent, None).unwrap();
            let b_accent_txt = rt.CreateSolidColorBrush(&t.accent_text, None).unwrap();
            let b_surface = rt.CreateSolidColorBrush(&t.surface, None).unwrap();
            let b_card = rt.CreateSolidColorBrush(&t.card, None).unwrap();
            let b_hover = rt.CreateSolidColorBrush(&t.card_hover, None).unwrap();
            let b_sel = rt.CreateSolidColorBrush(&t.card_selected, None).unwrap();
            let b_border = rt.CreateSolidColorBrush(&t.border, None).unwrap();
            let b_div = rt.CreateSolidColorBrush(&t.divider, None).unwrap();
            let b_track = rt.CreateSolidColorBrush(&t.track, None).unwrap();
            let b_thumb = rt.CreateSolidColorBrush(&t.thumb, None).unwrap();
            let b_sw_off = rt.CreateSolidColorBrush(&t.switch_off, None).unwrap();
            let b_ok = rt.CreateSolidColorBrush(&t.ok, None).unwrap();

            // 1. Header with mini BlurBar logo
            draw_logo(&rt, 22.0, 20.0, 34.0, &b_border);
            if let Ok(f) = &f_title {
                draw_str(&rt, "BlurBar", f, rect_f(66.0, 16.0, 300.0, 39.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
            if let Ok(f) = &f_sub {
                draw_str(&rt, "Native screen privacy overlay", f, rect_f(66.0, 38.0, 310.0, 56.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
            let sw_master = rect_f(374.0, 25.0, 418.0, 49.0);
            draw_switch(&rt, sw_master, enabled, &b_accent, &b_sw_off, &b_thumb);
            self.push_hit(ControlId::ToggleEnabled, rect_f(368.0, 19.0, 424.0, 55.0));

            // 2. Segmented Tab Bar
            let tab_bar = rect_f(22.0, 68.0, 418.0, 102.0);
            rt.FillRoundedRectangle(&rrect(tab_bar, 10.0), &b_surface);
            rt.DrawRoundedRectangle(&rrect(tab_bar, 10.0), &b_border, 1.0, None);
            let t_gen = rect_f(25.0, 71.0, 219.0, 99.0);
            let t_app = rect_f(221.0, 71.0, 415.0, 99.0);
            if self.tab == Tab::General {
                rt.FillRoundedRectangle(&rrect(t_gen, 8.0), &b_sel);
                rt.DrawRoundedRectangle(&rrect(t_gen, 8.0), &b_accent, 1.0, None);
            } else if self.hover == Some(ControlId::TabGeneral) {
                rt.FillRoundedRectangle(&rrect(t_gen, 8.0), &b_hover);
            }
            if self.tab == Tab::AutoApps {
                rt.FillRoundedRectangle(&rrect(t_app, 8.0), &b_sel);
                rt.DrawRoundedRectangle(&rrect(t_app, 8.0), &b_accent, 1.0, None);
            } else if self.hover == Some(ControlId::TabAutoApps) {
                rt.FillRoundedRectangle(&rrect(t_app, 8.0), &b_hover);
            }
            if let Ok(f) = &f_lbl {
                draw_str(&rt, "General", f, t_gen, if self.tab == Tab::General { &b_text } else { &b_muted }, DWRITE_TEXT_ALIGNMENT_CENTER);
                let app_lbl = if auto_enabled {
                    format!("Auto-Apps ({})", watched_apps.len())
                } else {
                    "Auto-Apps".to_string()
                };
                draw_str(&rt, &app_lbl, f, t_app, if self.tab == Tab::AutoApps { &b_text } else { &b_muted }, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            self.push_hit(ControlId::TabGeneral, t_gen);
            self.push_hit(ControlId::TabAutoApps, t_app);

            if self.tab == Tab::General {
                // Modes grid (2x3)
                if let Ok(f) = &f_sec {
                    draw_str(&rt, "BLUR MODE", f, rect_f(24.0, 114.0, 418.0, 130.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                for (i, mode) in BlurMode::ALL.iter().enumerate() {
                    let col = (i % 2) as f32;
                    let row = (i / 2) as f32;
                    let r = rect_f(22.0 + col * 203.0, 134.0 + row * 56.0, 215.0 + col * 203.0, 182.0 + row * 56.0);
                    let selected = *mode == active_mode;
                    let hovered = self.hover == Some(ControlId::Mode(i));
                    let bg = if selected { &b_sel } else if hovered { &b_hover } else { &b_surface };
                    let bd = if selected { &b_accent } else { &b_border };
                    rt.FillRoundedRectangle(&rrect(r, 11.0), bg);
                    rt.DrawRoundedRectangle(&rrect(r, 11.0), bd, if selected { 1.5 } else { 1.0 }, None);

                    draw_mode_swatch(&rt, r.left + 12.0, r.top + 11.0, 26.0, *mode, &b_border);

                    if let Ok(f) = &f_lbl {
                        draw_str(&rt, mode.display_name(), f, rect_f(r.left + 48.0, r.top + 7.0, r.right - 10.0, r.top + 25.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    if let Ok(f) = &f_small {
                        draw_str(&rt, mode.subtitle(), f, rect_f(r.left + 48.0, r.top + 24.0, r.right - 10.0, r.top + 41.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    self.push_hit(ControlId::Mode(i), r);
                }

                // Adjustments card
                if let Ok(f) = &f_sec {
                    draw_str(&rt, "ADJUSTMENTS", f, rect_f(24.0, 310.0, 418.0, 326.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                let adj = rect_f(22.0, 330.0, 418.0, 424.0);
                rt.FillRoundedRectangle(&rrect(adj, 12.0), &b_surface);
                rt.DrawRoundedRectangle(&rrect(adj, 12.0), &b_border, 1.0, None);
                if let Ok(f) = &f_lbl {
                    draw_str(&rt, "Coverage", f, rect_f(38.0, 339.0, 220.0, 357.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                    draw_str(&rt, &format!("{}%", coverage.round() as i32), f, rect_f(310.0, 339.0, 402.0, 357.0), &b_muted, DWRITE_TEXT_ALIGNMENT_TRAILING);
                }
                draw_slider(&rt, 38.0, 402.0, 366.0, (coverage - 1.0) / 98.0, self.hover == Some(ControlId::SliderCoverage), &b_track, &b_accent, &b_thumb);
                self.push_hit(ControlId::SliderCoverage, rect_f(30.0, 354.0, 410.0, 378.0));

                if let Ok(f) = &f_lbl {
                    draw_str(&rt, "Intensity", f, rect_f(38.0, 383.0, 220.0, 401.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                    draw_str(&rt, &format!("{}%", (intensity * 100.0).round() as i32), f, rect_f(310.0, 383.0, 402.0, 401.0), &b_muted, DWRITE_TEXT_ALIGNMENT_TRAILING);
                }
                draw_slider(&rt, 38.0, 402.0, 410.0, intensity, self.hover == Some(ControlId::SliderIntensity), &b_track, &b_accent, &b_thumb);
                self.push_hit(ControlId::SliderIntensity, rect_f(30.0, 398.0, 410.0, 422.0));

                // Orientation (Left / Right / Top / Bottom)
                if let Ok(f) = &f_sec {
                    draw_str(&rt, "ORIENTATION", f, rect_f(24.0, 434.0, 418.0, 450.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                for (idx, s) in ScreenSide::ALL.iter().enumerate() {
                    let bx = 22.0 + idx as f32 * 100.5;
                    let r = rect_f(bx, 454.0, bx + 94.5, 486.0);
                    let sel = *s == side;
                    let hov = self.hover == Some(ControlId::Side(idx));
                    rt.FillRoundedRectangle(&rrect(r, 9.0), if sel { &b_sel } else if hov { &b_hover } else { &b_surface });
                    rt.DrawRoundedRectangle(&rrect(r, 9.0), if sel { &b_accent } else { &b_border }, if sel { 1.4 } else { 1.0 }, None);
                    draw_side_glyph(&rt, r.left + 9.0, r.top + 9.0, *s, if sel { &b_accent } else { &b_muted }, &b_border);
                    if let Ok(f) = &f_small {
                        draw_str(&rt, s.label(), f, rect_f(r.left + 29.0, r.top, r.right - 4.0, r.bottom), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    self.push_hit(ControlId::Side(idx), r);
                }

                // Display + Preferences card
                let pref = rect_f(22.0, 498.0, 418.0, 639.0);
                rt.FillRoundedRectangle(&rrect(pref, 12.0), &b_surface);
                rt.DrawRoundedRectangle(&rrect(pref, 12.0), &b_border, 1.0, None);

                // Display row
                let mon_btn = rect_f(210.0, 505.0, 404.0, 529.0);
                if let Ok(f) = &f_small {
                    draw_str(&rt, "Display", f, rect_f(38.0, 504.0, 180.0, 530.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                rt.FillRoundedRectangle(&rrect(mon_btn, 7.0), if self.hover == Some(ControlId::CycleMonitor) { &b_hover } else { &b_card });
                rt.DrawRoundedRectangle(&rrect(mon_btn, 7.0), &b_border, 1.0, None);
                if let Ok(f) = &f_small {
                    draw_str(&rt, &mon_label, f, mon_btn, &b_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                self.push_hit(ControlId::CycleMonitor, mon_btn);

                let rows: [(&str, bool, ControlId); 4] = [
                    ("Remember position & mode", remember, ControlId::ToggleRemember),
                    ("Start with Windows", startup, ControlId::ToggleStartup),
                    ("Hide from screen capture", capture, ControlId::ToggleCapture),
                    ("Shortcut (Ctrl+Alt+B)", hotkey, ControlId::ToggleHotkey),
                ];
                for (i, (label, val, cid)) in rows.iter().enumerate() {
                    let y = 536.0 + i as f32 * 25.5;
                    rt.DrawLine(D2D_POINT_2F { x: 38.0, y }, D2D_POINT_2F { x: 404.0, y }, &b_div, 0.75, None);
                    if let Ok(f) = &f_small {
                        draw_str(&rt, label, f, rect_f(38.0, y + 3.0, 340.0, y + 23.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    draw_switch(&rt, rect_f(368.0, y + 5.0, 402.0, y + 21.0), *val, &b_accent, &b_sw_off, &b_thumb);
                    self.push_hit(*cid, rect_f(28.0, y + 1.0, 410.0, y + 24.5));
                }
            } else {
                // Auto-Apps Tab
                let top_card = rect_f(22.0, 118.0, 418.0, 196.0);
                rt.FillRoundedRectangle(&rrect(top_card, 12.0), &b_surface);
                rt.DrawRoundedRectangle(&rrect(top_card, 12.0), &b_border, 1.0, None);
                if let Ok(f) = &f_lbl {
                    draw_str(&rt, "Auto-show for social apps", f, rect_f(38.0, 128.0, 340.0, 150.0), &b_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                if let Ok(f) = &f_small {
                    draw_str(&rt, "Only shows BlurBar while a watched app or tab is focused", f, rect_f(38.0, 148.0, 344.0, 168.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                draw_switch(&rt, rect_f(362.0, 134.0, 402.0, 156.0), auto_enabled, &b_accent, &b_sw_off, &b_thumb);
                self.push_hit(ControlId::ToggleAutoApps, rect_f(354.0, 126.0, 410.0, 164.0));

                // Status row inside top card
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: 43.0, y: 180.0 }, radiusX: 3.8, radiusY: 3.8 }, if auto_enabled { &b_ok } else { &b_muted });
                let status_str = if auto_enabled {
                    if active_app.is_empty() {
                        format!("Watching {} apps & browser tabs", watched_apps.len())
                    } else {
                        format!("Watching {} apps · Last: {}", watched_apps.len(), active_app)
                    }
                } else {
                    "Paused — BlurBar stays visible until toggled".to_string()
                };
                if let Ok(f) = &f_small {
                    draw_str(&rt, &status_str, f, rect_f(53.0, 171.0, 404.0, 189.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }

                // Watched apps chips
                if let Ok(f) = &f_sec {
                    draw_str(&rt, "WATCHED APPS & TAB KEYWORDS", f, rect_f(24.0, 212.0, 418.0, 228.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                let chips_box = rect_f(22.0, 232.0, 418.0, 404.0);
                rt.FillRoundedRectangle(&rrect(chips_box, 12.0), &b_surface);
                rt.DrawRoundedRectangle(&rrect(chips_box, 12.0), &b_border, 1.0, None);

                let mut cx = 36.0;
                let mut cy = 246.0;
                for (idx, app) in watched_apps.iter().enumerate() {
                    let cw = (app.len() as f32 * 6.8 + 34.0).clamp(62.0, 170.0);
                    if cx + cw > 404.0 {
                        cx = 36.0;
                        cy += 34.0;
                    }
                    if cy + 26.0 > 394.0 {
                        break;
                    }
                    let cr = rect_f(cx, cy, cx + cw, cy + 26.0);
                    let hov = self.hover == Some(ControlId::RemoveApp(idx));
                    rt.FillRoundedRectangle(&rrect(cr, 13.0), if hov { &b_sel } else { &b_card });
                    rt.DrawRoundedRectangle(&rrect(cr, 13.0), if hov { &b_accent } else { &b_border }, 1.0, None);
                    if let Ok(f) = &f_chip {
                        draw_str(&rt, &format!("{app}  ×"), f, cr, &b_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                    }
                    self.push_hit(ControlId::RemoveApp(idx), cr);
                    cx += cw + 8.0;
                }
                if watched_apps.is_empty() {
                    if let Ok(f) = &f_small {
                        draw_str(&rt, "No watched apps yet. Add one below.", f, chips_box, &b_muted, DWRITE_TEXT_ALIGNMENT_CENTER);
                    }
                }

                // Add custom app input
                if let Ok(f) = &f_sec {
                    draw_str(&rt, "ADD APP", f, rect_f(24.0, 420.0, 418.0, 436.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                let inp = rect_f(22.0, 440.0, 342.0, 474.0);
                rt.FillRoundedRectangle(&rrect(inp, 9.0), &b_surface);
                rt.DrawRoundedRectangle(
                    &rrect(inp, 9.0),
                    if self.input_focused { &b_accent } else { &b_border },
                    if self.input_focused { 1.5 } else { 1.0 },
                    None,
                );
                let show_caret = self.input_focused && ((self.caret_epoch.elapsed().as_millis() / 520) % 2 == 0);
                let display = if self.input_text.is_empty() && !self.input_focused {
                    "Type exe or title (e.g. whatsapp)".to_string()
                } else if show_caret {
                    format!("{}|", self.input_text)
                } else {
                    self.input_text.clone()
                };
                if let Ok(f) = &f_lbl {
                    let color_b = if self.input_text.is_empty() && !self.input_focused { &b_muted } else { &b_text };
                    draw_str(&rt, &display, f, rect_f(34.0, 440.0, 330.0, 474.0), color_b, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                self.push_hit(ControlId::InputBox, inp);

                let add_btn = rect_f(350.0, 440.0, 418.0, 474.0);
                rt.FillRoundedRectangle(&rrect(add_btn, 9.0), &b_accent);
                if let Ok(f) = &f_lbl {
                    draw_str(&rt, "Add", f, add_btn, &b_accent_txt, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                self.push_hit(ControlId::AddAppBtn, add_btn);

                // Quick add suggestions
                if let Ok(f) = &f_sec {
                    draw_str(&rt, "QUICK ADD", f, rect_f(24.0, 492.0, 418.0, 508.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
                }
                let mut sx = 22.0;
                let mut sy = 514.0;
                for (si, sug) in SUGGESTIONS.iter().enumerate() {
                    if watched_apps.iter().any(|a| a == sug) {
                        continue;
                    }
                    let sw = (sug.len() as f32 * 7.0 + 30.0).max(66.0);
                    if sx + sw > 418.0 {
                        sx = 22.0;
                        sy += 34.0;
                    }
                    let sr = rect_f(sx, sy, sx + sw, sy + 26.0);
                    let hov = self.hover == Some(ControlId::QuickAdd(si));
                    rt.FillRoundedRectangle(&rrect(sr, 13.0), if hov { &b_hover } else { &b_surface });
                    rt.DrawRoundedRectangle(&rrect(sr, 13.0), if hov { &b_accent } else { &b_border }, 1.0, None);
                    if let Ok(f) = &f_small {
                        draw_str(&rt, &format!("+ {sug}"), f, sr, &b_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                    }
                    self.push_hit(ControlId::QuickAdd(si), sr);
                    sx += sw + 8.0;
                }
            }

            // Footer
            if let Ok(f) = &f_small {
                draw_str(&rt, "Pure Rust · Hold bar to peek underneath", f, rect_f(22.0, 649.0, 292.0, 673.0), &b_muted, DWRITE_TEXT_ALIGNMENT_LEADING);
            }
            let foot_btn = rect_f(306.0, 648.0, 418.0, 673.0);
            rt.FillRoundedRectangle(&rrect(foot_btn, 8.0), if self.hover == Some(ControlId::FooterAction) { &b_hover } else { &b_surface });
            rt.DrawRoundedRectangle(&rrect(foot_btn, 8.0), &b_border, 1.0, None);
            let foot_lbl = if self.tab == Tab::General {
                "Reset defaults"
            } else {
                "Reset app list"
            };
            if let Ok(f) = &f_small {
                draw_str(&rt, foot_lbl, f, foot_btn, &b_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            self.push_hit(ControlId::FooterAction, foot_btn);

            if rt.EndDraw(None, None).is_err() {
                self.rt = None;
            }
        }
    }

    fn text_format(&self, size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        unsafe {
            let f = self.dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-US"),
            )?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(f)
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<ControlId> {
        for h in self.hits.iter().rev() {
            if x >= h.rect.left && x <= h.rect.right && y >= h.rect.top && y <= h.rect.bottom {
                return Some(h.id);
            }
        }
        None
    }

    fn apply_slider(&self, cid: ControlId, x: f32) {
        let t = ((x - 38.0) / (402.0 - 38.0)).clamp(0.0, 1.0);
        let mut st = self.app.borrow_mut();
        match cid {
            ControlId::SliderCoverage => st.set_coverage_from_ui(1.0 + t * 98.0),
            ControlId::SliderIntensity => st.set_intensity_from_ui(t),
            _ => {}
        }
    }

    fn submit_input_app(&mut self) {
        let txt = self.input_text.trim().to_string();
        if txt.is_empty() {
            return;
        }
        let mut st = self.app.borrow_mut();
        if st.config.add_watched_app(&txt) {
            st.config.save();
            st.evaluate_foreground_app();
            st.notify_changed();
        }
        drop(st);
        self.input_text.clear();
    }

    fn set_input_focus(&mut self, focused: bool) {
        if self.input_focused == focused {
            return;
        }
        self.input_focused = focused;
        self.caret_epoch = Instant::now();
        unsafe {
            if focused {
                let _ = SetTimer(self.hwnd, TIMER_CARET_ID, 520, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_CARET_ID);
            }
        }
    }

    fn handle_click(&mut self, cid: ControlId, x: f32) {
        if cid != ControlId::InputBox && cid != ControlId::AddAppBtn {
            self.set_input_focus(false);
        }
        match cid {
            ControlId::ToggleEnabled => {
                let mut st = self.app.borrow_mut();
                let next = !st.config.enabled;
                st.set_enabled(next);
            }
            ControlId::TabGeneral => {
                self.tab = Tab::General;
                self.set_input_focus(false);
            }
            ControlId::TabAutoApps => {
                self.tab = Tab::AutoApps;
            }
            ControlId::Mode(i) => {
                if let Some(m) = BlurMode::from_index(i) {
                    let mut st = self.app.borrow_mut();
                    if !st.config.enabled {
                        st.set_enabled(true);
                    }
                    st.set_mode(m, true);
                }
            }
            ControlId::SliderCoverage | ControlId::SliderIntensity => {
                self.active_slider = Some(cid);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_slider(cid, x);
            }
            ControlId::Side(i) => {
                if let Some(&s) = ScreenSide::ALL.get(i) {
                    self.app.borrow_mut().set_side(s);
                }
            }
            ControlId::CycleMonitor => {
                let mons = enumerate_monitors();
                let mut st = self.app.borrow_mut();
                let next = match &st.config.monitor {
                    MonitorTarget::Primary => mons
                        .first()
                        .map(|m| MonitorTarget::Device(m.device_name.clone()))
                        .unwrap_or(MonitorTarget::Primary),
                    MonitorTarget::Device(cur) => {
                        match mons.iter().position(|m| &m.device_name == cur) {
                            Some(i) if i + 1 < mons.len() => {
                                MonitorTarget::Device(mons[i + 1].device_name.clone())
                            }
                            _ => MonitorTarget::Primary,
                        }
                    }
                };
                st.config.monitor = next;
                st.refresh_monitor();
                st.config.save();
                st.notify_changed();
            }
            ControlId::ToggleRemember => {
                let mut st = self.app.borrow_mut();
                st.config.remember_settings = !st.config.remember_settings;
                st.config.save();
                st.notify_changed();
            }
            ControlId::ToggleStartup => {
                let mut st = self.app.borrow_mut();
                let next = !st.start_with_windows;
                if set_startup_enabled(next) {
                    st.start_with_windows = next;
                }
                st.notify_changed();
            }
            ControlId::ToggleCapture => {
                let mut st = self.app.borrow_mut();
                st.config.exclude_from_capture = !st.config.exclude_from_capture;
                st.sync_capture_affinity();
                st.config.save();
                st.notify_changed();
            }
            ControlId::ToggleHotkey => {
                let mut st = self.app.borrow_mut();
                st.config.hotkey_enabled = !st.config.hotkey_enabled;
                st.sync_hotkey();
                st.config.save();
                st.notify_changed();
            }
            ControlId::ToggleAutoApps => {
                let mut st = self.app.borrow_mut();
                st.config.auto_trigger_enabled = !st.config.auto_trigger_enabled;
                st.sync_auto_watcher();
                st.config.save();
                st.notify_changed();
            }
            ControlId::RemoveApp(idx) => {
                let mut st = self.app.borrow_mut();
                if st.config.remove_watched_app(idx) {
                    st.config.save();
                    st.evaluate_foreground_app();
                    st.notify_changed();
                }
            }
            ControlId::InputBox => {
                self.set_input_focus(true);
            }
            ControlId::AddAppBtn => {
                self.submit_input_app();
            }
            ControlId::QuickAdd(si) => {
                if let Some(&sug) = SUGGESTIONS.get(si) {
                    let mut st = self.app.borrow_mut();
                    if st.config.add_watched_app(sug) {
                        st.config.save();
                        st.evaluate_foreground_app();
                        st.notify_changed();
                    }
                }
            }
            ControlId::FooterAction => {
                if self.tab == Tab::General {
                    self.app.borrow_mut().reset_defaults();
                } else {
                    let mut st = self.app.borrow_mut();
                    st.config.watched_apps = default_watched_apps();
                    st.config.save();
                    st.evaluate_foreground_app();
                    st.notify_changed();
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }
}

unsafe fn draw_logo(
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    sz: f32,
    border: &ID2D1SolidColorBrush,
) {
    let outer = rect_f(x, y, x + sz, y + sz);
    let b_left = rt.CreateSolidColorBrush(&rgba(86, 114, 168, 1.0), None).unwrap();
    let b_right = rt.CreateSolidColorBrush(&rgba(24, 24, 48, 1.0), None).unwrap();
    let b_line = rt.CreateSolidColorBrush(&rgba(182, 200, 232, 0.78), None).unwrap();
    let b_bar = rt.CreateSolidColorBrush(&rgba(232, 240, 252, 0.96), None).unwrap();
    rt.FillRoundedRectangle(&rrect(outer, sz * 0.25), &b_right);
    rt.FillRoundedRectangle(&rrect(rect_f(x + sz * 0.44, y + sz * 0.28, x + sz * 0.80, y + sz * 0.37), 2.0), &b_line);
    rt.FillRoundedRectangle(&rrect(rect_f(x + sz * 0.44, y + sz * 0.46, x + sz * 0.86, y + sz * 0.55), 2.0), &b_line);
    rt.FillRoundedRectangle(&rrect(rect_f(x + sz * 0.44, y + sz * 0.64, x + sz * 0.72, y + sz * 0.73), 2.0), &b_line);
    rt.PushAxisAlignedClip(&rect_f(x, y, x + sz * 0.46, y + sz), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    rt.FillRoundedRectangle(&rrect(outer, sz * 0.25), &b_left);
    rt.PopAxisAlignedClip();
    let bx = x + sz * 0.46;
    rt.FillRectangle(&rect_f(bx - 1.1, y + 1.0, bx + 1.1, y + sz - 1.0), &b_bar);
    rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: bx + 2.6, y: y + sz * 0.5 }, radiusX: 3.3, radiusY: 5.5 }, &b_bar);
    rt.DrawRoundedRectangle(&rrect(outer, sz * 0.25), border, 1.0, None);
}

unsafe fn draw_mode_swatch(
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    sz: f32,
    mode: BlurMode,
    border: &ID2D1SolidColorBrush,
) {
    let r = rect_f(x, y, x + sz, y + sz);
    let (lcol, rcol) = match mode {
        BlurMode::Tint => (rgba(14, 15, 18, 1.0), rgba(110, 118, 134, 1.0)),
        BlurMode::Frost => (rgba(165, 186, 218, 0.85), rgba(226, 234, 248, 1.0)),
        BlurMode::Acrylic => (rgba(68, 78, 102, 0.95), rgba(185, 198, 218, 0.95)),
        BlurMode::Smoked => (rgba(26, 30, 40, 1.0), rgba(86, 94, 110, 1.0)),
        BlurMode::Ice => (rgba(218, 232, 250, 1.0), rgba(244, 248, 255, 1.0)),
        BlurMode::Warm => (rgba(182, 108, 42, 0.95), rgba(238, 196, 138, 0.95)),
    };
    let bl = rt.CreateSolidColorBrush(&lcol, None).unwrap();
    let br = rt.CreateSolidColorBrush(&rcol, None).unwrap();
    let bar = rt.CreateSolidColorBrush(&rgba(240, 244, 250, 0.90), None).unwrap();
    rt.FillRoundedRectangle(&rrect(r, 7.0), &br);
    rt.PushAxisAlignedClip(&rect_f(x, y, x + sz * 0.55, y + sz), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    rt.FillRoundedRectangle(&rrect(r, 7.0), &bl);
    rt.PopAxisAlignedClip();
    rt.FillRectangle(&rect_f(x + sz * 0.55 - 0.8, y + 1.0, x + sz * 0.55 + 0.8, y + sz - 1.0), &bar);
    rt.DrawRoundedRectangle(&rrect(r, 7.0), border, 1.0, None);
}

unsafe fn draw_side_glyph(
    rt: &ID2D1HwndRenderTarget,
    x: f32,
    y: f32,
    side: ScreenSide,
    accent: &ID2D1SolidColorBrush,
    border: &ID2D1SolidColorBrush,
) {
    let r = rect_f(x, y, x + 15.0, y + 14.0);
    rt.DrawRoundedRectangle(&rrect(r, 3.0), border, 1.0, None);
    let fill = match side {
        ScreenSide::Left => rect_f(x + 1.5, y + 1.5, x + 7.5, y + 12.5),
        ScreenSide::Right => rect_f(x + 7.5, y + 1.5, x + 13.5, y + 12.5),
        ScreenSide::Top => rect_f(x + 1.5, y + 1.5, x + 13.5, y + 7.0),
        ScreenSide::Bottom => rect_f(x + 1.5, y + 7.0, x + 13.5, y + 12.5),
    };
    rt.FillRoundedRectangle(&rrect(fill, 1.5), accent);
}

unsafe fn draw_str(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    format: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
    align: DWRITE_TEXT_ALIGNMENT,
) {
    let _ = format.SetTextAlignment(align);
    let wide: Vec<u16> = text.encode_utf16().collect();
    rt.DrawText(
        &wide,
        format,
        &rect,
        brush,
        windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
        windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn draw_switch(
    rt: &ID2D1HwndRenderTarget,
    r: D2D_RECT_F,
    on: bool,
    b_on: &ID2D1SolidColorBrush,
    b_off: &ID2D1SolidColorBrush,
    b_thumb: &ID2D1SolidColorBrush,
) {
    let h = r.bottom - r.top;
    let rad = h * 0.5;
    rt.FillRoundedRectangle(&rrect(r, rad), if on { b_on } else { b_off });
    let knob_r = (rad - 2.6).max(3.0);
    let cx = if on { r.right - rad } else { r.left + rad };
    let cy = (r.top + r.bottom) * 0.5;
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: knob_r,
            radiusY: knob_r,
        },
        b_thumb,
    );
}

unsafe fn draw_slider(
    rt: &ID2D1HwndRenderTarget,
    x0: f32,
    x1: f32,
    cy: f32,
    frac: f32,
    hovered: bool,
    b_track: &ID2D1SolidColorBrush,
    b_accent: &ID2D1SolidColorBrush,
    b_thumb: &ID2D1SolidColorBrush,
) {
    let f = frac.clamp(0.0, 1.0);
    let kx = x0 + (x1 - x0) * f;
    rt.FillRoundedRectangle(&rrect(rect_f(x0, cy - 2.2, x1, cy + 2.2), 2.2), b_track);
    if kx > x0 + 1.0 {
        rt.FillRoundedRectangle(&rrect(rect_f(x0, cy - 2.2, kx, cy + 2.2), 2.2), b_accent);
    }
    if hovered {
        let halo = rt.CreateSolidColorBrush(&rgba(96, 165, 250, 0.25), None).unwrap();
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: kx, y: cy },
                radiusX: 11.0,
                radiusY: 11.0,
            },
            &halo,
        );
    }
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: kx, y: cy },
            radiusX: 6.8,
            radiusY: 6.8,
        },
        b_thumb,
    );
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: kx, y: cy },
            radiusX: 6.8,
            radiusY: 6.8,
        },
        b_accent,
        1.6,
        None,
    );
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn rect_f(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn rrect(rect: D2D_RECT_F, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    }
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        let ui_ptr = cs.lpCreateParams as *mut SettingsUi;
        (*ui_ptr).hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ui_ptr as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsUi;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ui = &mut *ptr;

    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            ui.render();
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER if wparam.0 == TIMER_CARET_ID => {
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_SIZE => {
            if let Some(rt) = &ui.rt {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let _ = rt.Resize(&D2D_SIZE_U {
                    width: w.max(1),
                    height: h.max(1),
                });
            }
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let dpi = (wparam.0 & 0xFFFF) as f32;
            ui.dpi = dpi.max(96.0);
            if let Some(rt) = &ui.rt {
                rt.SetDpi(ui.dpi, ui.dpi);
            }
            let suggested = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            ui.dark = system_uses_dark_mode();
            apply_dwm_theme(hwnd, ui.dark);
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_APP_STATE_SYNC => {
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_CHAR_MSG if ui.input_focused => {
            let ch = wparam.0 as u32;
            if ch == 8 {
                ui.input_text.pop();
            } else if ch == 13 {
                ui.submit_input_app();
            } else if ch >= 32 && ch < 127 && ui.input_text.len() < 32 {
                if let Some(c) = char::from_u32(ch) {
                    ui.input_text.push(c);
                }
            }
            ui.caret_epoch = Instant::now();
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_KEYDOWN_MSG if ui.input_focused && wparam.0 == 0x1B => {
            ui.set_input_focus(false);
            let _ = InvalidateRect(hwnd, None, false);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let scale = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Some(slider) = ui.active_slider {
                ui.apply_slider(slider, x);
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
            if !ui.tracking_leave {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    ui.tracking_leave = true;
                }
            }
            let new_hover = ui.hit_test(x, y);
            if new_hover != ui.hover {
                ui.hover = new_hover;
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE_MSG => {
            ui.tracking_leave = false;
            if ui.hover.is_some() {
                ui.hover = None;
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let scale = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Some(cid) = ui.hit_test(x, y) {
                ui.handle_click(cid, x);
            } else {
                ui.set_input_focus(false);
                let _ = InvalidateRect(hwnd, None, false);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            if ui.active_slider.is_some() {
                ui.active_slider = None;
                let _ = ReleaseCapture();
                let st = ui.app.borrow();
                st.config.save();
                st.notify_changed();
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            ui.set_input_focus(false);
            let _ = ShowWindow(hwnd, SW_HIDE);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = KillTimer(hwnd, TIMER_CARET_ID);
            ui.app.borrow_mut().settings_hwnd = HWND::default();
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Box::from_raw(ptr);
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}
