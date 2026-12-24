use crate::config::set_startup_enabled;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_WRITE, REG_CREATE_KEY_DISPOSITION, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP};

const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\BlurBar";

pub fn install_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join("BlurBar"))
}

pub fn shortcut_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| {
        PathBuf::from(d)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("BlurBar.lnk")
    })
}

fn close_running_instance() {
    unsafe {
        if let Ok(ov) = FindWindowW(w!("BlurBarOverlayClass"), None) {
            if !ov.is_invalid() {
                let _ = PostMessageW(ov, WM_APP + 4, WPARAM(0), LPARAM(0));
                std::thread::sleep(std::time::Duration::from_millis(350));
            }
        }
    }
}

pub fn run_install(launch_after: bool) -> Result<(), String> {
    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = install_dir().ok_or("LOCALAPPDATA not set")?;
    let target_exe = dir.join("BlurBar.exe");

    close_running_instance();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    if cur_exe.canonicalize().ok() != target_exe.canonicalize().ok() {
        fs::copy(&cur_exe, &target_exe).map_err(|e| e.to_string())?;
    }

    if let Some(lnk) = shortcut_path() {
        if let Some(parent) = lnk.parent() {
            let _ = fs::create_dir_all(parent);
        }
        create_shortcut(&target_exe, &dir, &lnk)?;
    }

    write_uninstall_entry(&target_exe, &dir)?;

    if launch_after {
        let _ = Command::new(&target_exe).spawn();
    }
    Ok(())
}

pub fn run_uninstall() -> Result<(), String> {
    close_running_instance();
    let _ = set_startup_enabled(false);

    if let Some(lnk) = shortcut_path() {
        let _ = fs::remove_file(lnk);
    }

    unsafe {
        let mut sub: Vec<u16> = UNINSTALL_KEY.encode_utf16().chain(std::iter::once(0)).collect();
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(sub.as_mut_ptr()));
    }

    if let Some(dir) = install_dir() {
        if dir.exists() {
            // Schedule delayed removal after this process exits
            let cmd = format!(
                "ping 127.0.0.1 -n 2 > nul & rmdir /s /q \"{}\"",
                dir.display()
            );
            let _ = Command::new("cmd.exe").args(["/C", &cmd]).spawn();
        }
    }
    Ok(())
}

fn create_shortcut(target: &Path, work_dir: &Path, lnk_path: &Path) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let target_w = wide(target.to_string_lossy().as_ref());
            let dir_w = wide(work_dir.to_string_lossy().as_ref());
            let desc_w = wide("BlurBar Screen Privacy Overlay");
            link.SetPath(PCWSTR(target_w.as_ptr()))?;
            link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))?;
            link.SetIconLocation(PCWSTR(target_w.as_ptr()), 0)?;
            let pf: IPersistFile = link.cast()?;
            let lnk_w = wide(lnk_path.to_string_lossy().as_ref());
            pf.Save(PCWSTR(lnk_w.as_ptr()), true)?;
            Ok(())
        })();
        CoUninitialize();
        res.map_err(|e| e.to_string())
    }
}

fn write_uninstall_entry(exe_path: &Path, dir: &Path) -> Result<(), String> {
    unsafe {
        let sub_w = wide(UNINSTALL_KEY);
        let mut hkey = HKEY::default();
        let mut disp = REG_CREATE_KEY_DISPOSITION::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            Some(&mut disp),
        )
        .ok()
        .map_err(|e| format!("RegCreateKeyExW: {e}"))?;

        let exe_s = exe_path.to_string_lossy();
        let dir_s = dir.to_string_lossy();
        let uninst = format!("\"{}\" --uninstall", exe_s);
        let size_kb = (fs::metadata(exe_path).map(|m| m.len()).unwrap_or(512_000) / 1024).max(1) as u32;

        set_sz(hkey, "DisplayName", "BlurBar");
        set_sz(hkey, "DisplayVersion", "2.0.0");
        set_sz(hkey, "Publisher", "Kartikeya");
        set_sz(hkey, "DisplayIcon", &exe_s);
        set_sz(hkey, "InstallLocation", &dir_s);
        set_sz(hkey, "UninstallString", &uninst);
        set_sz(hkey, "URLInfoAbout", "https://github.com/k-artik-k/blurbar");
        set_dword(hkey, "NoModify", 1);
        set_dword(hkey, "NoRepair", 1);
        set_dword(hkey, "EstimatedSize", size_kb);

        let _ = RegCloseKey(hkey);
        Ok(())
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn set_sz(hkey: HKEY, name: &str, val: &str) {
    let nw = wide(name);
    let vw = wide(val);
    let bytes = std::slice::from_raw_parts(vw.as_ptr() as *const u8, vw.len() * 2);
    let _ = RegSetValueExW(hkey, PCWSTR(nw.as_ptr()), 0, REG_SZ, Some(bytes));
}

unsafe fn set_dword(hkey: HKEY, name: &str, val: u32) {
    let nw = wide(name);
    let bytes = val.to_le_bytes();
    let _ = RegSetValueExW(hkey, PCWSTR(nw.as_ptr()), 0, REG_DWORD, Some(&bytes));
}
