use crate::compositor::BlurCompositor;
use crate::config::{resolve_monitor, AppConfig, MonitorInfo, ScreenSide};
use crate::modes::BlurMode;
use crate::watcher;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, TME_LEAVE, TRACKMOUSEEVENT, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_TRAY: u32 = WM_APP + 1;
pub const WM_APP_STATE_SYNC: u32 = WM_APP + 2;
pub const WM_APP_OPEN_SETTINGS: u32 = WM_APP + 3;
pub const WM_APP_QUIT: u32 = WM_APP + 4;
pub const WM_APP_FG_CHANGED: u32 = WM_APP + 5;

pub const HOTKEY_TOGGLE_ID: i32 = 1;

const TIMER_ANIM_ID: usize = 1;
const TIMER_PEEK_ID: usize = 2;
const TIMER_WATCH_ID: usize = 3;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
const PEEK_HOLD_MS: u32 = 380;

#[derive(Clone, Copy, PartialEq)]
enum PillPhase {
    Hidden,
    Hold,
    Fade(Instant),
}

pub struct SystemCursors {
    pub arrow: HCURSOR,
    pub hand: HCURSOR,
    pub size_we: HCURSOR,
    pub size_ns: HCURSOR,
}

impl SystemCursors {
    pub fn load() -> Self {
        unsafe {
            Self {
                arrow: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hand: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                size_we: LoadCursorW(None, IDC_SIZEWE).unwrap_or_default(),
                size_ns: LoadCursorW(None, IDC_SIZENS).unwrap_or_default(),
            }
        }
    }
}

pub struct AppState {
    pub config: AppConfig,
    pub start_with_windows: bool,
    pub monitor: MonitorInfo,
    pub backdrop_hwnd: HWND,
    pub overlay_hwnd: HWND,
    pub hitzone_hwnd: HWND,
    pub settings_hwnd: HWND,
    pub notify_hwnd: HWND,
    pub taskbar_created_msg: u32,
    pub own_pid: u32,
    pub win_event_hook: HWINEVENTHOOK,

    pub compositor: Option<BlurCompositor>,
    pub cursors: SystemCursors,

    pub auto_app_matched: bool,
    pub active_app_name: String,

    // Interaction & physics state in DIPs (CSS pixels)
    pub hovering: bool,
    pub dragging: bool,
    pub peeking: bool,
    pub tracking_leave: bool,
    pub moved_during_press: bool,
    pub press_down_screen: POINT,
    pub last_hz_rect: RECT,

    pub target_line_pos: f32,
    pub current_line_pos: f32,
    pub vl: f32,

    pub target_blob_pos: f32,
    pub current_blob_pos: f32,
    pub vb: f32,

    pub target_blob_w: f32,
    pub current_blob_w: f32,
    pub vbw: f32,

    pub target_blob_h: f32,
    pub current_blob_h: f32,
    pub vbh: f32,

    pub blob_dir: i32,
    pub anim_active: bool,
    pub last_tick: Instant,
    pub accumulator: f32,
    pill_phase: PillPhase,
    pub pill_text: String,
    pub on_state_changed: Option<Box<dyn Fn(&AppState)>>,
}

impl AppState {
    pub fn new(config: AppConfig, start_with_windows: bool) -> Rc<RefCell<Self>> {
        let monitor = resolve_monitor(&config.monitor);
        let scale = monitor.scale();
        let w_dip = monitor.width() as f32 / scale;
        let h_dip = monitor.height() as f32 / scale;
        let axis_len = if config.side.is_horizontal() {
            h_dip
        } else {
            w_dip
        };
        let cross_len = if config.side.is_horizontal() {
            w_dip
        } else {
            h_dip
        };
        let init_pos = Self::coverage_to_line_pos(config.coverage, axis_len, config.side);
        let init_blob = if config.side.is_horizontal() {
            config.intensity.clamp(0.0, 1.0) * cross_len
        } else {
            (1.0 - config.intensity).clamp(0.0, 1.0) * cross_len
        }
        .clamp(22.0, (cross_len - 22.0).max(22.0));

        let idle_dir = Self::default_blob_dir(config.side);
        let own_pid = std::process::id();

        Rc::new(RefCell::new(Self {
            config,
            start_with_windows,
            monitor,
            backdrop_hwnd: HWND::default(),
            overlay_hwnd: HWND::default(),
            hitzone_hwnd: HWND::default(),
            settings_hwnd: HWND::default(),
            notify_hwnd: HWND::default(),
            taskbar_created_msg: 0,
            own_pid,
            win_event_hook: HWINEVENTHOOK::default(),
            compositor: None,
            cursors: SystemCursors::load(),
            auto_app_matched: true,
            active_app_name: String::new(),
            hovering: false,
            dragging: false,
            peeking: false,
            tracking_leave: false,
            moved_during_press: false,
            press_down_screen: POINT::default(),
            last_hz_rect: RECT::default(),
            target_line_pos: init_pos,
            current_line_pos: init_pos,
            vl: 0.0,
            target_blob_pos: init_blob,
            current_blob_pos: init_blob,
            vb: 0.0,
            target_blob_w: 0.0,
            current_blob_w: 0.0,
            vbw: 0.0,
            target_blob_h: 60.0,
            current_blob_h: 60.0,
            vbh: 0.0,
            blob_dir: idle_dir,
            anim_active: false,
            last_tick: Instant::now(),
            accumulator: 0.0,
            pill_phase: PillPhase::Hidden,
            pill_text: String::new(),
            on_state_changed: None,
        }))
    }

