use super::{theme, to_wide};
use crate::model::{config::*, layout::Density};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Registry::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub const CALLBACK: u32 = WM_APP + 3;
pub fn update(hwnd: HWND, hidden: bool) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as _,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK,
        ..Default::default()
    };
    let tip = to_wide(if hidden {
        "LiteFences（已隐藏）"
    } else {
        "LiteFences"
    });
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: LoadIconW 返回共享图标，通知结构在调用期间有效。
    unsafe {
        data.hIcon = LoadIconW(GetModuleHandleW(null()), 1usize as _);
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        Shell_NotifyIconW(NIM_MODIFY, &data) != 0 || Shell_NotifyIconW(NIM_ADD, &data) != 0
    }
}
pub fn remove(hwnd: HWND) {
    let data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as _,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    // SAFETY: 仅按窗口和编号删除本程序的图标。
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data);
    }
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "LiteFencesDesktop";
pub fn is_autostart_enabled() -> bool {
    // SAFETY: 仅查询字符串值是否存在，不读取数据。
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            to_wide(RUN).as_ptr(),
            to_wide(NAME).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == ERROR_SUCCESS
    }
}
pub fn set_autostart(enabled: bool) -> bool {
    let key = to_wide(RUN);
    let name = to_wide(NAME);
    if !enabled {
        // SAFETY: 仅删除本程序的命名值。
        return unsafe {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) == ERROR_SUCCESS
        };
    }
    let Ok(path) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::ffi::OsString::from("\"");
    command.push(path);
    command.push("\"");
    let bytes = to_wide(command);
    // SAFETY: 字节数包含 UTF-16 结尾零，写入期间缓冲区存活。
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            bytes.as_ptr().cast(),
            (bytes.len() * 2) as _,
        ) == ERROR_SUCCESS
    }
}

pub const TOGGLE: usize = 1;
pub const NEW: usize = 2;
pub const REFRESH: usize = 3;
pub const ICONS: usize = 4;
pub const START: usize = 5;
pub const EXPORT: usize = 46;
pub const IMPORT: usize = 47;
pub const CONFIG: usize = 6;
pub const QUIT: usize = 7;
pub const PORTAL: usize = 40;
pub const ARRANGE: usize = 41;
pub const UNDO: usize = 42;
pub const SEARCH: usize = 44;
pub const HOVER: usize = 45;
pub const REDO: usize = 43;
pub const MATERIALS: [BackdropStyle; 3] = [
    BackdropStyle::Acrylic,
    BackdropStyle::Mica,
    BackdropStyle::MicaAlt,
];
pub const THEMES: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];
pub const SIZES: [&str; 3] = ["compact", "normal", "large"];

fn item(menu: HMENU, id: usize, label: &str, checked: bool) {
    // SAFETY: 菜单复制字符串，临时缓冲区活到调用结束。
    unsafe {
        AppendMenuW(
            menu,
            if checked { MF_CHECKED } else { MF_STRING },
            id,
            to_wide(label).as_ptr(),
        );
    }
}
fn submenu(parent: HMENU, label: &str, base: usize, labels: [&str; 3], selected: usize) {
    // SAFETY: 成功挂接后由父菜单统一销毁。
    unsafe {
        let sub = CreatePopupMenu();
        if sub.is_null() {
            return;
        }
        if AppendMenuW(parent, MF_POPUP, sub as usize, to_wide(label).as_ptr()) == 0 {
            DestroyMenu(sub);
            return;
        }
        for (i, name) in labels.into_iter().enumerate() {
            item(sub, base + i, name, i == selected);
        }
    }
}
pub(crate) fn menu(
    hwnd: HWND,
    s: &SettingsSection,
    hidden: bool,
    icons: bool,
    undo: bool,
    redo: bool,
) -> usize {
    theme::enable_native_dark_menus(theme::resolve_palette(s.theme_mode, s.fence_opacity).is_dark);
    // SAFETY: 在控制器线程创建菜单，返回命令后释放整棵菜单。
    unsafe {
        let m = CreatePopupMenu();
        if m.is_null() {
            return 0;
        }
        item(
            m,
            TOGGLE,
            if hidden {
                "显示全部分组"
            } else {
                "隐藏全部分组"
            },
            false,
        );
        item(m, SEARCH, "快速搜索…\tCtrl+Alt+F", false);
        item(m, HOVER, "悬停展开", s.hover_unroll);
        item(m, NEW, "新建分组", false);
        item(m, PORTAL, "添加文件夹入口…", false);
        item(m, ARRANGE, "自动排列分组", false);
        for (id, label, enabled) in [(UNDO, "撤销\tCtrl+Z", undo), (REDO, "重做\tCtrl+Y", redo)]
        {
            AppendMenuW(
                m,
                if enabled { MF_STRING } else { MF_GRAYED },
                id,
                to_wide(label).as_ptr(),
            );
        }
        item(m, REFRESH, "刷新桌面", false);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        submenu(
            m,
            "背景材质",
            10,
            ["Acrylic", "Mica", "Mica Alt"],
            s.backdrop as usize,
        );
        submenu(
            m,
            "主题模式",
            20,
            ["跟随系统", "浅色", "深色"],
            s.theme_mode as usize,
        );
        submenu(
            m,
            "图标大小",
            30,
            ["紧凑", "标准", "偏大"],
            Density::from_str_lossy(&s.density) as usize,
        );
        item(m, ICONS, "隐藏原生桌面图标", icons);
        item(m, START, "开机启动", is_autostart_enabled());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, EXPORT, "导出配置…", false);
        item(m, IMPORT, "导入配置…", false);
        item(m, CONFIG, "打开配置文件夹", false);
        item(m, QUIT, "退出", false);
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            p.x,
            p.y,
            hwnd,
            null(),
        );
        DestroyMenu(m);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        cmd as usize
    }
}

// MSI 升级保留 Run 值，只迁移同目录、未带额外参数的旧版路径。
pub(crate) fn migrate_autostart() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old = exe.with_file_name("LiteFencesDesktop.exe");
    let mut data = vec![0u16; to_wide(&old).len() + 2];
    let mut size = (data.len() * 2) as u32;
    // SAFETY: 输出缓冲区按字节注明容量，调用完成后再解析字符串。
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            to_wide(RUN).as_ptr(),
            to_wide(NAME).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result == ERROR_SUCCESS
        && super::from_wide(&data)
            .trim_matches('"')
            .eq_ignore_ascii_case(&old.to_string_lossy())
        && !set_autostart(true)
    {
        crate::app::log("旧版开机启动路径更新失败");
    }
}
