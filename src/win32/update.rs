//! 后台同步请求。结果归通道所有，窗口消息只负责唤醒控制器。
use super::to_wide;
use crate::model::version::{Release, installer_filename, safe_upgrade_path};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver},
};
use windows_sys::Win32::{
    Foundation::HWND,
    Networking::WinHttp::*,
    System::{SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const WM_APP_UPDATE_RESULT: u32 = WM_APP + 6;

pub const WM_APP_UPDATE_DOWNLOADED: u32 = WM_APP + 9;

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
    fn new(raw: *mut c_void) -> io::Result<Self> {
        (!raw.is_null())
            .then(|| Self(raw))
            .ok_or_else(io::Error::last_os_error)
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
    let mut bytes = Vec::new();
    get_https(
        "https://api.github.com/repos/Ltsunahi/LiteFences/releases/latest",
        &mut bytes,
        1024 * 1024,
    )
    .ok()?;
    let release: Release = serde_json::from_slice(&bytes).ok()?;
    crate::model::version::parse_semver(&release.tag_name)?;
    Some(release)
}

fn get_https(url: &str, output: &mut impl Write, limit: usize) -> io::Result<()> {
    if url.len() > 32768 || url.chars().any(char::is_control) {
        return Err(io::Error::other("无效的下载地址"));
    }
    let url = to_wide(url);
    let mut host = [0u16; 256];
    let mut path = vec![0u16; url.len()];
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: host.as_mut_ptr(),
        dwHostNameLength: host.len() as u32,
        lpszUrlPath: path.as_mut_ptr(),
        dwUrlPathLength: path.len() as u32,
        ..Default::default()
    };
    // SAFETY: URL 以零结尾，两个输出缓冲区在调用期间有效，容量以宽字符计。
    if unsafe { WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) } == 0
        || parts.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS
        || parts.dwHostNameLength == 0
    {
        return Err(io::Error::other("需要有效的 HTTPS 地址"));
    }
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
            return Err(io::Error::last_os_error());
        }
        Handle::new(WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0))?
    };
    // SAFETY: 空动词表示 GET，使用 HTTPS 默认校验。
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(
            connection.0,
            null(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;
    let policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
    // SAFETY: 选项值按 DWORD 传入，仅在同步调用期间读取。
    if unsafe {
        WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&raw const policy).cast(),
            size_of::<u32>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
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
        {
            return Err(io::Error::last_os_error());
        }
    }
    if status != 200 {
        return Err(io::Error::other(format!("HTTP {status}")));
    }
    // GitHub 会重定向到独立的资源域名，拒绝最终落到明文连接的响应。
    let mut final_url = vec![0u16; 32768];
    let mut capacity = (final_url.len() * size_of::<u16>()) as u32;
    // SAFETY: URL 输出缓冲区可写，容量以字节计。
    if unsafe {
        WinHttpQueryOption(
            request.0,
            WINHTTP_OPTION_URL,
            final_url.as_mut_ptr().cast(),
            &mut capacity,
        )
    } == 0
        || !final_url.starts_with(&"https://".encode_utf16().collect::<Vec<_>>())
    {
        return Err(io::Error::other("重定向地址不是 HTTPS"));
    }
    // 分块传输可省略 Content-Length；已声明长度时不能把中途断开的响应当作完整安装包。
    let mut length = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: 数字响应头写入等长的 DWORD，空索引读取第一个值。
    let has_length = unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut length).cast(),
            &mut size,
            null_mut(),
        ) != 0
    };
    if has_length && length as usize > limit {
        return Err(io::Error::other("响应超过大小限制"));
    }
    let mut total = 0;
    let mut buf = [0u8; 8192];
    loop {
        let mut n = 0;
        // SAFETY: 同步读取最多写入 buf.len() 字节。
        if unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        if n == 0 {
            break;
        }
        total += n as usize;
        if total > limit {
            return Err(io::Error::other("响应超过大小限制"));
        }
        output.write_all(
            buf.get(..n as usize)
                .ok_or_else(|| io::Error::other("读取长度异常"))?,
        )?;
    }
    if total == 0 || (has_length && total != length as usize) {
        return Err(io::Error::other("响应为空或不完整"));
    }
    Ok(())
}

type DownloadResult = Result<PathBuf, String>;
pub(crate) type PendingDownload = Receiver<DownloadResult>;

pub(crate) fn download_installer(hwnd: HWND, url: String, version: String) -> PendingDownload {
    let (tx, rx) = mpsc::channel();
    let target = hwnd as usize;
    let notify = move |result| {
        if tx.send(result).is_ok() {
            // SAFETY: 消息仅唤醒控制器，下载结果由通道持有。
            unsafe {
                PostMessageW(target as HWND, WM_APP_UPDATE_DOWNLOADED, 0, 0);
            }
        }
    };
    let worker = notify.clone();
    if let Err(e) = std::thread::Builder::new().spawn(move || {
        worker(save_installer(&url, &version).map_err(|e| e.to_string()));
    }) {
        notify(Err(e.to_string()));
    }
    rx
}

fn save_installer(url: &str, version: &str) -> io::Result<PathBuf> {
    let name = installer_filename(version).ok_or_else(|| io::Error::other("无效的版本号"))?;
    let path = std::env::temp_dir().join(name);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp)?;
    let result = (|| {
        get_https(url, &mut file, 50 * 1024 * 1024)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.map(|()| path)
}

pub(crate) fn launch_msi_upgrade(msi_path: &Path, current_exe: &Path) -> io::Result<()> {
    let mut buf = [0u16; 512];
    // SAFETY: 提供可写的系统目录缓冲区，长度以宽字符计。
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(io::Error::other("无法定位系统目录"));
    }
    let system = PathBuf::from(String::from_utf16_lossy(buf.get(..len).unwrap_or_default()));
    for path in [msi_path, current_exe, &system] {
        if !path.is_absolute() || !path.to_str().is_some_and(safe_upgrade_path) {
            return Err(io::Error::other("升级路径含不安全字符"));
        }
    }
    let folder = current_exe
        .parent()
        .ok_or_else(|| io::Error::other("无法定位安装目录"))?;
    // 禁用 AutoRun 和延迟展开；仅通过环境传递带引号的路径。等待旧实例恢复图标并退出。
    Command::new(system.join("cmd.exe"))
        .creation_flags(CREATE_NO_WINDOW)
        .env("LF_SYS", system)
        .env("LF_MSI", msi_path)
        .env("LF_DIR", folder)
        .env("LF_EXE", current_exe)
        .raw_arg(r#"/D /V:OFF /S /C ""%LF_SYS%\ping.exe" -n 2 127.0.0.1 >nul & start "" /wait "%LF_SYS%\msiexec.exe" /i "%LF_MSI%" INSTALLFOLDER="%LF_DIR%" /passive /norestart && start "" "%LF_EXE%""#)
        .spawn()?;
    Ok(())
}
