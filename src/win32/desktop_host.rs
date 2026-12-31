use crate::model::layout::RectI;
use std::{fs, path::Path};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::*,
        },
        System::Variant::VARIANT,
        UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
    },
    core::{BOOL, PCWSTR, w},
};

pub const FENCE_EX_STYLE: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);

pub fn animations_enabled() -> bool {
    let mut enabled = BOOL::default();
    // SAFETY: SPI_GETCLIENTAREAANIMATION 同步写入一个 BOOL。
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            Default::default(),
        )
    };
    result.is_err() || enabled.as_bool()
}

pub fn is_foreground_fullscreen() -> bool {
    // SAFETY: 只查询前台窗口，进程号和类名写入局部缓冲区。
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    let mut class = [0u16; 256];
    // SAFETY: 句柄仅用于查询，窗口已销毁时按查询失败处理。
    let len = unsafe {
        if hwnd.is_invalid()
            || IsIconic(hwnd).as_bool()
            || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0
            || pid == std::process::id()
        {
            return false;
        }
        GetClassNameW(hwnd, &mut class)
    };
    if len == 0
        || matches!(
            String::from_utf16_lossy(class.get(..len as usize).unwrap_or_default()).as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "XamlExplorerHostIslandWindow"
                | "NotifyIconOverflowWindow"
                | "TaskListThumbnailWnd"
                | "Shell_InputSwitchTopLevelWindow"
        )
    {
        return false;
    }
    let mut rect = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: 两个输出结构均有效，已设置 MONITORINFO 大小。
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetWindowRect(hwnd, &mut rect).is_err() || !GetMonitorInfoW(monitor, &mut info).as_bool()
        {
            return false;
        }
    }
    let screen = info.rcMonitor;
    rect.left <= screen.left
        && rect.top <= screen.top
        && rect.right >= screen.right
        && rect.bottom >= screen.bottom
}

pub fn attach_to_desktop_owner(hwnd: HWND) {
    let Some(root) = desktop_root() else { return };
    // SAFETY: 分区是本线程的顶层 WS_POPUP，GWLP_HWNDPARENT 只更改所有者。
    unsafe {
        if GetWindowLongPtrW(hwnd, GWLP_HWNDPARENT) != root.0 as isize {
            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, root.0 as isize);
        }
    }
}

pub fn detach_desktop_owner(hwnd: HWND) {
    // SAFETY: 仅解除本线程顶层分区窗口的所有者关系。
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0);
    }
}

pub fn pin_to_topmost(hwnd: HWND) {
    detach_desktop_owner(hwnd);
    set_z_order(hwnd, HWND_TOPMOST);
}

pub fn unpin_from_topmost(hwnd: HWND) {
    set_z_order(hwnd, HWND_NOTOPMOST);
    pin_to_desktop_bottom(hwnd);
}

pub(super) fn is_desktop_root(hwnd: HWND) -> bool {
    // SAFETY: 仅在前台窗口下查找桌面视图，普通应用无需枚举桌面宿主。
    !hwnd.is_invalid()
        && unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), PCWSTR::null()) }
            .is_ok()
        && desktop_root() == Some(hwnd)
}

fn desktop_root() -> Option<HWND> {
    desktop_view().map(|(root, _)| root)
}

pub fn desktop_anchor_insert_after() -> HWND {
    let Some(mut current) = desktop_root() else {
        return HWND_TOP;
    };
    // 跳过同进程窗口，避免分区互为锚点。限制步数以防遍历时层级变化。
    for _ in 0..512 {
        // SAFETY: 只查询相邻窗口，矩形、进程号和 DWM 属性均写入对应大小的局部变量。
        unsafe {
            let Ok(prev) = GetWindow(current, GW_HWNDPREV) else {
                break;
            };
            let mut pid = 0;
            if GetWindowThreadProcessId(prev, Some(&mut pid)) == 0 {
                break;
            }
            current = prev;
            let mut rect = RECT::default();
            if pid == std::process::id()
                || !IsWindowVisible(prev).as_bool()
                || IsIconic(prev).as_bool()
                || GetWindowLongW(prev, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
                || GetWindowRect(prev, &mut rect).is_err()
                || rect.right <= rect.left
                || rect.bottom <= rect.top
            {
                continue;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                prev,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked == 0
            {
                return prev;
            }
        }
    }
    HWND_TOP
}

pub fn is_window_behind_desktop(hwnd: HWND) -> bool {
    let Some(mut current) = desktop_root() else {
        return false;
    };
    for _ in 0..512 {
        // SAFETY: 只比较窗口句柄，查询失败即结束。
        let Ok(next) = (unsafe { GetWindow(current, GW_HWNDNEXT) }) else {
            break;
        };
        if next == hwnd {
            return true;
        }
        current = next;
    }
    false
}

pub fn pin_to_desktop_bottom(hwnd: HWND) {
    attach_to_desktop_owner(hwnd);
    set_z_order(hwnd, desktop_anchor_insert_after());
}

fn set_z_order(hwnd: HWND, after: HWND) {
    // SAFETY: 只调整 Z 序，不激活或改变几何位置。
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
        );
    }
}

