pub mod d2d;
pub mod desktop_host;
pub mod dialog;
pub mod drag_source;
pub mod drop_target;
pub mod dwm;
pub mod fence_window;
pub mod hooks;
pub mod quick_search;
pub mod settings_window;
pub mod shell;
pub mod theme;
pub mod tray;
pub mod update;
pub mod watcher;

use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

fn system_directory() -> std::io::Result<std::path::PathBuf> {
    use std::{io, path::PathBuf};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buf = [0u16; 512];
    // SAFETY: 提供可写的系统目录缓冲区，长度以宽字符计。
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(io::Error::other("无法定位系统目录"));
    }
    let system = PathBuf::from(String::from_utf16_lossy(buf.get(..len).unwrap_or_default()));
    Ok(system)
}

pub fn to_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&v| v == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

// 已经处于 MTA 时沿用现有单元，仅平衡本次成功的初始化。
fn with_com<T>(action: impl FnOnce() -> T) -> T {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: 守卫只在初始化成功的同一线程销毁。
            unsafe { CoUninitialize() }
        }
    }
    // SAFETY: 保留参数为空，S_OK 和 S_FALSE 均需要反初始化。
    let _guard = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .is_ok()
        .then(|| Guard);
    action()
}

#[test]
fn wide_roundtrip_stops_at_first_nul() {
    let mut text = to_wide("桌面📁");
    assert_eq!(text.last(), Some(&0));
    text.push(65);
    assert_eq!(from_wide(&text), "桌面📁");
}
