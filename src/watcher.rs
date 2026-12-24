use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

#[derive(Debug, Clone)]
pub struct ForegroundInfo {
    pub exe_stem: String,
    pub title: String,
    pub class_name: String,
    pub pid: u32,
}

pub fn query_foreground() -> Option<ForegroundInfo> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));

        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..title_len.max(0) as usize])
            .to_ascii_lowercase();

        let mut cls_buf = [0u16; 128];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf);
        let class_name = String::from_utf16_lossy(&cls_buf[..cls_len.max(0) as usize]);

        let mut exe_stem = String::new();
        if pid != 0 {
            if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut path_buf = [0u16; 512];
                let mut len = path_buf.len() as u32;
                if QueryFullProcessImageNameW(
                    proc_h,
                    PROCESS_NAME_WIN32,
                    PWSTR(path_buf.as_mut_ptr()),
                    &mut len,
                )
                .is_ok()
                {
                    let full = String::from_utf16_lossy(&path_buf[..len as usize]);
                    let file = full
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    exe_stem = file.strip_suffix(".exe").unwrap_or(&file).to_string();
                }
                let _ = CloseHandle(proc_h);
            }
        }

        Some(ForegroundInfo {
            exe_stem,
            title,
            class_name,
            pid,
        })
    }
}

/// Returns true when the foreground window belongs to BlurBar itself or a system tray/popup menu,
/// so auto-trigger never hides the overlay while the user interacts with Settings or menus.
pub fn is_ignored_foreground(info: &ForegroundInfo, own_pid: u32) -> bool {
    if info.pid == own_pid {
        return true;
    }
    matches!(
        info.class_name.as_str(),
        "#32768" | "Shell_TrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland"
    )
}