    pub fn is_effectively_visible(&self) -> bool {
        self.config.enabled && (!self.config.auto_trigger_enabled || self.auto_app_matched)
    }

    fn default_blob_dir(side: ScreenSide) -> i32 {
        match side {
            ScreenSide::Left | ScreenSide::Top => 1,
            ScreenSide::Right | ScreenSide::Bottom => -1,
        }
    }

    fn coverage_to_line_pos(coverage: f32, axis_len: f32, side: ScreenSide) -> f32 {
        let frac = (coverage / 100.0).clamp(0.01, 0.99);
        let p = match side {
            ScreenSide::Left | ScreenSide::Top => axis_len * frac,
            ScreenSide::Right | ScreenSide::Bottom => axis_len * (1.0 - frac),
        };
        p.clamp(10.0, (axis_len - 10.0).max(10.0))
    }

    fn line_pos_to_coverage(pos: f32, axis_len: f32, side: ScreenSide) -> f32 {
        let raw = match side {
            ScreenSide::Left | ScreenSide::Top => (pos / axis_len) * 100.0,
            ScreenSide::Right | ScreenSide::Bottom => ((axis_len - pos) / axis_len) * 100.0,
        };
        raw.clamp(0.0, 100.0)
    }

    pub fn w_dip(&self) -> f32 {
        self.monitor.width() as f32 / self.monitor.scale()
    }

    pub fn h_dip(&self) -> f32 {
        self.monitor.height() as f32 / self.monitor.scale()
    }

    pub fn axis_len_dip(&self) -> f32 {
        if self.config.side.is_horizontal() {
            self.h_dip()
        } else {
            self.w_dip()
        }
    }

    pub fn cross_len_dip(&self) -> f32 {
        if self.config.side.is_horizontal() {
            self.w_dip()
        } else {
            self.h_dip()
        }
    }

