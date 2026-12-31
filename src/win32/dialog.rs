use super::{to_wide, with_com};
use crate::model::{
    i18n::t,
    version::{format_hotkey, is_valid_hotkey},
};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows::Win32::{Foundation::HWND, System::Com::*, UI::Shell::*};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::GetDpiForSystem, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub fn pick_save_json(owner: HWND, title: &str, default_name: &str) -> Option<PathBuf> {
    pick_json(owner, title, Some(default_name))
}
pub fn pick_open_json(owner: HWND, title: &str) -> Option<PathBuf> {
    pick_json(owner, title, None)
}
fn pick_json(owner: HWND, title: &str, default_name: Option<&str>) -> Option<PathBuf> {
    use windows::core::{PCWSTR, w};
    with_com(|| {
        // SAFETY: UI 线程的 COM 单元覆盖对话框生命周期，筛选器使用静态宽字符串。
        let dlg: IFileDialog = unsafe {
            let (dlg, flags): (IFileDialog, _) = if let Some(name) = default_name {
                let save: IFileSaveDialog =
                    CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                save.SetFileName(PCWSTR(to_wide(name).as_ptr())).ok()?;
                (save.into(), FOS_OVERWRITEPROMPT)
            } else {
                let open: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
                (open.into(), FOS_FILEMUSTEXIST)
            };
            dlg.SetOptions(
                dlg.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | flags,
            )
            .ok()?;
            dlg.SetFileTypes(&[Common::COMDLG_FILTERSPEC {
                pszName: w!("JSON (*.json)"),
                pszSpec: w!("*.json"),
            }])
            .ok()?;
            dlg.SetDefaultExtension(w!("json")).ok()?;
            dlg
        };
        show_picker(&dlg, owner, title)
    })
}
fn show_picker(dlg: &IFileDialog, owner: HWND, title: &str) -> Option<PathBuf> {
    // SAFETY: 同步显示期间所有者有效，复制路径后释放 COM 分配的缓冲区。
    unsafe {
        dlg.SetTitle(windows::core::PCWSTR(to_wide(title).as_ptr()))
            .ok()?;
        dlg.Show(Some(owner)).ok()?;
        item_path(&dlg.GetResult().ok()?)
    }
}

fn item_path(item: &IShellItem) -> Option<PathBuf> {
    // SAFETY: 复制 Shell 返回的宽字符串后释放 COM 分配的缓冲区。
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        Some(path.into())
    }
}

pub fn pick_ico_file(owner: HWND, title: &str) -> Option<PathBuf> {
    use windows::core::{PCWSTR, w};
    with_com(|| {
        let label = to_wide(t("图标文件 (*.ico)", "Icon files (*.ico)"));
        // SAFETY: COM 单元和筛选器字符串在同步选择期间有效。
        let dlg: IFileOpenDialog = unsafe {
            let dlg: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dlg.SetOptions(
                dlg.GetOptions().ok()?
                    | FOS_FORCEFILESYSTEM
                    | FOS_FILEMUSTEXIST
                    | FOS_PATHMUSTEXIST,
            )
            .ok()?;
            dlg.SetFileTypes(&[Common::COMDLG_FILTERSPEC {
                pszName: PCWSTR(label.as_ptr()),
                pszSpec: w!("*.ico"),
            }])
            .ok()?;
            dlg
        };
        show_picker(&dlg, owner, title)
    })
}

