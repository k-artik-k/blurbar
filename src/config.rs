use crate::modes::BlurMode;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenSide {
    Left,
    Right,
    Top,
    Bottom,
}

impl ScreenSide {
    pub const ALL: [ScreenSide; 4] = [
        ScreenSide::Left,
        ScreenSide::Right,
        ScreenSide::Top,
        ScreenSide::Bottom,
    ];

    pub fn is_horizontal(self) -> bool {
        matches!(self, ScreenSide::Top | ScreenSide::Bottom)
    }

    pub fn label(self) -> &'static str {
        match self {
            ScreenSide::Left => "Left",
            ScreenSide::Right => "Right",
            ScreenSide::Top => "Top",
            ScreenSide::Bottom => "Bottom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "device")]
pub enum MonitorTarget {
    Primary,
    Device(String),
}

pub fn default_watched_apps() -> Vec<String> {
    vec![
        "whatsapp".to_string(),
        "telegram".to_string(),
        "discord".to_string(),
        "signal".to_string(),
        "slack".to_string(),
        "teams".to_string(),
        "instagram".to_string(),
        "messenger".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub enabled: bool,
    pub mode: BlurMode,
    pub coverage: f32,
    pub intensity: f32,
    pub side: ScreenSide,
    pub monitor: MonitorTarget,
    pub remember_settings: bool,
    pub exclude_from_capture: bool,
    pub hotkey_enabled: bool,
    pub auto_trigger_enabled: bool,
    pub watched_apps: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: BlurMode::Frost,
            coverage: 30.0,
            intensity: 0.40,
            side: ScreenSide::Left,
            monitor: MonitorTarget::Primary,
            remember_settings: true,
            exclude_from_capture: false,
            hotkey_enabled: true,
            auto_trigger_enabled: false,
            watched_apps: default_watched_apps(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("BlurBar").join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut cfg: AppConfig = serde_json::from_str(&raw).unwrap_or_default();
        cfg.coverage = cfg.coverage.clamp(1.0, 99.0);
        cfg.intensity = cfg.intensity.clamp(0.0, 1.0);
        cfg.normalize_apps();
        if !cfg.remember_settings {
            cfg.coverage = 30.0;
            cfg.intensity = 0.40;
            cfg.mode = BlurMode::Frost;
            cfg.enabled = true;
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut to_write = self.clone();
        if !self.remember_settings {
            to_write.coverage = 30.0;
            to_write.intensity = 0.40;
            to_write.mode = BlurMode::Frost;
            to_write.enabled = true;
        }
        if let Ok(json) = serde_json::to_string_pretty(&to_write) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn normalize_apps(&mut self) {
        let mut cleaned = Vec::new();
        for app in &self.watched_apps {
            let a = app.trim().to_ascii_lowercase();
            let a = a.strip_suffix(".exe").unwrap_or(&a).to_string();
            if !a.is_empty() && !cleaned.contains(&a) {
                cleaned.push(a);
            }
        }
        self.watched_apps = cleaned;
    }

    pub fn add_watched_app(&mut self, raw: &str) -> bool {
        let norm = raw.trim().to_ascii_lowercase();
        let norm = norm.strip_suffix(".exe").unwrap_or(&norm).trim();
        if norm.is_empty() || self.watched_apps.iter().any(|a| a == norm) {
            return false;
        }
        self.watched_apps.push(norm.to_string());
        true
    }

    pub fn remove_watched_app(&mut self, idx: usize) -> bool {
        if idx < self.watched_apps.len() {
            self.watched_apps.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn matches_app(&self, exe_stem_lower: &str, title_lower: &str) -> bool {
        self.watched_apps.iter().any(|pat| {
            let p = pat.as_str();
            !p.is_empty() && (exe_stem_lower.contains(p) || title_lower.contains(p))
        })
    }
}

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub device_name: String,
    pub rect: RECT,
    pub dpi: u32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn width(&self) -> i32 {
        (self.rect.right - self.rect.left).max(1)
    }

    pub fn height(&self) -> i32 {
        (self.rect.bottom - self.rect.top).max(1)
    }

    pub fn scale(&self) -> f32 {
        (self.dpi as f32 / 96.0).max(1.0)
    }

    pub fn label(&self, idx: usize) -> String {
        let tag = if self.is_primary {
            "Primary".to_string()
        } else {
            format!("Display {}", idx + 1)
        };
        format!("{tag} ({}×{})", self.width(), self.height())
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut list: Vec<MonitorInfo> = Vec::new();
    unsafe extern "system" fn enum_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<MonitorInfo>);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut mi.monitorInfo).as_bool() {
            let end = mi
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(mi.szDevice.len());
            let device_name = String::from_utf16_lossy(&mi.szDevice[..end]);
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            list.push(MonitorInfo {
                device_name,
                rect: mi.monitorInfo.rcMonitor,
                dpi: dpi_x.max(96),
                is_primary: (mi.monitorInfo.dwFlags & 1) != 0,
            });
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut list as *mut Vec<MonitorInfo> as isize),
        );
    }

    if list.is_empty() {
        list.push(MonitorInfo {
            device_name: "PRIMARY".to_string(),
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            dpi: 96,
            is_primary: true,
        });
    }
    list
}

pub fn resolve_monitor(target: &MonitorTarget) -> MonitorInfo {
    let monitors = enumerate_monitors();
    match target {
        MonitorTarget::Primary => monitors
            .iter()
            .find(|m| m.is_primary)
            .cloned()
            .unwrap_or_else(|| monitors[0].clone()),
        MonitorTarget::Device(dev) => monitors
            .iter()
            .find(|m| &m.device_name == dev)
            .cloned()
            .or_else(|| monitors.iter().find(|m| m.is_primary).cloned())
            .unwrap_or_else(|| monitors[0].clone()),
    }
}

const RUN_KEY: &[u16] = &[
    b'S' as u16, b'o' as u16, b'f' as u16, b't' as u16, b'w' as u16, b'a' as u16, b'r' as u16,
    b'e' as u16, b'\\' as u16, b'M' as u16, b'i' as u16, b'c' as u16, b'r' as u16, b'o' as u16,
    b's' as u16, b'o' as u16, b'f' as u16, b't' as u16, b'\\' as u16, b'W' as u16, b'i' as u16,
    b'n' as u16, b'd' as u16, b'o' as u16, b'w' as u16, b's' as u16, b'\\' as u16, b'C' as u16,
    b'u' as u16, b'r' as u16, b'r' as u16, b'e' as u16, b'n' as u16, b't' as u16, b'V' as u16,
    b'e' as u16, b'r' as u16, b's' as u16, b'i' as u16, b'o' as u16, b'n' as u16, b'\\' as u16,
    b'R' as u16, b'u' as u16, b'n' as u16, 0,
];
const VAL_NAME: &[u16] = &[
    b'B' as u16, b'l' as u16, b'u' as u16, b'r' as u16, b'B' as u16, b'a' as u16, b'r' as u16, 0,
];

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(RUN_KEY.as_ptr()),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let res = RegQueryValueExW(hkey, PCWSTR(VAL_NAME.as_ptr()), None, None, None, None);
        let _ = RegCloseKey(hkey);
        res.is_ok()
    }
}

pub fn set_startup_enabled(enable: bool) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(RUN_KEY.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let ok = if enable {
            if let Ok(exe) = std::env::current_exe() {
                let mut cmd: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().collect();
                cmd.push(0);
                let bytes = std::slice::from_raw_parts(
                    cmd.as_ptr() as *const u8,
                    cmd.len() * std::mem::size_of::<u16>(),
                );
                RegSetValueExW(hkey, PCWSTR(VAL_NAME.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
            } else {
                false
            }
        } else {
            RegDeleteValueW(hkey, PCWSTR(VAL_NAME.as_ptr())).is_ok()
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_app_matching() {
        let mut cfg = AppConfig {
            enabled: false,
            mode: BlurMode::Acrylic,
            coverage: 42.5,
            intensity: 0.75,
            side: ScreenSide::Top,
            monitor: MonitorTarget::Device("\\\\.\\DISPLAY2".to_string()),
            remember_settings: true,
            exclude_from_capture: true,
            hotkey_enabled: false,
            auto_trigger_enabled: true,
            watched_apps: default_watched_apps(),
        };
        assert!(cfg.add_watched_app("  Zoom.exe "));
        assert!(!cfg.add_watched_app("zoom"));
        assert!(cfg.matches_app("whatsapp.root", ""));
        assert!(cfg.matches_app("chrome", "(3) whatsapp web - google chrome"));
        assert!(cfg.matches_app("telegram", "telegram"));
        assert!(!cfg.matches_app("code", "main.rs - blurbar - visual studio code"));

        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.mode, BlurMode::Acrylic);
        assert_eq!(parsed.side, ScreenSide::Top);
        assert_eq!(parsed.auto_trigger_enabled, true);
        assert!(parsed.watched_apps.contains(&"zoom".to_string()));
    }
}
