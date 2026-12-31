use super::{
    dwm,
    theme::{self, FluentPalette},
    to_wide, with_com,
};
use crate::model::{
    config::ThemeMode,
    i18n::t,
    version::{format_hotkey, is_valid_hotkey},
};
use std::{
    cell::Cell,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows::Win32::{Foundation::HWND, System::Com::*, UI::Shell::*};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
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

pub fn prompt_text(
    owner: HWND,
    title: &str,
    prompt: &str,
    initial: &str,
    mode: ThemeMode,
) -> Option<String> {
    prompt_input(owner, title, prompt, initial, mode, None)
}

pub fn prompt_hotkey(
    owner: HWND,
    controller: HWND,
    title: &str,
    current_modifiers: u32,
    current_vk: u32,
    mode: ThemeMode,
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
        mode,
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

use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETSEL, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE,
};
use windows_sys::Win32::Foundation::HWND as RawWindow;

const FIELD: i32 = 100;
const LABEL: i32 = 101;
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
const WIDTH: i32 = 440;
const HEIGHT: i32 = 174;

struct Dialog {
    mode: ThemeMode,
    palette: Cell<FluentPalette>,
    dpi: Cell<i32>,
    font: Cell<HFONT>,
    hovered: Cell<RawWindow>,
    result: Cell<i32>,
}

fn color(p: FluentPalette, dark: u32, light: u32, contrast: u32) -> u32 {
    if p.high_contrast {
        return contrast;
    }
    let [b, g, r, _] = if p.is_dark { dark } else { light }.to_le_bytes();
    u32::from_le_bytes([r, g, b, 0])
}

fn background(p: FluentPalette) -> u32 {
    color(p, 0x202022, 0xf3f3f5, p.surface_tint.to_colorref_bgr())
}
fn ink(p: FluentPalette) -> u32 {
    color(p, 0xf2f2f5, 0x1a1a1a, p.text_primary.to_colorref_bgr())
}
fn card(p: FluentPalette) -> u32 {
    color(p, 0x2c2c31, 0xffffff, background(p))
}

// 使用系统拥有的 DC 画刷和空画笔，外层负责恢复 DC。
fn rounded(dc: HDC, r: RECT, diameter: i32, fill: u32) {
    // SAFETY: 调用方持有绘制期间有效的 DC，库存对象无需释放。
    unsafe {
        SelectObject(dc, GetStockObject(NULL_PEN));
        SelectObject(dc, GetStockObject(DC_BRUSH));
        SetDCBrushColor(dc, fill);
        RoundRect(
            dc,
            r.left,
            r.top,
            r.right + 1,
            r.bottom + 1,
            diameter,
            diameter,
        );
    }
}

impl Dialog {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi.get() + 48) / 96
    }

    fn layout(&self, hwnd: RawWindow, dpi: i32) {
        self.dpi.set(dpi);
        let px = |n| self.px(n);
        // SAFETY: 子控件由本窗口拥有。所有控件换用新字体后才能删除旧字体。
        unsafe {
            let font = CreateFontW(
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
                CLEARTYPE_QUALITY as _,
                0,
                to_wide("Segoe UI Variable Text").as_ptr(),
            );
            for (id, x, y, w, h) in [
                (LABEL, 24, 20, 392, 26),
                (FIELD, 36, 57, 368, 22),
                (IDOK, 208, 114, 100, 36),
                (IDCANCEL, 316, 114, 100, 36),
            ] {
                let child = GetDlgItem(hwnd, id);
                if !font.is_null() {
                    SendMessageW(child, WM_SETFONT, font as usize, 0);
                }
                MoveWindow(child, px(x), px(y), px(w), px(h), 0);
            }
            if !font.is_null() {
                let old = self.font.replace(font);
                if !old.is_null() {
                    DeleteObject(old);
                }
            }
            RedrawWindow(
                hwnd,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE,
            );
        }
    }

    fn paint(&self, hwnd: RawWindow) {
        let p = self.palette.get();
        let px = |n| self.px(n);
        let mut field = RECT {
            left: px(24),
            top: px(48),
            right: px(416),
            bottom: px(88),
        };
        // SAFETY: BeginPaint 与 EndPaint 配对，绘图只使用当前窗口的客户区。
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let saved = SaveDC(dc);
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(dc, background(p));
            FillRect(dc, &ps.rcPaint, brush);
            rounded(dc, field, px(12), color(p, 0x45454b, 0xd4d4d8, ink(p)));
            InflateRect(&mut field, -px(1), -px(1));
            rounded(dc, field, px(10), card(p));
            let bottom = px(88);
            let bar = RECT {
                left: px(29),
                right: px(411),
                top: bottom - px(2),
                bottom,
            };
            SetDCBrushColor(dc, p.accent.to_colorref_bgr());
            FillRect(dc, &bar, brush);
            RestoreDC(dc, saved);
            EndPaint(hwnd, &ps);
        }
    }

    fn button(&self, item: &DRAWITEMSTRUCT) {
        let p = self.palette.get();
        let primary = item.CtlID == IDOK as u32;
        let hover = self.hovered.get() == item.hwndItem.0;
        let pressed = (item.itemState.0 & ODS_SELECTED.0) != 0;
        let focused = (item.itemState.0 & ODS_FOCUS.0) != 0;
        let accent = p.accent.to_colorref_bgr();
        let highlighted = primary || (p.high_contrast && (hover || pressed));
        let fill = if highlighted {
            if p.high_contrast {
                accent
            } else {
                let shift = if pressed {
                    -20
                } else if hover {
                    12
                } else {
                    0
                };
                let [r, g, b, _] = accent.to_le_bytes();
                let adjust = |v: u8| v.saturating_add_signed(shift);
                u32::from_le_bytes([adjust(r), adjust(g), adjust(b), 0])
            }
        } else if pressed {
            color(p, 0x29292e, 0xe0e0e5, background(p))
        } else if hover {
            color(p, 0x3c3c42, 0xeaeaef, background(p))
        } else {
            color(p, 0x323237, 0xffffff, background(p))
        };
        let text = if highlighted {
            color(p, 0xffffff, 0xffffff, p.highlight_text.to_colorref_bgr())
        } else {
            ink(p)
        };
        let dc = item.hDC.0;
        let r = item.rcItem;
        let mut rect = RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        };
        let px = |n| self.px(n);
        // SAFETY: WM_DRAWITEM 临时借出按钮 DC，返回前恢复其字体、颜色和绘图对象。
        unsafe {
            let saved = SaveDC(dc);
            SetDCBrushColor(dc, background(p));
            FillRect(dc, &rect, GetStockObject(DC_BRUSH));
            if focused {
                rounded(dc, rect, px(16), ink(p));
                InflateRect(&mut rect, -px(2), -px(2));
                rounded(dc, rect, px(12), background(p));
            }
            InflateRect(
                &mut rect,
                -px(if focused { 1 } else { 3 }),
                -px(if focused { 1 } else { 3 }),
            );
            if !primary {
                rounded(dc, rect, px(12), color(p, 0x4a4a52, 0xd0d0d6, ink(p)));
                InflateRect(&mut rect, -px(1), -px(1));
            }
            rounded(dc, rect, px(if primary { 12 } else { 10 }), fill);
            SelectObject(dc, self.font.get());
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, text);
            let mut label = [0u16; 64];
            let len = GetWindowTextW(item.hwndItem.0, label.as_mut_ptr(), label.len() as i32);
            DrawTextW(
                dc,
                label.as_ptr(),
                len,
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            RestoreDC(dc, saved);
        }
    }
}
unsafe extern "system" fn proc(hwnd: RawWindow, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: 消息循环在栈上持有 Dialog，窗口销毁前只通过共享引用和 Cell 访问。
    let Some(dialog) =
        (unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Dialog).as_ref() })
    else {
        // SAFETY: 初始化前转交原始消息。
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    };
    let p = dialog.palette.get();
    let id = (w & 0xffff) as i32;
    match msg {
        WM_CLOSE => dialog.result.set(IDCANCEL),
        WM_COMMAND if matches!(id, IDOK | IDCANCEL) => dialog.result.set(id),
        WM_ERASEBKGND => return 1,
        WM_PAINT => dialog.paint(hwnd),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            // SAFETY: 系统同步传入子控件及其 DC，只读 EDIT 也会发送 WM_CTLCOLORSTATIC。
            unsafe {
                let dc = w as HDC;
                let field = GetDlgCtrlID(l as RawWindow) == FIELD;
                let bg = if field { card(p) } else { background(p) };
                SetTextColor(
                    dc,
                    if field {
                        color(p, 0xffffff, 0x1a1a1a, ink(p))
                    } else {
                        ink(p)
                    },
                );
                SetBkColor(dc, bg);
                SetBkMode(dc, if field { OPAQUE } else { TRANSPARENT } as _);
                SetDCBrushColor(dc, bg);
                return GetStockObject(DC_BRUSH) as LRESULT;
            }
        }
        WM_DRAWITEM if matches!(id, IDOK | IDCANCEL) => {
            // SAFETY: 自绘按钮在本次同步消息期间提供有效的 DRAWITEMSTRUCT。
            if let Some(item) = unsafe { (l as *const DRAWITEMSTRUCT).as_ref() } {
                dialog.button(item);
                return 1;
            }
        }
        WM_DPICHANGED => {
            // SAFETY: 系统在消息期间提供建议矩形，复制后再调整本窗口。
            if let Some(r) = unsafe { (l as *const RECT).as_ref().copied() } {
                // SAFETY: 不改变窗口层级和激活状态。
                unsafe {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                dialog.layout(hwnd, id);
            }
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            let next = theme::resolve_palette(dialog.mode, 1.);
            if dialog.palette.replace(next) != next {
                dwm::apply_window_theme(HWND(hwnd), next.is_dark);
                // SAFETY: 让当前窗口及所有子控件重绘新配色。
                unsafe {
                    RedrawWindow(
                        hwnd,
                        null(),
                        null_mut(),
                        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE,
                    );
                }
            }
        }
        WM_NCDESTROY => {
            dialog.result.set(IDCANCEL);
            // SAFETY: 解除栈上状态的关联后交给默认过程完成销毁。
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                return DefWindowProcW(hwnd, msg, w, l);
            }
        }
        // SAFETY: 其它消息原样转发。
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    0
}