pub fn pick_files(owner: HWND, title: &str) -> Vec<PathBuf> {
    with_com(|| {
        // SAFETY: 所有者和标题在同步调用期间有效，所有 COM 接口在当前单元内释放。
        let items = unsafe {
            let dlg: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dlg.SetOptions(
                dlg.GetOptions().ok()?
                    | FOS_ALLOWMULTISELECT
                    | FOS_FORCEFILESYSTEM
                    | FOS_FILEMUSTEXIST,
            )
            .ok()?;
            dlg.SetTitle(windows::core::PCWSTR(to_wide(title).as_ptr()))
                .ok()?;
            dlg.Show(Some(owner)).ok()?;
            dlg.GetResults().ok()?
        };
        // SAFETY: 结果数组在遍历期间存活，索引小于返回的项目数。
        let count = unsafe { items.GetCount() }.ok()?;
        (0..count)
            .map(|i| {
                // SAFETY: 索引来自同一结果数组的有效范围。
                let item = unsafe { items.GetItemAt(i) }.ok()?;
                item_path(&item)
            })
            .collect::<Option<Vec<_>>>()
    })
    .unwrap_or_default()
}

pub fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    with_com(|| {
        // SAFETY: 在 UI 单元中创建并释放对话框，复制路径后归还 COM 缓冲区。
        unsafe {
            let dlg: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dlg.SetOptions(
                dlg.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
            )
            .ok()?;
            show_picker(&dlg, owner, title)
        }
    })
}

unsafe extern "system" fn proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    let id = (w & 0xffff) as i32;
    let result = match msg {
        WM_CLOSE => IDCANCEL,
        WM_COMMAND if matches!(id, IDOK | IDCANCEL) => id,
        // SAFETY: 原样转发系统消息。
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    };
    // SAFETY: 仅记录整数结果，窗口由局部消息循环统一销毁。
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, result as isize);
    }
    0
}

pub fn prompt_text(
    owner: HWND,
    title: &str,
    prompt: &str,
    initial: &str,
    is_dark: bool,
) -> Option<String> {
    prompt_input(owner, title, prompt, initial, is_dark, None)
}

pub fn prompt_hotkey(
    owner: HWND,
    controller: HWND,
    title: &str,
    current_modifiers: u32,
    current_vk: u32,
    is_dark: bool,
) -> Option<(u32, u32)> {
    let mut keys = (current_modifiers, current_vk);
    prompt_input(
        owner,
        title,
        t(
            "请按下包含 Ctrl、Alt、Shift 或 Win 的组合键。",
            "Press a key with Ctrl, Alt, Shift or Win.",
        ),
        &format_hotkey(keys.0, keys.1),
        is_dark,
        Some((controller, &mut keys)),
    )?;
    is_valid_hotkey(keys.0, keys.1).then_some(keys)
}

fn held_modifiers() -> u32 {
    // SAFETY: 只查询本线程消息队列对应的按键状态。
    let down = |key: u16| unsafe { GetKeyState(key as i32) < 0 };
    u32::from(down(VK_MENU))
        | (u32::from(down(VK_CONTROL)) << 1)
        | (u32::from(down(VK_SHIFT)) << 2)
        | (u32::from(down(VK_LWIN) || down(VK_RWIN)) << 3)
}

