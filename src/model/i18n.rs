use std::sync::atomic::{AtomicU8, Ordering};

pub const LANGUAGES: [&str; 3] = ["auto", "zh", "en"];
static LANGUAGE: AtomicU8 = AtomicU8::new(0);

pub fn move_to_recycle_bin() -> &'static str {
    t("移至回收站 (Delete)", "Move to Recycle Bin (Delete)")
}

pub fn hide_from_fence() -> &'static str {
    t("从面板移除/隐藏", "Hide from Fence")
}

pub fn settings() -> &'static str {
    t("设置…", "Settings...")
}

pub fn double_click_hide() -> &'static str {
    t("双击桌面空白隐藏", "Double-Click Desktop to Hide")
}

pub fn auto_hide_titles() -> &'static str {
    t("空闲时隐藏标题栏", "Auto-Hide Titles")
}

pub fn snap_to_edges() -> &'static str {
    t("吸附边缘与分区", "Snap to Edges")
}

pub fn always_on_top() -> &'static str {
    t("置顶显示", "Always on Top")
}

pub fn fit_to_content() -> &'static str {
    t("自适应大小", "Fit Size to Content")
}

pub fn move_to_next_monitor() -> &'static str {
    t("移到下一显示器", "Move to Next Monitor")
}

pub fn prune_offline() -> &'static str {
    t("清理失效引用", "Remove Unavailable Items")
}

pub fn add_files() -> &'static str {
    t("添加文件…", "Add Files...")
}

pub fn open_selected() -> &'static str {
    t("打开所选项", "Open Selected")
}

pub fn open_portal_folder() -> &'static str {
    t("在资源管理器中打开", "Open Folder in Explorer")
}

pub fn check_on_startup() -> &'static str {
    t("启动时检查更新", "Check Updates on Startup")
}

pub fn clear_snapshots() -> &'static str {
    t("清空快照", "Clear Snapshots")
}

pub fn rebuild_icon_cache() -> &'static str {
    t("重建图标缓存", "Rebuild Icon Cache")
}

pub fn reset_fence_overrides() -> &'static str {
    t("恢复全局外观", "Reset Fence Overrides")
}

pub fn apply_group_rules() -> &'static str {
    t("立即按规则归组", "Apply Auto-Group Rules")
}

pub fn clear_history() -> &'static str {
    t("清空常用记录", "Clear Frequent History")
}

pub fn no_matching_items() -> &'static str {
    t("未找到匹配项", "No matching items")
}

pub fn quick_search_hint() -> &'static str {
    t(
        "常用和最近使用 · 搜索名称、分组、拼音或扩展名",
        "Frequent and recent · Search by name, group, pinyin, or extension",
    )
}

pub fn takeover_desktop_label() -> &'static str {
    t(
        "接管原生桌面（自动隐藏桌面图标）",
        "Take Over Native Desktop (Auto-Hide Icons)",
    )
}

pub fn material_labels() -> [&'static str; 4] {
    [
        t("液态玻璃", "Liquid Glass"),
        t("亚克力", "Acrylic"),
        t("云母", "Mica"),
        t("云母强调", "Mica Alt"),
    ]
}

pub fn search_hotkey_title() -> &'static str {
    t("修改搜索快捷键", "Change Search Hotkey")
}

pub fn opacity_labels() -> [&'static str; 4] {
    [
        t("通透", "Translucent"),
        t("均衡", "Balanced"),
        t("磨砂", "Frosted"),
        t("实感", "Solid"),
    ]
}

pub fn language_index(lang: &str) -> usize {
    LANGUAGES
        .iter()
        .position(|s| s.eq_ignore_ascii_case(lang))
        .unwrap_or(0)
}

pub fn set_language(lang: &str) {
    LANGUAGE.store(language_index(lang) as u8, Ordering::Relaxed);
}

pub fn resolve_is_english(lang: &str, system_is_chinese: bool) -> bool {
    resolve(language_index(lang) as u8, || system_is_chinese)
}

