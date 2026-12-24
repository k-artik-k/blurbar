#![windows_subsystem = "windows"]

mod compositor;
mod config;
mod installer;
mod modes;
mod overlay;
mod settings;
mod tray;
mod watcher;

use crate::config::{is_startup_enabled, AppConfig};
use crate::overlay::{create_overlay_windows, AppState};
use crate::tray::TrayHost;
use windows::core::*;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, RoInitialize, DQTAT_COM_NONE,
    DQTYPE_THREAD_CURRENT, RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, TranslateMessage, MSG};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--install") {
        let launch = !args.iter().any(|a| a == "--silent");
        if let Err(e) = installer::run_install(launch) {
            eprintln!("Install failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--uninstall") {
        if let Err(e) = installer::run_uninstall() {
            eprintln!("Uninstall failed: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    unsafe {
        // Prevent duplicate instances running at the same time
        let _mutex = CreateMutexW(None, false, w!("Local\\BlurBar_SingleInstance_Mutex"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RoInitialize(RO_INIT_SINGLETHREADED)?;

        let dq_opts = DispatcherQueueOptions {
            dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        };
        let _dq = CreateDispatcherQueueController(dq_opts)?;

        let cfg = AppConfig::load();
        let start_with_windows = is_startup_enabled();
        let state = AppState::new(cfg, start_with_windows);

        create_overlay_windows(state.clone())?;
        let _tray = TrayHost::new(state)?;

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        Ok(())
    }
}
