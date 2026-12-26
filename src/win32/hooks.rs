use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub const WM_APP_QUICK_HIDE: u32 = WM_APP + 1;
pub(crate) const CHECK_DESKTOP: u32 = WM_APP + 2;
thread_local! {
 static TARGET:Cell<HWND>=const { Cell::new(std::ptr::null_mut()) };
 static LAST:Cell<Option<(u32,POINT)>>=const { Cell::new(None) };
}

unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && w == WM_LBUTTONDOWN as usize {
        // SAFETY: WH_MOUSE_LL 的有效点击消息提供只读结构，坐标和时间按值复制。
        let (pt, time) = unsafe {
            let m = &*(l as *const MSLLHOOKSTRUCT);
            (m.pt, m.time)
        };
        let last = LAST.replace(Some((time, pt)));
        // SAFETY: 只读系统参数并异步投递坐标，跨进程命中测试交给控制器。
        unsafe {
            if let Some((t, p)) = last
                && time.wrapping_sub(t) <= GetDoubleClickTime()
                && pt.x.abs_diff(p.x) <= GetSystemMetrics(SM_CXDOUBLECLK) as u32 / 2
                && pt.y.abs_diff(p.y) <= GetSystemMetrics(SM_CYDOUBLECLK) as u32 / 2
            {
                LAST.set(None);
                PostMessageW(TARGET.get(), CHECK_DESKTOP, pt.x as usize, pt.y as isize);
            }
        }
    }
    // SAFETY: 原样传递消息，不拦截输入。
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
}
pub struct MouseHook(HHOOK);
impl MouseHook {
    pub fn install(hwnd: HWND) -> Option<Self> {
        TARGET.set(hwnd);
        // SAFETY: 回调在安装线程执行，模块在进程期间有效。
        let h = unsafe {
            SetWindowsHookExW(
                WH_MOUSE_LL,
                Some(mouse),
                GetModuleHandleW(std::ptr::null()),
                0,
            )
        };
        (!h.is_null()).then_some(Self(h))
    }
}
impl Drop for MouseHook {
    fn drop(&mut self) {
        // SAFETY: 唯一持有的钩子只卸载一次。
        unsafe {
            UnhookWindowsHookEx(self.0);
        }
        LAST.set(None);
    }
}
pub fn register_hotkey(
    hwnd: windows::Win32::Foundation::HWND,
    id: i32,
    modifiers: u32,
    vk: u32,
) -> bool {
    // SAFETY: 系统校验窗口句柄，参数均按值传入。
    unsafe { RegisterHotKey(hwnd.0, id, modifiers | MOD_NOREPEAT, vk) != 0 }
}
pub fn unregister_hotkey(hwnd: windows::Win32::Foundation::HWND, id: i32) {
    // SAFETY: 注销同一窗口下的指定编号。
    unsafe {
        UnregisterHotKey(hwnd.0, id);
    }
}

// 低级钩子已经返回，允许在这里调用 Explorer 的辅助功能接口。
pub(crate) fn check_desktop(hwnd: HWND, x: i32, y: i32) {
    if super::desktop_host::is_point_on_empty_desktop(x, y) {
        // SAFETY: 只给本线程控制器投递无指针消息。
        unsafe {
            PostMessageW(hwnd, WM_APP_QUICK_HIDE, 0, 0);
        }
    }
}

pub const SEARCH_ID: i32 = 2;
pub fn register_search(hwnd: HWND) -> bool {
    register_hotkey(
        windows::Win32::Foundation::HWND(hwnd),
        SEARCH_ID,
        MOD_CONTROL | MOD_ALT,
        b'F' as u32,
    )
}