fn prompt_input(
    owner: HWND,
    title: &str,
    prompt: &str,
    initial: &str,
    is_dark: bool,
    mut recording: Option<(HWND, &mut (u32, u32))>,
) -> Option<String> {
    let owner = owner.0;
    let class = to_wide("LiteFences.Input");
    // SAFETY: 类名在创建期间有效，窗口过程与模块同寿命。
    let (hwnd, instance, dpi) = unsafe {
        let instance = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        let dpi = GetDpiForSystem() as i32;
        let width = 432 * dpi / 96;
        let height = 194 * dpi / 96;
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class.as_ptr(),
            to_wide(title).as_ptr(),
            WS_CAPTION | WS_SYSMENU,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            owner,
            null_mut(),
            instance,
            null(),
        );
        (hwnd, instance, dpi)
    };
    if hwnd.is_null() {
        return None;
    }
    let px = |n: i32| n * dpi / 96;
    // SAFETY: 两项 DWM 属性都接收 32 位整数，字体保留到所有控件销毁。
    let font = unsafe {
        for (attr, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, i32::from(is_dark)),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND),
        ] {
            DwmSetWindowAttribute(hwnd, attr as u32, (&value as *const i32).cast(), 4);
        }
        CreateFontW(
            -px(15),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            0,
            0,
            to_wide("Segoe UI").as_ptr(),
        )
    };
    if font.is_null() {
        // SAFETY: 尚未创建子控件，释放本线程创建的对话框。
        unsafe {
            DestroyWindow(hwnd);
        }
        return None;
    }
    let mut edit = null_mut();
    for (kind, text, id, style, x, y, width) in [
        ("STATIC", prompt, 0, 0, 18, 16, 392),
        (
            "EDIT",
            initial,
            100,
            WS_TABSTOP
                | WS_BORDER
                | ES_AUTOHSCROLL as u32
                | if recording.is_some() {
                    ES_READONLY as u32
                } else {
                    0
                },
            18,
            48,
            392,
        ),
        (
            "BUTTON",
            t("确定", "OK"),
            IDOK,
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            210,
            102,
            96,
        ),
        (
            "BUTTON",
            t("取消", "Cancel"),
            IDCANCEL,
            WS_TABSTOP,
            314,
            102,
            96,
        ),
    ] {
        // SAFETY: 子窗口归父窗口所有，文本在创建时复制。
        unsafe {
            let child = CreateWindowExW(
                0,
                to_wide(kind).as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                px(x),
                px(y),
                px(width),
                px(30),
                hwnd,
                id as _,
                instance,
                null(),
            );
            if child.is_null() {
                DestroyWindow(hwnd);
                DeleteObject(font);
                return None;
            }
            SendMessageW(child, WM_SETFONT, font as usize, 0);
            if id == 100 {
                edit = child;
            }
        }
    }
    // SAFETY: 只在本线程临时禁用原本可用的所有者。
    let restore = unsafe {
        let enabled = IsWindowEnabled(owner) != 0;
        if enabled {
            EnableWindow(owner, 0);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetFocus(edit);
        SendMessageW(edit, windows::Win32::UI::Controls::EM_SETSEL, 0, -1);
        enabled
    };
    let mut msg = MSG::default();
    let mut done = false;
    let mut answer = None;
    while !done {
        // SAFETY: 本线程消息存储在整个分派期间有效。
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            0 => {
                // SAFETY: 将嵌套循环取走的退出请求交还给外层消息泵。
                unsafe {
                    PostQuitMessage(msg.wParam as i32);
                }
                break;
            }
            -1 => break,
            _ => {}
        }
        if let Some((controller, keys)) = recording.as_mut() {
            // 本程序已注册的组合键由系统转换为热键消息，录制期间不执行。
            let hotkey = msg.hwnd == controller.0 && msg.message == WM_HOTKEY;
            let keydown = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                // SAFETY: 仅检查消息是否来自对话框或其子控件。
                && (msg.hwnd == hwnd || unsafe { IsChild(hwnd, msg.hwnd) } != 0);
            if hotkey || keydown {
                let (mods, vk) = if hotkey {
                    (msg.lParam as u32 & 15, (msg.lParam as u32) >> 16)
                } else {
                    (held_modifiers(), msg.wParam as u32)
                };
                if is_valid_hotkey(mods, vk) {
                    **keys = (mods, vk);
                    // SAFETY: 只读编辑框同步复制组合键名称。
                    unsafe {
                        SetWindowTextW(edit, to_wide(format_hotkey(mods, vk)).as_ptr());
                    }
                    continue;
                }
            }
        }
        // SAFETY: 本地消息泵仅为此窗口处理对话框导航，保留原生输入法和剪贴板消息。
        unsafe {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let result = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as i32;
            done = result != 0 || IsWindow(hwnd) == 0;
            if result == IDOK {
                let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
                let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
                answer = Some(String::from_utf16_lossy(&buf[..n as usize]));
            }
        }
    }
    // SAFETY: 先恢复所有者，最后释放控件借用的字体。
    unsafe {
        if restore {
            EnableWindow(owner, 1);
        }
        DestroyWindow(hwnd);
        DeleteObject(font);
    }
    answer
}
