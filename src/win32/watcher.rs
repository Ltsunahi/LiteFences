use super::{shell, to_wide};
use std::{
    collections::HashSet,
    io,
    path::PathBuf,
    ptr::null,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*, Storage::FileSystem::*, System::Threading::*, UI::WindowsAndMessaging::*,
};

pub const WM_APP_DESKTOP_CHANGED: u32 = WM_APP + 4;
const QUIET: Duration = Duration::from_millis(300);

pub struct DesktopWatcher {
    stop: HANDLE,
    worker: Option<JoinHandle<()>>,
}

impl DesktopWatcher {
    pub fn start(hwnd: HWND, extra_dirs: Vec<PathBuf>) -> io::Result<Self> {
        // 桌面优先，另为停止事件预留等待槽位。
        let mut seen = HashSet::new();
        let paths = shell::desktop_dirs()
            .chain(extra_dirs)
            .filter(|p| {
                seen.insert(
                    crate::model::groups::key(&p.to_string_lossy())
                        .trim_end_matches('\\')
                        .to_owned(),
                )
            })
            .take(60)
            .map(to_wide)
            .collect();
        // SAFETY: 创建匿名手动复位事件，由 Drop 在工作线程退出后关闭。
        let stop = unsafe { CreateEventW(null(), 1, 0, null()) };
        if stop.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut watcher = Self { stop, worker: None };
        let (target, event) = (hwnd as usize, stop as usize);
        watcher.worker = Some(
            thread::Builder::new()
                .name("DesktopWatcher".into())
                .spawn(move || watch(target as HWND, event as HANDLE, paths))?,
        );
        Ok(watcher)
    }
}
impl Drop for DesktopWatcher {
    fn drop(&mut self) {
        // SAFETY: stop 在整个等待期间保持有效。
        unsafe {
            SetEvent(self.stop);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // SAFETY: 已无线程使用此事件。
        unsafe {
            CloseHandle(self.stop);
        }
    }
}
fn watch(hwnd: HWND, stop: HANDLE, paths: Vec<Vec<u16>>) {
    let mut handles = vec![stop];
    let mask =
        FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
    for path in paths {
        // SAFETY: 路径以零结尾，系统同步读取。
        let h = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, mask) };
        if h != INVALID_HANDLE_VALUE {
            handles.push(h);
        } else {
            crate::app::log(&format!("目录监听失败 {}", io::Error::last_os_error()));
        }
    }
    // 注册完成后合并补刷一次，覆盖切换监听期间及旧线程防抖中的变更。
    let mut deadline = Some(Instant::now() + QUIET);
    loop {
        let timeout = deadline.map_or(INFINITE, |t| {
            t.saturating_duration_since(Instant::now()).as_millis() as u32
        });
        // SAFETY: 数组包含停止事件及至多 60 个有效的通知句柄。
        let result =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, timeout) };
        match result {
            WAIT_OBJECT_0 => break,
            WAIT_TIMEOUT => {
                deadline = None;
                // SAFETY: 控制器晚于监听器销毁，消息不携带指针。
                unsafe {
                    PostMessageW(hwnd, WM_APP_DESKTOP_CHANGED, 0, 0);
                }
            }
            i if (i as usize) < handles.len() => {
                deadline = Some(Instant::now() + QUIET);
                let h = handles[i as usize];
                // SAFETY: 只重新激活已触发的通知，失败时移除并释放。
                if unsafe { FindNextChangeNotification(h) } == 0 {
                    handles.swap_remove(i as usize);
                    // SAFETY: 该句柄已从等待集合移除。
                    unsafe {
                        FindCloseChangeNotification(h);
                    }
                }
            }
            _ => break,
        }
    }
    for h in handles.into_iter().skip(1) {
        // SAFETY: 线程独占所有通知句柄，跳过借用的停止事件。
        unsafe {
            FindCloseChangeNotification(h);
        }
    }
}
