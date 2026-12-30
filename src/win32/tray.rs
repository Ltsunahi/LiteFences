use super::{theme, to_wide};
use crate::model::i18n::{self, t};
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
        t("LiteFences（已隐藏）", "LiteFences (hidden)")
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

pub const CHECK_ON_STARTUP: usize = 76;
pub const REBUILD_ICON_CACHE: usize = 84;
pub const RESET_FENCE_OVERRIDES: usize = 85;
pub const APPLY_GROUP_RULES: usize = 83;
pub const CLEAR_HISTORY: usize = 77;
pub const FOLD_ALL: usize = 74;
pub const EXPAND_ALL: usize = 75;
pub const LOCK_LAYOUT: usize = 72;
pub const IGNORE_FULLSCREEN: usize = 73;
pub const CLEAR_SNAPSHOTS: usize = 82;
pub const SAVE_LAYOUT: usize = 70;
pub const RESTORE_ALL: usize = 71;
pub const SNAPSHOT_BASE: usize = 100;
pub const HIDDEN_BASE: usize = 200;
const HIDDEN_LIMIT: usize = 15;
pub const TOGGLE: usize = 1;
pub const NEW: usize = 2;
pub const REFRESH: usize = 3;
pub const ICONS: usize = 4;
pub const START: usize = 5;
pub const EXPORT: usize = 46;
pub const IMPORT: usize = 47;
pub const DOUBLE_CLICK_HIDE: usize = 79;
pub const SNAP_TO_EDGES: usize = 80;
pub const SEARCH_HOTKEY: usize = 78;
pub const HOTKEY: usize = 48;
pub const CHECK_UPDATE: usize = 49;
pub const CONFIG: usize = 6;
pub const QUIT: usize = 7;
pub const PORTAL: usize = 40;
pub const ARRANGE: usize = 41;
pub const UNDO: usize = 42;
pub const SEARCH: usize = 44;
pub const AUTO_HIDE_TITLES: usize = 81;
pub const HOVER: usize = 45;
pub const REDO: usize = 43;
pub const MATERIALS: [BackdropStyle; 3] = [
    BackdropStyle::Acrylic,
    BackdropStyle::Mica,
    BackdropStyle::MicaAlt,
];
pub const THEMES: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];
pub const OPACITIES: [f32; 4] = [0.55, 0.75, 0.85, 0.95];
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
fn submenu<const N: usize>(
    parent: HMENU,
    label: &str,
    base: usize,
    labels: [&str; N],
    selected: usize,
) {
    if let Some(sub) = popup(parent, label, true) {
        for (i, name) in labels.into_iter().enumerate() {
            item(sub, base + i, name, i == selected);
        }
    }
}

fn popup(parent: HMENU, label: &str, enabled: bool) -> Option<HMENU> {
    let flags = MF_POPUP | if enabled { 0 } else { MF_GRAYED };
    // SAFETY: 成功挂接后由父菜单统一销毁，失败时释放未挂接菜单。
    unsafe {
        let sub = CreatePopupMenu();
        if sub.is_null() {
            return None;
        }
        if AppendMenuW(parent, flags, sub as usize, to_wide(label).as_ptr()) == 0 {
            DestroyMenu(sub);
            return None;
        }
        Some(sub)
    }
}

