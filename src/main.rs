#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    println!("LiteFences 适用于 Windows 10/11。");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use litefences::{app, win32::to_wide};
    use std::{env, process::ExitCode, ptr::null};
    use windows_sys::Win32::{
        Foundation::*,
        System::{Ole::*, Threading::CreateMutexW},
        UI::HiDpi::*,
    };
    std::panic::set_hook(Box::new(|info| app::log(&info.to_string())));
    // SAFETY: 在创建任何窗口前设置进程 DPI，并在当前主线程初始化 STA。
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if OleInitialize(null()) < 0 {
            app::log("OLE 初始化失败");
            return ExitCode::FAILURE;
        }
    }
    let suffix = env::var("LITEFENCES_DESKTOP_INSTANCE").unwrap_or_default();
    let name = to_wide(format!(r"Local\LiteFencesDesktop{suffix}"));
    // SAFETY: 名称以零结尾，无需取得所有权。紧接调用读取错误码。
    let (mutex, error) = unsafe {
        let m = CreateMutexW(null(), 0, name.as_ptr());
        (m, GetLastError())
    };
    let test = env::args_os().any(|arg| arg == "--self-test");
    let reset = env::args_os().any(|arg| arg == "--reset-layout");
    let code = if mutex.is_null() {
        app::log("无法创建实例互斥量");
        ExitCode::FAILURE
    } else if test {
        ExitCode::from(app::run_self_test(reset) as u8)
    } else if error == ERROR_ALREADY_EXISTS {
        ExitCode::SUCCESS
    } else if let Err(e) = app::run(reset) {
        app::log(&format!("启动失败 {e}"));
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    };
    // SAFETY: 窗口和设备均已释放，平衡上面的初始化与有效句柄。
    unsafe {
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
        OleUninitialize();
    }
    code
}