    pub fn sync_hotkey(&self) {
        unsafe {
            let _ = UnregisterHotKey(self.overlay_hwnd, HOTKEY_TOGGLE_ID);
            if self.config.hotkey_enabled {
                let _ = RegisterHotKey(
                    self.overlay_hwnd,
                    HOTKEY_TOGGLE_ID,
                    HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0),
                    b'B' as u32,
                );
            }
        }
    }

    pub fn sync_capture_affinity(&self) {
        let aff = if self.config.exclude_from_capture {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        unsafe {
            for hwnd in [self.backdrop_hwnd, self.overlay_hwnd, self.hitzone_hwnd] {
                if !hwnd.is_invalid() {
                    let _ = SetWindowDisplayAffinity(hwnd, aff);
                }
            }
        }
    }

    pub fn sync_auto_watcher(&mut self) {
        unsafe {
            if self.config.auto_trigger_enabled {
                if self.win_event_hook.is_invalid() {
                    self.win_event_hook = SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        None,
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    );
                }
                let _ = SetTimer(self.overlay_hwnd, TIMER_WATCH_ID, 1000, None);
                self.evaluate_foreground_app();
            } else {
                if !self.win_event_hook.is_invalid() {
                    let _ = UnhookWinEvent(self.win_event_hook);
                    self.win_event_hook = HWINEVENTHOOK::default();
                }
                let _ = KillTimer(self.overlay_hwnd, TIMER_WATCH_ID);
                self.auto_app_matched = true;
                self.apply_effective_visibility();
            }
        }
    }

    pub fn evaluate_foreground_app(&mut self) {
        if !self.config.auto_trigger_enabled {
            return;
        }
        let Some(info) = watcher::query_foreground() else {
            return;
        };
        if watcher::is_ignored_foreground(&info, self.own_pid) {
            return;
        }
        let matched = self.config.matches_app(&info.exe_stem, &info.title);
        self.active_app_name = if !info.exe_stem.is_empty() {
            info.exe_stem.clone()
        } else {
            info.title.chars().take(24).collect()
        };
        if matched != self.auto_app_matched {
            self.auto_app_matched = matched;
            self.apply_effective_visibility();
            self.notify_changed();
        }
    }

    pub fn apply_effective_visibility(&mut self) {
        let show = self.is_effectively_visible();
        unsafe {
            if show {
                let _ = ShowWindow(self.overlay_hwnd, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(self.hitzone_hwnd, SW_SHOWNOACTIVATE);
                self.last_hz_rect = RECT::default();
                self.render_now();
                self.ensure_z_order();
                self.ensure_animating();
            } else {
                self.hovering = false;
                self.dragging = false;
                self.peeking = false;
                self.tracking_leave = false;
                self.stop_animating();
                let _ = KillTimer(self.hitzone_hwnd, TIMER_PEEK_ID);
                let _ = ReleaseCapture();
                let _ = SetCursor(self.cursors.arrow);
                if let Some(comp) = self.compositor.as_mut() {
                    comp.hide_native_backdrop(self.backdrop_hwnd);
                } else {
                    let _ = ShowWindow(self.backdrop_hwnd, SW_HIDE);
                }
                let _ = ShowWindow(self.hitzone_hwnd, SW_HIDE);
                let _ = ShowWindow(self.overlay_hwnd, SW_HIDE);
            }
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.config.enabled = enabled;
        self.apply_effective_visibility();
        self.config.save();
        self.notify_changed();
    }

    pub fn set_mode(&mut self, mode: BlurMode, show_pill: bool) {
        self.config.mode = mode;
        if show_pill && self.is_effectively_visible() {
            self.trigger_pill(mode.id());
        }
        self.render_now();
        self.ensure_z_order();
        self.config.save();
        self.notify_changed();
    }

    pub fn set_side(&mut self, side: ScreenSide) {
        if self.config.side == side {
            return;
        }
        self.config.side = side;
        let axis_len = self.axis_len_dip();
        let cross_len = self.cross_len_dip();
        let new_pos = Self::coverage_to_line_pos(self.config.coverage, axis_len, side);
        self.target_line_pos = new_pos;
        self.current_line_pos = new_pos;
        self.vl = 0.0;
        self.hovering = false;
        self.dragging = false;
        self.peeking = false;
        self.target_blob_pos = cross_len * 0.5;
        self.current_blob_pos = cross_len * 0.5;
        self.vb = 0.0;
        self.target_blob_w = 0.0;
        self.current_blob_w = 0.0;
        self.vbw = 0.0;
        self.blob_dir = Self::default_blob_dir(side);
        self.last_hz_rect = RECT::default();
        self.render_now();
        self.ensure_z_order();
        self.config.save();
        self.notify_changed();
    }

    pub fn set_coverage_from_ui(&mut self, coverage: f32) {
        self.config.coverage = coverage.clamp(1.0, 99.0);
        let axis_len = self.axis_len_dip();
        self.target_line_pos =
            Self::coverage_to_line_pos(self.config.coverage, axis_len, self.config.side);
        self.ensure_animating();
        self.config.save();
    }

    pub fn set_intensity_from_ui(&mut self, intensity: f32) {
        self.config.intensity = intensity.clamp(0.0, 1.0);
        self.render_now();
        self.config.save();
    }

    pub fn reset_defaults(&mut self) {
        self.config.coverage = 30.0;
        self.config.intensity = 0.40;
        let axis_len = self.axis_len_dip();
        let cross_len = self.cross_len_dip();
        self.target_line_pos =
            Self::coverage_to_line_pos(self.config.coverage, axis_len, self.config.side);
        self.target_blob_pos = (cross_len * 0.5).clamp(22.0, (cross_len - 22.0).max(22.0));
        self.render_now();
        self.ensure_animating();
        self.config.save();
        self.notify_changed();
    }

    pub fn refresh_monitor(&mut self) {
        let old_axis = self.axis_len_dip();
        let frac = if old_axis > 1.0 {
            self.current_line_pos / old_axis
        } else {
            0.30
        };
        self.monitor = resolve_monitor(&self.config.monitor);
        let scale = self.monitor.scale();
        let mw = self.monitor.width() as f32;
        let mh = self.monitor.height() as f32;
        let axis_len = self.axis_len_dip();
        let cross_len = self.cross_len_dip();

        self.target_line_pos =
            Self::coverage_to_line_pos(self.config.coverage, axis_len, self.config.side);
        self.current_line_pos = (frac * axis_len).clamp(10.0, (axis_len - 10.0).max(10.0));
        self.target_blob_pos = self.target_blob_pos.clamp(22.0, (cross_len - 22.0).max(22.0));
        self.current_blob_pos = self.current_blob_pos.clamp(22.0, (cross_len - 22.0).max(22.0));
        self.last_hz_rect = RECT::default();

        unsafe {
            let mut flags = SWP_NOACTIVATE;
            if !self.is_effectively_visible() {
                flags |= SWP_NOZORDER;
            }
            let _ = SetWindowPos(
                self.overlay_hwnd,
                HWND_TOPMOST,
                self.monitor.rect.left,
                self.monitor.rect.top,
                self.monitor.width(),
                self.monitor.height(),
                flags,
            );
        }
        if let Some(comp) = self.compositor.as_mut() {
            let _ = comp.resize(
                self.monitor.rect.left,
                self.monitor.rect.top,
                mw,
                mh,
                scale,
                self.config.side.is_horizontal(),
            );
        }
        self.sync_hitzone_pos();
        self.ensure_z_order();
        self.render_now();
    }

    pub fn trigger_pill(&mut self, text: &str) {
        self.pill_text = text.to_string();
        self.pill_phase = PillPhase::Fade(Instant::now());
        if let Some(comp) = self.compositor.as_mut() {
            let _ = comp.show_pill(text, 1.0);
        }
        self.ensure_animating();
    }

    pub fn show_pill_hold(&mut self, text: &str) {
        self.pill_text = text.to_string();
        self.pill_phase = PillPhase::Hold;
        if let Some(comp) = self.compositor.as_mut() {
            let _ = comp.show_pill(text, 1.0);
        }
    }

    pub fn release_pill_hold(&mut self) {
        if self.pill_phase == PillPhase::Hold {
            self.pill_phase = PillPhase::Fade(Instant::now());
            self.ensure_animating();
        }
    }

    pub fn ensure_z_order(&self) {
        if !self.is_effectively_visible() {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hitzone_hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(
                self.overlay_hwnd,
                self.hitzone_hwnd,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(
                self.backdrop_hwnd,
                self.overlay_hwnd,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            if !self.settings_hwnd.is_invalid() && IsWindowVisible(self.settings_hwnd).as_bool() {
                let _ = SetWindowPos(
                    self.settings_hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn sync_hitzone_pos(&mut self) {
        if !self.is_effectively_visible() {
            return;
        }
        let scale = self.monitor.scale();
        let hit_thick = (44.0 * scale).round() as i32;
        let pos_phys = (self.current_line_pos * scale).round() as i32;
        let new_rect = if self.config.side.is_horizontal() {
            RECT {
                left: self.monitor.rect.left,
                top: self.monitor.rect.top + pos_phys - hit_thick / 2,
                right: self.monitor.rect.right,
                bottom: self.monitor.rect.top + pos_phys - hit_thick / 2 + hit_thick,
            }
        } else {
            RECT {
                left: self.monitor.rect.left + pos_phys - hit_thick / 2,
                top: self.monitor.rect.top,
                right: self.monitor.rect.left + pos_phys - hit_thick / 2 + hit_thick,
                bottom: self.monitor.rect.bottom,
            }
        };
        if new_rect == self.last_hz_rect {
            return;
        }
        self.last_hz_rect = new_rect;
        unsafe {
            let _ = SetWindowPos(
                self.hitzone_hwnd,
                HWND_TOPMOST,
                new_rect.left,
                new_rect.top,
                new_rect.right - new_rect.left,
                new_rect.bottom - new_rect.top,
                SWP_NOACTIVATE,
            );
        }
    }

    pub fn ensure_animating(&mut self) {
        if !self.is_effectively_visible() {
            return;
        }
        if !self.anim_active {
            self.anim_active = true;
            self.last_tick = Instant::now();
            self.accumulator = 0.0;
            unsafe {
                let _ = SetTimer(self.overlay_hwnd, TIMER_ANIM_ID, 10, None);
            }
        }
    }

    pub fn stop_animating(&mut self) {
        if self.anim_active {
            self.anim_active = false;
            unsafe {
                let _ = KillTimer(self.overlay_hwnd, TIMER_ANIM_ID);
            }
        }
    }

    fn force_end_drag_if_button_up(&mut self) {
        if !self.dragging {
            return;
        }
        let down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        if !down {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = KillTimer(self.hitzone_hwnd, TIMER_PEEK_ID);
                let _ = ReleaseCapture();
            }
            self.end_drag_state(pt);
        }
    }

    fn end_drag_state(&mut self, screen_pt: POINT) {
        let was_peeking = self.peeking;
        self.dragging = false;
        self.peeking = false;
        self.tracking_leave = false;
        if was_peeking {
            self.release_pill_hold();
        }
        let scale = self.monitor.scale();
        let axis_coord_dip = if self.config.side.is_horizontal() {
            (screen_pt.y - self.monitor.rect.top) as f32 / scale
        } else {
            (screen_pt.x - self.monitor.rect.left) as f32 / scale
        };
        let on_handle = (axis_coord_dip - self.current_line_pos).abs() < 30.0;
        if !on_handle {
            self.hovering = false;
            unsafe {
                let _ = SetCursor(self.cursors.arrow);
            }
        } else {
            unsafe {
                let _ = SetCursor(self.cursors.hand);
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hitzone_hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    self.tracking_leave = true;
                }
            }
        }
        self.render_now();
        self.ensure_z_order();
        self.ensure_animating();
        self.config.save();
        self.notify_changed();
    }

    pub fn render_now(&mut self) {
        let scale = self.monitor.scale();
        let pos_phys = self.current_line_pos * scale;
        let blob_phys = self.current_blob_pos * scale;
        let bw_phys = self.current_blob_w.max(0.0) * scale;
        let bh_phys = self.current_blob_h * scale;
        let bar_alpha = if self.peeking {
            0.22
        } else if self.hovering || self.dragging {
            0.85
        } else {
            0.40
        };
        let horizontal = self.config.side.is_horizontal();
        let visible = self.is_effectively_visible();

        if let Some(comp) = self.compositor.as_mut() {
            if comp
                .update_backdrop(
                    self.backdrop_hwnd,
                    visible,
                    self.peeking,
                    self.config.mode,
                    self.config.intensity,
                    pos_phys,
                    self.config.side,
                )
                .is_err()
                || comp
                    .update_bar(
                        horizontal,
                        pos_phys,
                        blob_phys,
                        bw_phys,
                        bh_phys,
                        self.blob_dir,
                        bar_alpha,
                    )
                    .is_err()
            {
                let mw = self.monitor.width() as f32;
                let mh = self.monitor.height() as f32;
                if let Ok(mut rebuilt) = BlurCompositor::new(
                    self.overlay_hwnd,
                    self.monitor.rect.left,
                    self.monitor.rect.top,
                    mw,
                    mh,
                    scale,
                    horizontal,
                ) {
                    let _ = rebuilt.update_backdrop(
                        self.backdrop_hwnd,
                        visible,
                        self.peeking,
                        self.config.mode,
                        self.config.intensity,
                        pos_phys,
                        self.config.side,
                    );
                    let _ = rebuilt.update_bar(
                        horizontal,
                        pos_phys,
                        blob_phys,
                        bw_phys,
                        bh_phys,
                        self.blob_dir,
                        bar_alpha,
                    );
                    self.compositor = Some(rebuilt);
                }
            }
        }
        self.sync_hitzone_pos();
    }

    pub fn tick(&mut self) {
        if !self.is_effectively_visible() {
            self.stop_animating();
            return;
        }
        // Safety net against missed WM_LBUTTONUP (focus loss, Win+B, Alt+Tab, etc.)
        self.force_end_drag_if_button_up();

        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.064);
        self.last_tick = now;
        self.accumulator += dt;

        const STEP_DT: f32 = 1.0 / 60.0;
        let mut steps = 0;
        while self.accumulator >= STEP_DT && steps < 4 {
            self.accumulator -= STEP_DT;
            steps += 1;

            step_spring(&mut self.current_line_pos, self.target_line_pos, &mut self.vl, 0.12, 0.72);
            step_spring(&mut self.current_blob_pos, self.target_blob_pos, &mut self.vb, 0.18, 0.65);
            step_spring(&mut self.current_blob_w, self.target_blob_w, &mut self.vbw, 0.20, 0.62);
            step_spring(&mut self.current_blob_h, self.target_blob_h, &mut self.vbh, 0.20, 0.62);

            let speed_main = self.vl.abs();
            let speed_cross = self.vb.abs();

            if self.dragging && !self.peeking && speed_main > 0.3 {
                self.blob_dir = if self.vl > 0.0 { 1 } else { -1 };
            } else if !self.dragging {
                self.blob_dir = Self::default_blob_dir(self.config.side);
            }

            if self.peeking {
                self.target_blob_w = 0.0;
                self.target_blob_h = 60.0;
            } else if self.dragging {
                self.target_blob_w = 20.0 + (speed_main * 3.0).min(38.0);
                self.target_blob_h = 60.0 + (speed_cross * 2.2).min(44.0);
            } else if self.hovering {
                self.target_blob_w = 20.0;
                self.target_blob_h = 60.0;
            } else {
                self.target_blob_w = 0.0;
                self.target_blob_h = 60.0;
            }
        }

        if steps > 0 {
            let axis_len = self.axis_len_dip();
            self.config.coverage =
                Self::line_pos_to_coverage(self.current_line_pos, axis_len, self.config.side);
            self.render_now();
            if self.dragging {
                self.notify_settings_only();
            }
        }

        let mut pill_animating = false;
        match self.pill_phase {
            PillPhase::Hidden => {}
            PillPhase::Hold => {
                pill_animating = true;
            }
            PillPhase::Fade(started) => {
                let ms = now.duration_since(started).as_millis() as f32;
                let hold_ms = if self.pill_text == "peek" { 0.0 } else { 1100.0 };
                let fade_ms = 260.0;
                if ms < hold_ms {
                    pill_animating = true;
                } else if ms < hold_ms + fade_ms {
                    let op = 1.0 - ((ms - hold_ms) / fade_ms);
                    if let Some(comp) = self.compositor.as_ref() {
                        let _ = comp.set_pill_opacity(op);
                    }
                    pill_animating = true;
                } else {
                    if let Some(comp) = self.compositor.as_ref() {
                        let _ = comp.set_pill_opacity(0.0);
                    }
                    self.pill_phase = PillPhase::Hidden;
                }
            }
        }

        let settled = !self.hovering
            && !self.dragging
            && !self.peeking
            && !pill_animating
            && self.vl.abs() < 0.005
            && (self.target_line_pos - self.current_line_pos).abs() < 0.03
            && self.vb.abs() < 0.005
            && (self.target_blob_pos - self.current_blob_pos).abs() < 0.03
            && self.vbw.abs() < 0.005
            && (self.target_blob_w - self.current_blob_w).abs() < 0.03
            && self.vbh.abs() < 0.005
            && (self.target_blob_h - self.current_blob_h).abs() < 0.03;

        if settled {
            self.current_line_pos = self.target_line_pos;
            self.current_blob_pos = self.target_blob_pos;
            self.current_blob_w = self.target_blob_w;
            self.current_blob_h = self.target_blob_h;
            self.vl = 0.0;
            self.vb = 0.0;
            self.vbw = 0.0;
            self.vbh = 0.0;
            let axis_len = self.axis_len_dip();
            self.config.coverage =
                Self::line_pos_to_coverage(self.current_line_pos, axis_len, self.config.side);
            self.render_now();
            self.stop_animating();
            self.config.save();
            self.notify_settings_only();
        }
    }

    pub fn notify_changed(&self) {
        if let Some(cb) = &self.on_state_changed {
            cb(self);
        }
        self.notify_settings_only();
    }

    pub fn notify_settings_only(&self) {
        if !self.settings_hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(self.settings_hwnd, WM_APP_STATE_SYNC, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn step_spring(cur: &mut f32, tgt: f32, vel: &mut f32, k: f32, d: f32) {
    *vel += (tgt - *cur) * k;
    *vel *= d;
    *cur += *vel;
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    if let Ok(ov) = FindWindowW(w!("BlurBarOverlayClass"), None) {
        if !ov.is_invalid() {
            let _ = PostMessageW(ov, WM_APP_FG_CHANGED, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn create_overlay_windows(state: Rc<RefCell<AppState>>) -> Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let bd_cls = w!("BlurBarBackdropClass");
        let overlay_cls = w!("BlurBarOverlayClass");
        let hitzone_cls = w!("BlurBarHitzoneClass");
        let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

        let ptr = Rc::into_raw(state.clone()) as isize;

        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(backdrop_wndproc),
            hInstance: hinst.into(),
            lpszClassName: bd_cls,
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(overlay_wndproc),
            hInstance: hinst.into(),
            lpszClassName: overlay_cls,
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(hitzone_wndproc),
            hInstance: hinst.into(),
            hCursor: arrow,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: hitzone_cls,
            ..Default::default()
        });

        let mon = state.borrow().monitor.clone();
        let scale = mon.scale();
        let side = state.borrow().config.side;
        let horizontal = side.is_horizontal();
        let hit_thick = (44.0 * scale).round() as i32;
        let init_pos_phys = (state.borrow().current_line_pos * scale).round() as i32;

        let (hz_x, hz_y, hz_w, hz_h) = if horizontal {
            (
                mon.rect.left,
                mon.rect.top + init_pos_phys - hit_thick / 2,
                mon.width(),
                hit_thick,
            )
        } else {
            (
                mon.rect.left + init_pos_phys - hit_thick / 2,
                mon.rect.top,
                hit_thick,
                mon.height(),
            )
        };

        let backdrop_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            bd_cls,
            w!("BlurBarBackdrop"),
            WS_POPUP,
            mon.rect.left,
            mon.rect.top,
            100,
            100,
            None,
            None,
            hinst,
            None,
        )?;
        SetLayeredWindowAttributes(backdrop_hwnd, COLORREF(0), 255, LWA_ALPHA)?;

        let overlay_hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE,
            overlay_cls,
            w!("BlurBar"),
            WS_POPUP,
            mon.rect.left,
            mon.rect.top,
            mon.width(),
            mon.height(),
            None,
            None,
            hinst,
            Some(ptr as *const _),
        )?;

        let hitzone_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            hitzone_cls,
            w!("BlurBarHitzone"),
            WS_POPUP,
            hz_x,
            hz_y,
            hz_w,
            hz_h,
            None,
            None,
            hinst,
            Some(ptr as *const _),
        )?;
        SetLayeredWindowAttributes(hitzone_hwnd, COLORREF(0), 1, LWA_ALPHA)?;

        let comp = BlurCompositor::new(
            overlay_hwnd,
            mon.rect.left,
            mon.rect.top,
            mon.width() as f32,
            mon.height() as f32,
            scale,
            horizontal,
        )?;

        {
            let mut st = state.borrow_mut();
            st.backdrop_hwnd = backdrop_hwnd;
            st.overlay_hwnd = overlay_hwnd;
            st.hitzone_hwnd = hitzone_hwnd;
            st.notify_hwnd = overlay_hwnd;
            st.compositor = Some(comp);
        }

        let _ = Rc::from_raw(ptr as *const RefCell<AppState>);
        let keep_ptr = Rc::into_raw(state.clone());
        SetWindowLongPtrW(overlay_hwnd, GWLP_USERDATA, keep_ptr as isize);
        SetWindowLongPtrW(hitzone_hwnd, GWLP_USERDATA, keep_ptr as isize);

        {
            let mut st = state.borrow_mut();
            st.sync_capture_affinity();
            st.sync_hotkey();
            st.sync_auto_watcher();
        }

        let visible = state.borrow().is_effectively_visible();
        if visible {
            let _ = ShowWindow(overlay_hwnd, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(hitzone_hwnd, SW_SHOWNOACTIVATE);
            state.borrow_mut().render_now();
            state.borrow().ensure_z_order();
        }

        Ok(())
    }
}

unsafe fn state_from_hwnd<'a>(hwnd: HWND) -> Option<&'a RefCell<AppState>> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AppState>;
    if ptr.is_null() {
        None
    } else {
        Some(&*ptr)
    }
}

unsafe extern "system" fn backdrop_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(-1); // HTTRANSPARENT
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(-1); // HTTRANSPARENT
    }
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }

    if let Some(cell) = state_from_hwnd(hwnd) {
        if msg == WM_TIMER && wparam.0 == TIMER_ANIM_ID {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.tick();
            }
            return LRESULT(0);
        }
        if msg == WM_TIMER && wparam.0 == TIMER_WATCH_ID || msg == WM_APP_FG_CHANGED {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.evaluate_foreground_app();
            }
            return LRESULT(0);
        }
        if msg == WM_HOTKEY && wparam.0 as i32 == HOTKEY_TOGGLE_ID {
            if let Ok(mut st) = cell.try_borrow_mut() {
                let next = !st.config.enabled;
                st.set_enabled(next);
            }
            return LRESULT(0);
        }
        if msg == WM_DISPLAYCHANGE || msg == WM_DPICHANGED {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.refresh_monitor();
            }
            return LRESULT(0);
        }
        if msg == WM_APP_TRAY {
            crate::tray::handle_tray_message(cell, lparam);
            return LRESULT(0);
        }
        if msg == WM_APP_OPEN_SETTINGS {
            crate::settings::open_settings(cell);
            return LRESULT(0);
        }
        if msg == WM_APP_QUIT {
            if let Ok(mut st) = cell.try_borrow_mut() {
                if !st.win_event_hook.is_invalid() {
                    let _ = UnhookWinEvent(st.win_event_hook);
                    st.win_event_hook = HWINEVENTHOOK::default();
                }
            }
            PostQuitMessage(0);
            return LRESULT(0);
        }
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn hitzone_wndproc(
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

    let Some(cell) = state_from_hwnd(hwnd) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_SETCURSOR => {
            if let Ok(st) = cell.try_borrow() {
                let cur = if st.dragging && st.moved_during_press {
                    if st.config.side.is_horizontal() {
                        st.cursors.size_ns
                    } else {
                        st.cursors.size_we
                    }
                } else {
                    st.cursors.hand
                };
                if !cur.is_invalid() {
                    SetCursor(cur);
                    return LRESULT(1);
                }
            }
        }
        WM_MOUSEMOVE => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut st = match cell.try_borrow_mut() {
                Ok(g) => g,
                Err(_) => return LRESULT(0),
            };

            // Guard against stuck capture if mouse button was released outside our window
            st.force_end_drag_if_button_up();

            let scale = st.monitor.scale();
            let mx_dip = (pt.x - st.monitor.rect.left) as f32 / scale;
            let my_dip = (pt.y - st.monitor.rect.top) as f32 / scale;
            let w_dip = st.w_dip();
            let h_dip = st.h_dip();
            let horizontal = st.config.side.is_horizontal();

            if st.dragging {
                if st.peeking {
                    // Stay peeking until button release
                    return LRESULT(0);
                }
                if !st.moved_during_press
                    && ((pt.x - st.press_down_screen.x).abs() as f32 > 3.0 * scale
                        || (pt.y - st.press_down_screen.y).abs() as f32 > 3.0 * scale)
                {
                    st.moved_during_press = true;
                    let _ = KillTimer(hwnd, TIMER_PEEK_ID);
                    let cur = if horizontal {
                        st.cursors.size_ns
                    } else {
                        st.cursors.size_we
                    };
                    let _ = SetCursor(cur);
                }
                if st.moved_during_press {
                    if horizontal {
                        st.target_line_pos = my_dip.clamp(10.0, (h_dip - 10.0).max(10.0));
                        st.target_blob_pos = mx_dip.clamp(22.0, (w_dip - 22.0).max(22.0));
                        st.config.intensity = (mx_dip / w_dip).clamp(0.0, 1.0);
                    } else {
                        st.target_line_pos = mx_dip.clamp(10.0, (w_dip - 10.0).max(10.0));
                        st.target_blob_pos = my_dip.clamp(22.0, (h_dip - 22.0).max(22.0));
                        st.config.intensity = (1.0 - (my_dip / h_dip)).clamp(0.0, 1.0);
                    }
                    st.render_now();
                    st.ensure_animating();
                    st.notify_settings_only();
                }
            } else {
                let first_enter = !st.hovering;
                st.hovering = true;
                let cross = if horizontal { mx_dip } else { my_dip };
                st.target_blob_pos = cross;
                if first_enter {
                    st.current_blob_pos = cross;
                }
                if !st.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        st.tracking_leave = true;
                    }
                }
                st.ensure_animating();
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE_MSG => {
            if let Ok(mut st) = cell.try_borrow_mut() {
                st.tracking_leave = false;
                if !st.dragging {
                    st.hovering = false;
                    let _ = SetCursor(st.cursors.arrow);
                    st.ensure_animating();
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut st = match cell.try_borrow_mut() {
                Ok(g) => g,
                Err(_) => return LRESULT(0),
            };
            st.dragging = true;
            st.hovering = true;
            st.peeking = false;
            st.moved_during_press = false;
            st.press_down_screen = pt;
            SetCapture(hwnd);
            let _ = SetCursor(st.cursors.hand);
            let _ = SetTimer(hwnd, TIMER_PEEK_ID, PEEK_HOLD_MS, None);
            st.ensure_animating();
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == TIMER_PEEK_ID => {
            let _ = KillTimer(hwnd, TIMER_PEEK_ID);
            if let Ok(mut st) = cell.try_borrow_mut() {
                if st.dragging && !st.moved_during_press {
                    st.peeking = true;
                    st.show_pill_hold("peek");
                    st.render_now();
                    st.ensure_animating();
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = KillTimer(hwnd, TIMER_PEEK_ID);
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let was_dragging = if let Ok(mut st) = cell.try_borrow_mut() {
                if st.dragging {
                    st.end_drag_state(pt);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if was_dragging || unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetCapture() } == hwnd {
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            let _ = KillTimer(hwnd, TIMER_PEEK_ID);
            if let Ok(mut st) = cell.try_borrow_mut() {
                if st.dragging || st.peeking {
                    let was_peeking = st.peeking;
                    st.dragging = false;
                    st.peeking = false;
                    st.hovering = false;
                    st.tracking_leave = false;
                    if was_peeking {
                        st.release_pill_hold();
                    }
                    let _ = SetCursor(st.cursors.arrow);
                    st.render_now();
                    st.ensure_animating();
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_line_pos_roundtrip_all_four_sides() {
        for side in ScreenSide::ALL {
            let axis = if side.is_horizontal() { 1080.0 } else { 1920.0 };
            for cov in [10.0, 30.0, 50.0, 75.0, 90.0] {
                let p = AppState::coverage_to_line_pos(cov, axis, side);
                let out = AppState::line_pos_to_coverage(p, axis, side);
                assert!((out - cov).abs() < 0.05, "side={side:?} cov={cov} out={out}");
            }
        }
    }

    #[test]
    fn spring_converges_smoothly_to_target() {
        let mut cur = 300.0;
        let mut vel = 0.0;
        let tgt = 640.0;
        for _ in 0..180 {
            step_spring(&mut cur, tgt, &mut vel, 0.12, 0.72);
        }
        assert!((cur - tgt).abs() < 0.01);
        assert!(vel.abs() < 0.01);
    }
}