fn resolve(language: u8, system_is_chinese: impl FnOnce() -> bool) -> bool {
    match language {
        1 => false,
        2 => true,
        _ => !system_is_chinese(),
    }
}

pub fn is_english() -> bool {
    resolve(LANGUAGE.load(Ordering::Relaxed), || {
        #[cfg(windows)]
        {
            // SAFETY: 无参数，只读取用户界面语言的主语言 ID。
            let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
            id & 0x3ff == 0x04
        }
        #[cfg(not(windows))]
        {
            true
        }
    })
}

pub fn t<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if is_english() { en } else { zh }
}

pub fn format_tile_tooltip(label: &str, path: &str, is_offline: bool) -> String {
    let suffix = if is_offline {
        t(" [离线]", " [Offline]")
    } else {
        ""
    };
    format!("{label}\r\n{path}{suffix}")
}

pub fn new_group_and_move() -> &'static str {
    t("新建分组并移入…", "New Group & Move Here...")
}

pub fn update_prompt(tag: &str, current: &str) -> String {
    t(
        &format!("发现新版本 {tag}（当前 v{current}），是否立即下载并自动更新？"),
        &format!("New version {tag} is available (current v{current}). Download and install automatically now?"),
    ).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tooltip_preserves_label_and_path() {
        assert_eq!(
            format_tile_tooltip("A&B 文档", r"C:\工作\a.txt", false),
            "A&B 文档\r\nC:\\工作\\a.txt"
        );
    }

    #[test]
    fn localizes_offline_suffix_and_tray_commands() {
        let previous = LANGUAGE.load(Ordering::Relaxed);
        set_language("zh");
        let labels = || (double_click_hide(), snap_to_edges(), add_files());
        assert_eq!(settings(), "设置…");
        let zh_move = move_to_next_monitor();
        let zh_open = open_selected();
        let zh_labels = labels();
        let zh_maintenance = (rebuild_icon_cache(), reset_fence_overrides());
        let zh_commands = (check_on_startup(), clear_history(), clear_snapshots());
        let zh = format_tile_tooltip("文件", "path", true);
        set_language("en");
        assert_eq!(settings(), "Settings...");
        let en_move = move_to_next_monitor();
        let en_open = open_selected();
        let en_labels = labels();
        let en_maintenance = (rebuild_icon_cache(), reset_fence_overrides());
        let en_commands = (check_on_startup(), clear_history(), clear_snapshots());
        let en = format_tile_tooltip("File", "path", true);
        LANGUAGE.store(previous, Ordering::Relaxed);
        assert_eq!(
            zh_labels,
            ("双击桌面空白隐藏", "吸附边缘与分区", "添加文件…")
        );
        assert_eq!(
            en_labels,
            (
                "Double-Click Desktop to Hide",
                "Snap to Edges",
                "Add Files..."
            )
        );
        assert_eq!(
            (zh_move, en_move),
            ("移到下一显示器", "Move to Next Monitor")
        );
        assert_eq!((zh_open, en_open), ("打开所选项", "Open Selected"));
        assert_eq!(zh_maintenance, ("重建图标缓存", "恢复全局外观"));
        assert_eq!(
            en_maintenance,
            ("Rebuild Icon Cache", "Reset Fence Overrides")
        );
        assert_eq!(zh_commands, ("启动时检查更新", "清空常用记录", "清空快照"));
        assert_eq!(
            en_commands,
            (
                "Check Updates on Startup",
                "Clear Frequent History",
                "Clear Snapshots"
            )
        );
        assert_eq!(zh, "文件\r\npath [离线]");
        assert_eq!(en, "File\r\npath [Offline]");
    }

    #[test]
    fn language_resolution() {
        for chinese in [true, false] {
            assert_eq!(resolve_is_english("auto", chinese), !chinese);
            assert_eq!(resolve_is_english("unknown", chinese), !chinese);
            assert!(resolve_is_english("en", chinese));
            assert!(!resolve_is_english("zh", chinese));
        }
    }
}