fn prompt_input(
    owner: HWND,
    title: &str,
    prompt: &str,
    initial: &str,
    mode: ThemeMode,
    mut recording: Option<(HWND, &mut (u32, u32))>,
) -> Option<String> {
    let owner = owner.0;
    let class = to_wide("LiteFences.Input");
    let palette = theme::resolve_palette(mode, 1.);
    // SAFETY: 所有者由当前 UI 线程持有，无有效 DPI 时使用系统值。
    let dpi = unsafe {
        let dpi = GetDpiForWindow(owner);
        if dpi == 0 { GetDpiForSystem() } else { dpi }
    };
    let dialog = Dialog {
        mode,
        palette: Cell::new(palette),
        dpi: Cell::new(dpi as i32),
        font: Cell::new(null_mut()),
        hovered: Cell::new(null_mut()),
        result: Cell::new(0),
    };
    // SAFETY: 类名和标题在创建期间有效，窗口过程与模块同寿命。
    let (hwnd, instance) = unsafe {
        let instance = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        let mut bounds = RECT {
            right: dialog.px(WIDTH),
            bottom: dialog.px(HEIGHT),
            ..Default::default()
        };
        AdjustWindowRectExForDpi(&mut bounds, STYLE, 0, WS_EX_DLGMODALFRAME, dpi);
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTOPRIMARY),
            &mut info,
        );
        let r = info.rcWork;
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            class.as_ptr(),
            to_wide(title).as_ptr(),
            STYLE,
            r.left + (r.right - r.left - width) / 2,
            r.top + (r.bottom - r.top - height) / 2,
            width,
            height,
            owner,
            null_mut(),
            instance,
            null(),
        );
        (hwnd, instance)
    };
    if hwnd.is_null() {
        return None;
    }
    dwm::apply_window_theme(HWND(hwnd), palette.is_dark);
    let field_style = ES_AUTOHSCROLL as u32
        | if recording.is_some() {
            (ES_READONLY | ES_CENTER) as u32
        } else {
            0
        };
    let button = WS_TABSTOP | BS_OWNERDRAW as u32;
    for (kind, text, id, style) in [
        ("STATIC", prompt, LABEL, 0x0080), // SS_NOPREFIX
        ("EDIT", initial, FIELD, WS_TABSTOP | field_style),
        ("BUTTON", t("确定", "OK"), IDOK, button),
        ("BUTTON", t("取消", "Cancel"), IDCANCEL, button),
    ] {
        // SAFETY: 子窗口归父窗口所有，文本在创建时复制，稍后统一布局。
        unsafe {
            let child = CreateWindowExW(
                0,
                to_wide(kind).as_ptr(),
                to_wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                hwnd,
                id as _,
                instance,
                null(),
            );
            if child.is_null() {
                DestroyWindow(hwnd);
                return None;
            }
        }
    }
    // SAFETY: dialog 在 DestroyWindow 返回前保持原位，子窗口均已成功创建。
    let (edit, ok, cancel) = unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw const dialog) as isize);
        (
            GetDlgItem(hwnd, FIELD),
            GetDlgItem(hwnd, IDOK),
            GetDlgItem(hwnd, IDCANCEL),
        )
    };
    dialog.layout(hwnd, dpi as i32);
    // SAFETY: 只在本线程临时禁用原本可用的所有者。
    let restore = unsafe {
        let enabled = IsWindowEnabled(owner) != 0;
        if enabled {
            EnableWindow(owner, 0);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetFocus(edit);
        if recording.is_none() {
            SendMessageW(edit, EM_SETSEL, 0, -1);
        }
        enabled
    };
    let mut msg = MSG::default();
    while dialog.result.get() == 0 {
        // SAFETY: 先窥视队列，将 WM_QUIT 留给外层循环。同步消息也可能关闭窗口。
        unsafe {
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE) == 0 {
                if dialog.result.get() != 0 || WaitMessage() == 0 {
                    break;
                }
                continue;
            }
            if msg.message == WM_QUIT || dialog.result.get() != 0 {
                break;
            }
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                continue;
            }
        }
        let target = msg.hwnd;
        let is_button = target == ok || target == cancel;
        if is_button && matches!(msg.message, WM_MOUSEMOVE | WM_MOUSELEAVE) {
            let hover = if msg.message == WM_MOUSEMOVE {
                target
            } else {
                null_mut()
            };
            if dialog.hovered.get() != hover && (!hover.is_null() || dialog.hovered.get() == target)
            {
                // SAFETY: 只跟踪本窗口两个按钮，切换时同步刷新旧按钮和新按钮。
                unsafe {
                    let old = dialog.hovered.replace(hover);
                    if !old.is_null() {
                        InvalidateRect(old, null(), 0);
                    }
                    if !hover.is_null() {
                        TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hover,
                            dwHoverTime: 0,
                        });
                        InvalidateRect(hover, null(), 0);
                    }
                }
            }
        }
        let local = is_button || target == edit || target == hwnd;
        if local && msg.message == WM_KEYDOWN && held_modifiers() & !4 == 0 {
            match msg.wParam as u16 {
                VK_TAB => {
                    // SAFETY: 仅在当前对话框的 WS_TABSTOP 子控件之间移动焦点。
                    unsafe {
                        SetFocus(GetNextDlgTabItem(
                            hwnd,
                            GetFocus(),
                            (held_modifiers() == 4) as i32,
                        ));
                    }
                    continue;
                }
                VK_RETURN | VK_ESCAPE => {
                    dialog
                        .result
                        .set(if msg.wParam == VK_ESCAPE as usize || target == cancel {
                            IDCANCEL
                        } else {
                            IDOK
                        });
                    break;
                }
                _ => {}
            }
        }
        if let Some((controller, keys)) = recording.as_mut() {
            let hotkey = target == controller.0 && msg.message == WM_HOTKEY;
            if hotkey || (local && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)) {
                let (mods, vk) = if hotkey {
                    (msg.lParam as u32 & 15, msg.lParam as u32 >> 16)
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
        // SAFETY: 保留原生输入法、剪贴板、空格按键和其它窗口的消息。
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // SAFETY: 在销毁控件前读取文本，恢复所有者后销毁窗口，最后释放字体。
    unsafe {
        let answer = (dialog.result.get() == IDOK).then(|| {
            let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
            let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
            buf.truncate(n as usize);
            String::from_utf16_lossy(&buf)
        });
        if restore {
            EnableWindow(owner, 1);
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        if !dialog.font.get().is_null() {
            DeleteObject(dialog.font.get());
        }
        answer
    }
}