/// # Safety
/// 仅可在 WM_WINDOWPOSCHANGING 中传入该消息独占可写的 WINDOWPOS 指针。
pub unsafe fn keep_at_bottom_in_windowposchanging(lparam: LPARAM) {
    // SAFETY: 消息分发期间由调用方保证 WINDOWPOS 有效。
    if let Some(pos) = unsafe { (lparam.0 as *mut WINDOWPOS).as_mut() } {
        // 显式取消置顶后再定位，纯几何变化无需重新查找桌面。
        if pos.hwndInsertAfter != HWND_NOTOPMOST && !pos.flags.contains(SWP_NOZORDER) {
            let anchor = desktop_anchor_insert_after();
            // 显示桌面时目标和锚点都可能是 HWND_TOP，保留原请求。
            if anchor != pos.hwnd && anchor != pos.hwndInsertAfter {
                pos.hwndInsertAfter = anchor;
            }
        }
    }
}

pub fn register_taskbar_created_message() -> u32 {
    // SAFETY: 消息名是静态宽字符串。
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

fn desktop_view() -> Option<(HWND, HWND)> {
    // SAFETY: 只查询窗口句柄和进程号，输出指针指向局部变量。
    unsafe {
        let mut explorer = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut explorer));
        if explorer == 0 {
            return None;
        }
        for class in [w!("Progman"), w!("WorkerW")] {
            let mut after = None;
            while let Ok(root) = FindWindowExW(None, after, class, PCWSTR::null()) {
                after = Some(root);
                let mut pid = 0;
                GetWindowThreadProcessId(root, Some(&mut pid));
                if pid != explorer {
                    continue;
                }
                let Ok(view) =
                    FindWindowExW(Some(root), None, w!("SHELLDLL_DefView"), PCWSTR::null())
                else {
                    continue;
                };
                return Some((root, view));
            }
        }
        None
    }
}

fn shell_view() -> Option<(HWND, HWND, HWND)> {
    let (root, view) = desktop_view()?;
    // SAFETY: 仅查询桌面视图的子窗口，Explorer 重启期间允许列表暂时不存在。
    let list =
        unsafe { FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null()) }.ok()?;
    Some((root, view, list))
}

pub fn find_desktop_shell_view() -> Option<(HWND, HWND)> {
    shell_view().map(|(_, view, list)| (view, list))
}

pub fn is_point_on_empty_desktop(screen_x: i32, screen_y: i32) -> bool {
    let point = POINT {
        x: screen_x,
        y: screen_y,
    };
    let Some((root, view, list)) = shell_view() else {
        return false;
    };
    // SAFETY: 坐标按值传入，仅比较返回的句柄。
    let hit = unsafe { WindowFromPoint(point) };
    if hit != list {
        return hit == root || hit == view;
    }
    // 跨进程不能直接传 LVM_HITTEST 指针。只接受列表背景，排除图标子项。
    super::with_com(|| {
        let mut object = None;
        let mut child = VARIANT::default();
        // SAFETY: COM 已初始化，输出对象和 VARIANT 在本线程作用域内释放。
        unsafe {
            if AccessibleObjectFromPoint(point, &mut object, &mut child).is_err() {
                return false;
            }
            let Some(object) = object else { return false };
            object
                .get_accRole(&child)
                .ok()
                .and_then(|role| i32::try_from(&role).ok())
                == Some(ROLE_SYSTEM_LIST as i32)
        }
    })
}

