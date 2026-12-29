//! 后台同步请求。结果归通道所有，窗口消息只负责唤醒控制器。
use super::to_wide;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver},
};
use windows_sys::Win32::{
    Foundation::HWND,
    Networking::WinHttp::*,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const WM_APP_UPDATE_RESULT: u32 = WM_APP + 6;

#[derive(serde::Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub html_url: String,
}

pub(crate) struct CheckResult {
    pub silent: bool,
    pub release: Option<Release>,
}

pub(crate) struct PendingCheck {
    rx: Receiver<CheckResult>,
    manual: bool,
}

impl PendingCheck {
    // 手动检查复用进行中的启动请求，即使结果已在队列中也要反馈。
    pub fn request_feedback(&mut self) {
        self.manual = true;
    }

    pub fn result(&self) -> Option<CheckResult> {
        let mut result = self.rx.try_recv().ok()?;
        result.silent &= !self.manual;
        Some(result)
    }
}

pub(crate) fn check(hwnd: HWND, silent: bool) -> PendingCheck {
    let (tx, rx) = mpsc::channel();
    let target = hwnd as usize;
    let send = tx.clone();
    if std::thread::Builder::new()
        .spawn(move || {
            if send
                .send(CheckResult {
                    silent,
                    release: fetch(),
                })
                .is_ok()
            {
                // SAFETY: 仅传递通知，不跨线程借用内存。
                unsafe {
                    PostMessageW(target as HWND, WM_APP_UPDATE_RESULT, 0, 0);
                }
            }
        })
        .is_err()
    {
        let _ = tx.send(CheckResult {
            silent,
            release: None,
        });
        // SAFETY: 线程创建失败时也走相同的通知路径。
        unsafe {
            PostMessageW(hwnd, WM_APP_UPDATE_RESULT, 0, 0);
        }
    }
    PendingCheck { rx, manual: false }
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then(|| Self(raw))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: 非空句柄唯一持有，按请求、连接、会话的顺序释放。
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn fetch() -> Option<Release> {
    let agent = to_wide(concat!("LiteFences/", env!("CARGO_PKG_VERSION")));
    // SAFETY: 同步会话，代理参数使用系统默认值。
    let session = Handle::new(unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })?;
    // SAFETY: 会话在连接和请求存续期间有效，地址和路径在调用时复制。
    let connection = unsafe {
        if WinHttpSetTimeouts(session.0, 5000, 5000, 10000, 10000) == 0 {
            return None;
        }
        Handle::new(WinHttpConnect(
            session.0,
            to_wide("api.github.com").as_ptr(),
            443,
            0,
        ))?
    };
    // SAFETY: 空动词表示 GET，使用 HTTPS 默认校验。
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            null(),
            to_wide("/repos/Ltsunahi/LiteFences/releases/latest").as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;
    let mut status = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: 请求无正文，数字状态码写入等长的 u32 缓冲区。
    unsafe {
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
            || WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut size,
                null_mut(),
            ) == 0
            || status != 200
        {
            return None;
        }
    }
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let mut n = 0;
        // SAFETY: 同步读取最多写入 buf.len() 字节。
        if unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
            == 0
        {
            return None;
        }
        if n == 0 {
            break;
        }
        if bytes.len() + n as usize > 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&buf[..n as usize]);
    }
    let release: Release = serde_json::from_slice(&bytes).ok()?;
    crate::model::version::parse_semver(&release.tag_name)?;
    Some(release)
}
