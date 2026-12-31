use super::State;
use crate::{
    model::i18n,
    win32::{dwm, to_wide},
};
use std::cell::{Cell, RefCell};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::{
            Controls::{self as controls, TTTOOLINFOW},
            WindowsAndMessaging::*,
        },
    },
    core::{Result, w},
};

// 提示窗口由 Win32 随所属分组一起销毁。只转发可显示提示的鼠标消息。
pub(super) struct TileTooltip {
    hwnd: HWND,
    owner: HWND,
    tile: Cell<Option<usize>>,
}
impl TileTooltip {
    pub(super) fn new(owner: HWND) -> Result<Self> {
        let init = controls::INITCOMMONCONTROLSEX {
            dwSize: size_of::<controls::INITCOMMONCONTROLSEX>() as u32,
            dwICC: controls::ICC_WIN95_CLASSES,
        };
        // SAFETY: 初始化结构有效，所属窗口在当前线程创建且仍然存活。
        let hwnd = unsafe {
            controls::InitCommonControlsEx(&init).ok()?;
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                controls::TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(controls::TTS_NOPREFIX | controls::TTS_ALWAYSTIP),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )?
        };
        let tip = Self {
            hwnd,
            owner,
            tile: Cell::new(None),
        };
        tip.send(controls::TTM_SETMAXTIPWIDTH, 360);
        tip.text(controls::TTM_ADDTOOLW, "");
        Ok(tip)
    }
    fn send(&self, msg: u32, param: isize) {
        // SAFETY: 同线程同步发送，调用处提供的结构在调用期间有效。
        unsafe {
            SendMessageW(self.hwnd, msg, None, Some(LPARAM(param)));
        }
    }
    fn text(&self, msg: u32, text: &str) {
        let mut wide = to_wide(text);
        let info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.owner,
            uId: self.owner.0 as usize,
            uFlags: controls::TTF_IDISHWND,
            lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
            ..Default::default()
        };
        self.send(msg, &raw const info as isize);
    }
    pub(super) fn hide(&self) {
        if self.tile.take().is_some() {
            self.send(controls::TTM_POP, 0);
            self.text(controls::TTM_UPDATETIPTEXTW, "");
        }
    }
    pub(super) fn mouse_move(&self, state: &RefCell<State>, w: WPARAM, l: LPARAM) {
        let s = state.borrow();
        let Some((i, item)) = s
            .hovered_tile
            .filter(|_| {
                !s.menu_active
                    && !s.highlighted
                    && !s.drop_active
                    && !s.resizing
                    && s.press.is_none()
                    && s.drag.is_none()
                    && s.marquee.is_none()
            })
            .and_then(|i| s.spec.items.get(i).map(|item| (i, item)))
        else {
            drop(s);
            self.hide();
            return;
        };
        let text = (self.tile.get() != Some(i)).then(|| {
            i18n::format_tile_tooltip(&item.label, &item.path.to_string_lossy(), item.is_offline)
        });
        drop(s);
        if let Some(text) = text {
            self.tile.set(Some(i));
            self.text(controls::TTM_UPDATETIPTEXTW, &text);
        }
        let event = MSG {
            hwnd: self.owner,
            message: WM_MOUSEMOVE,
            wParam: w,
            lParam: l,
            ..Default::default()
        };
        self.send(controls::TTM_RELAYEVENT, &raw const event as isize);
    }
    pub(super) fn apply_theme(&self, dark: bool) {
        self.hide();
        // SAFETY: 提示窗口属于当前线程，主题名为静态宽字符串。
        unsafe {
            let _ = controls::SetWindowTheme(
                self.hwnd,
                if dark {
                    w!("DarkMode_Explorer")
                } else {
                    w!("Explorer")
                },
                None,
            );
        }
        dwm::apply_window_theme(self.hwnd, dark);
    }
}