fn icons_hidden(list: HWND) -> Option<bool> {
    // SAFETY: 仅读取列表自身的可见位，避免父窗口暂时隐藏影响判断。
    let style = unsafe { GetWindowLongW(list, GWL_STYLE) } as u32;
    (style != 0).then_some(style & WS_VISIBLE.0 == 0)
}

pub fn native_icons_hidden() -> Option<bool> {
    let (_, list) = find_desktop_shell_view()?;
    icons_hidden(list)
}

/// 标记只代表本程序隐藏的图标，恢复时保留用户原有的隐藏设置。
pub fn toggle_native_desktop_icons(hide: bool, flag_path: &Path) {
    let Some((view, list)) = find_desktop_shell_view() else {
        return;
    };
    let Some(hidden) = icons_hidden(list) else {
        return;
    };
    if !hide && !flag_path.is_file() {
        return;
    }
    if hide && !hidden && !flag_path.is_file() {
        if let Some(parent) = flag_path.parent()
            && fs::create_dir_all(parent).is_err()
        {
            return;
        }
        // 先落盘再切换，Explorer 无响应时保留标记供下次恢复。
        if fs::File::create_new(flag_path)
            .and_then(|file| file.sync_all())
            .is_err()
        {
            return;
        }
    }
    if hidden != hide {
        // SAFETY: 命令只带整数参数，超时后不依赖本地内存。
        unsafe {
            SendMessageTimeoutW(
                view,
                WM_COMMAND,
                WPARAM(0x7402),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            );
        }
    }
    if !hide && icons_hidden(list) == Some(false) {
        let _ = fs::remove_file(flag_path);
    }
}

pub(super) fn monitor_area(monitor: HMONITOR) -> Option<(RectI, u32)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut x, mut y) = (96, 96);
    // SAFETY: 已设置结构大小，DPI 输出各自指向独立的 u32。
    unsafe {
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() || x == 0 {
            x = 96
        }
    }
    let r = info.rcWork;
    Some((
        RectI {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        },
        x,
    ))
}

pub fn work_area_at_point(x: i32, y: i32) -> (RectI, u32) {
    // SAFETY: 屏幕坐标按值传入，屏幕外的点取最近显示器。
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    monitor_area(monitor).unwrap_or_else(primary_work_area)
}

pub fn primary_work_area() -> (RectI, u32) {
    // SAFETY: 主显示器包含虚拟桌面原点。
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    monitor_area(monitor).unwrap_or((RectI::default(), 96))
}

pub fn enumerate_monitor_work_areas() -> Vec<(RectI, u32)> {
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        if let Some(area) = monitor_area(m) {
            // SAFETY: 枚举同步串行调用，data 指向下方独占的结果容器。
            unsafe {
                (&mut *(data.0 as *mut Vec<(RectI, u32)>)).push(area);
            }
        }
        BOOL(1)
    }
    let mut areas = Vec::new();
    // SAFETY: areas 在枚举结束前保持有效，回调不保存其指针。
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM((&raw mut areas) as isize));
    }
    if areas.is_empty() {
        areas.push(primary_work_area())
    }
    areas
}

#[test]
fn pin_preserves_geometry_and_flags() {
    let mut pos = WINDOWPOS {
        // 使用非空占位句柄，避免与 HWND_TOP 相等。
        hwnd: HWND(std::ptr::dangling_mut::<u32>().cast()),
        hwndInsertAfter: HWND_TOPMOST,
        x: -100,
        cy: 200,
        flags: SWP_NOACTIVATE,
        ..Default::default()
    };
    // SAFETY: pos 在调用期间独占可写。
    unsafe { keep_at_bottom_in_windowposchanging(LPARAM((&raw mut pos) as isize)) }
    // 桌面层级随时可能变化，不能依赖第二次查询返回相同句柄。
    assert_ne!(pos.hwndInsertAfter, HWND_TOPMOST);
    pos.hwndInsertAfter = HWND_NOTOPMOST;
    // SAFETY: pos 在调用期间独占可写。
    unsafe { keep_at_bottom_in_windowposchanging(LPARAM((&raw mut pos) as isize)) }
    assert_eq!(pos.hwndInsertAfter, HWND_NOTOPMOST);
    assert_eq!((pos.x, pos.cy, pos.flags), (-100, 200, SWP_NOACTIVATE));
}