pub(crate) fn menu(
    hwnd: HWND,
    config: &Config,
    snapshots: &[crate::model::snapshots::LayoutSnapshot],
    hidden: bool,
    icons: bool,
    (undo, redo): (bool, bool),
    active: &super::hooks::ActiveHotkeys,
) -> usize {
    let fallback = crate::model::groups::fallback_index(config);
    let has_rules = config
        .groups
        .iter()
        .enumerate()
        .any(|(i, g)| Some(i) != fallback && !g.rules.is_empty());
    let s = &config.settings;
    theme::enable_native_dark_menus(theme::resolve_palette(s.theme_mode, s.fence_opacity).is_dark);
    // SAFETY: 在控制器线程创建菜单，返回命令后释放整棵菜单。
    unsafe {
        let m = CreatePopupMenu();
        if m.is_null() {
            return 0;
        }
        let hint = |label: &str, active: bool, modifiers, key| {
            if active {
                format!(
                    "{}\t{}",
                    label,
                    crate::model::version::format_hotkey(modifiers, key)
                )
            } else {
                label.to_owned()
            }
        };
        let toggle = if hidden {
            t("显示分区", "Show Fences")
        } else {
            t("隐藏分区", "Hide Fences")
        };
        item(
            m,
            TOGGLE,
            &hint(toggle, active.hide, s.hotkey_modifiers, s.hotkey_key),
            false,
        );
        item(
            m,
            SEARCH,
            &hint(
                t("快速搜索", "Quick Search"),
                active.search,
                s.search_hotkey_modifiers,
                s.search_hotkey_key,
            ),
            false,
        );
        item(
            m,
            HOTKEY,
            t("修改隐藏快捷键…", "Change Quick-Hide Hotkey..."),
            false,
        );
        item(
            m,
            SEARCH_HOTKEY,
            t("修改搜索快捷键…", "Change Search Hotkey..."),
            false,
        );
        item(
            m,
            IGNORE_FULLSCREEN,
            t("全屏应用防误触", "Ignore Fullscreen Apps"),
            s.ignore_fullscreen,
        );
        item(
            m,
            DOUBLE_CLICK_HIDE,
            i18n::double_click_hide(),
            s.double_click_hide,
        );
        item(m, SNAP_TO_EDGES, i18n::snap_to_edges(), s.snap_to_edges);
        item(m, LOCK_LAYOUT, t("锁定分区布局", "Lock Layout"), s.locked);
        item(m, HOVER, t("悬停展开", "Expand on hover"), s.hover_unroll);
        item(
            m,
            AUTO_HIDE_TITLES,
            i18n::auto_hide_titles(),
            s.auto_hide_titles,
        );
        item(m, NEW, t("新建分组", "New fence"), false);
        item(m, PORTAL, t("添加文件夹入口…", "Add folder portal…"), false);
        item(m, FOLD_ALL, t("全部折叠", "Fold All Fences"), false);
        item(m, EXPAND_ALL, t("全部展开", "Expand All Fences"), false);
        item(m, ARRANGE, t("自动排列分组", "Auto-arrange fences"), false);
        if let Some(sub) = popup(m, t("布局快照", "Layout Snapshots"), true) {
            item(
                sub,
                SAVE_LAYOUT,
                t("保存当前布局…", "Save Current Layout..."),
                false,
            );
            if !snapshots.is_empty() {
                AppendMenuW(sub, MF_SEPARATOR, 0, null());
                for (i, snapshot) in snapshots.iter().enumerate() {
                    item(
                        sub,
                        SNAPSHOT_BASE + i,
                        &snapshot.name.replace('&', "&&"),
                        false,
                    );
                }
                AppendMenuW(sub, MF_SEPARATOR, 0, null());
                item(sub, CLEAR_SNAPSHOTS, i18n::clear_snapshots(), false);
            }
        }
        if let Some(sub) = popup(
            m,
            t("已隐藏的桌面图标", "Hidden Desktop Icons"),
            !config.hidden.is_empty(),
        ) {
            for (i, path) in config.hidden.iter().take(HIDDEN_LIMIT).enumerate() {
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
                item(sub, HIDDEN_BASE + i, &name.replace('&', "&&"), false);
            }
            if !config.hidden.is_empty() {
                AppendMenuW(sub, MF_SEPARATOR, 0, null());
                item(sub, RESTORE_ALL, t("全部还原", "Restore All"), false);
            }
        }
        for (id, label, enabled) in [
            (APPLY_GROUP_RULES, i18n::apply_group_rules(), has_rules),
            (
                RESET_FENCE_OVERRIDES,
                i18n::reset_fence_overrides(),
                crate::model::groups::has_appearance_overrides(config),
            ),
            (UNDO, t("撤销\tCtrl+Z", "Undo\tCtrl+Z"), undo),
            (REDO, t("重做\tCtrl+Y", "Redo\tCtrl+Y"), redo),
            (
                CLEAR_HISTORY,
                i18n::clear_history(),
                !config.usage.is_empty(),
            ),
        ] {
            AppendMenuW(
                m,
                if enabled { MF_STRING } else { MF_GRAYED },
                id,
                to_wide(label).as_ptr(),
            );
        }
        item(m, REBUILD_ICON_CACHE, i18n::rebuild_icon_cache(), false);
        item(m, REFRESH, t("刷新桌面", "Refresh desktop"), false);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        submenu(
            m,
            t("背景材质", "Backdrop"),
            10,
            i18n::material_labels(),
            s.backdrop as usize,
        );
        submenu(
            m,
            t("透明度", "Opacity"),
            60,
            crate::model::i18n::opacity_labels(),
            OPACITIES
                .iter()
                .position(|&v| v == s.fence_opacity)
                .unwrap_or(usize::MAX),
        );
        submenu(
            m,
            t("主题模式", "Theme"),
            20,
            [
                t("跟随系统", "System"),
                t("浅色", "Light"),
                t("深色", "Dark"),
            ],
            s.theme_mode as usize,
        );
        submenu(
            m,
            t("图标大小", "Icon size"),
            30,
            [
                t("紧凑", "Compact"),
                t("标准", "Normal"),
                t("偏大", "Large"),
            ],
            Density::from_str_lossy(&s.density) as usize,
        );
        submenu(
            m,
            t("语言", "Language"),
            50,
            [t("自动", "Auto"), "简体中文", "English"],
            crate::model::i18n::language_index(&s.lang),
        );
        item(m, ICONS, t("隐藏原生桌面图标", "Hide desktop icons"), icons);
        item(
            m,
            START,
            t("开机启动", "Start with Windows"),
            is_autostart_enabled(),
        );
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        item(m, EXPORT, t("导出配置…", "Export settings…"), false);
        item(m, IMPORT, t("导入配置…", "Import settings…"), false);
        item(
            m,
            CONFIG,
            t("打开配置文件夹", "Open settings folder"),
            false,
        );
        item(
            m,
            CHECK_UPDATE,
            t("检查更新…", "Check for Updates..."),
            false,
        );
        item(
            m,
            CHECK_ON_STARTUP,
            i18n::check_on_startup(),
            s.check_updates,
        );
        item(m, QUIT, t("退出", "Exit"), false);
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
