//! 托盘菜单命令分发。
use super::*;

impl App {
    pub(super) fn menu(&mut self) -> io::Result<bool> {
        let takeover_active =
            self.config.settings.takeover_desktop && host::native_icons_hidden().unwrap_or(true);
        let snapshot_path = config_dir().join("snapshots.json");
        let store = SnapshotStore::load_from_path(&snapshot_path).unwrap_or_else(|e| {
            log(&format!("读取布局快照失败 {e}"));
            SnapshotStore::default()
        });
        let cmd = tray::menu(
            self.hwnd,
            &self.config,
            &store.snapshots,
            self.hidden,
            takeover_active,
            (self.undo.can_undo(), self.undo.can_redo()),
            &self.active_hotkeys,
        );
        self.command(cmd, store, takeover_active, self.hwnd)
    }
    pub(super) fn command(
        &mut self,
        cmd: usize,
        mut store: SnapshotStore,
        takeover_active: bool,
        dialog_owner: HWND,
    ) -> io::Result<bool> {
        let snapshot_path = config_dir().join("snapshots.json");
        let s = &mut self.config.settings;
        match cmd {
            tray::SETTINGS => queue(Action::OpenSettings),
            tray::HOTKEY | tray::SEARCH_HOTKEY => {
                self.change_hotkey(cmd == tray::SEARCH_HOTKEY, dialog_owner)
            }
            tray::CHECK_UPDATE => {
                if self.update_download.is_some() {
                    self.message(
                        t("正在下载安装包。", "Downloading the installer."),
                        MB_ICONINFORMATION,
                    );
                } else if let Some(check) = &mut self.update_check {
                    check.request_feedback();
                } else {
                    self.update_check = Some(update::check(self.hwnd, false));
                }
            }
            tray::CHECK_ON_STARTUP => {
                s.check_updates = !s.check_updates;
                self.save();
            }
            tray::CLEAR_HISTORY if !self.config.usage.is_empty() => {
                self.undo.push((self.config.clone(), self.revision));
                self.revision.clears += 1;
                self.config.usage.clear();
                self.save_usage_and_refresh();
            }
            tray::FOLD_ALL | tray::EXPAND_ALL => self.fold_all(cmd == tray::FOLD_ALL),
            tray::CLEAR_SNAPSHOTS => {
                if store.clear() {
                    store.save_to_path(&snapshot_path)?;
                }
            }
            tray::DOUBLE_CLICK_HIDE => {
                s.double_click_hide = !s.double_click_hide;
                self.sync_mouse_hook();
                self.save();
            }
            tray::SNAP_TO_EDGES => s.snap_to_edges = !s.snap_to_edges,
            tray::LOCK_LAYOUT => s.locked = !s.locked,
            tray::IGNORE_FULLSCREEN => s.ignore_fullscreen = !s.ignore_fullscreen,
            tray::AUTO_HIDE_TITLES => s.auto_hide_titles = !s.auto_hide_titles,
            tray::HOVER => s.hover_unroll = !s.hover_unroll,
            tray::SEARCH => queue(Action::Search),
            tray::TOGGLE => self.toggle_quick_hide(),
            tray::UNDO | tray::REDO => self.history(cmd == tray::REDO)?,
            tray::SAVE_LAYOUT => {
                let mode = s.theme_mode;
                if let Some(name) = dialog::prompt_text(
                    windows::Win32::Foundation::HWND(dialog_owner),
                    t("保存当前布局", "Save Current Layout"),
                    t("快照名称（可选）", "Snapshot name (optional)"),
                    "",
                    mode,
                ) {
                    let label = name.trim();
                    self.capture_layout(if label.is_empty() {
                        t("布局", "Layout")
                    } else {
                        label
                    })?;
                }
            }
            tray::RESTORE_ALL => self.edit(|c| {
                groups::restore_all_hidden(c);
            })?,
            id if id >= tray::HIDDEN_BASE => {
                if let Some(path) = self.config.hidden.get(id - tray::HIDDEN_BASE).cloned() {
                    self.edit(|c| {
                        groups::restore_hidden_item(c, &path);
                    })?;
                }
            }
            id if id >= tray::SNAPSHOT_BASE => {
                if let Some(snapshot) = store.snapshots.get(id - tray::SNAPSHOT_BASE) {
                    let mut config = self.config.clone();
                    apply_snapshot(&mut config, snapshot);
                    self.replace_config(config, false)?;
                }
            }
            tray::ARRANGE => {
                let mut arranged = self.config.clone();
                let (area, dpi) = host::primary_work_area();
                let counts: Vec<_> = self
                    .windows
                    .borrow()
                    .iter()
                    .map(FenceWindow::item_count)
                    .collect();
                groups::reset_layout(&mut arranged, area, dpi, &counts);
                if self.config != arranged {
                    self.capture_layout(t("自动排列前", "Before auto-arrange"))?;
                    self.undo
                        .push((std::mem::replace(&mut self.config, arranged), self.revision));
                    self.rebuild()?;
                }
            }
            tray::PORTAL => {
                if let Some(dir) = dialog::pick_folder(
                    windows::Win32::Foundation::HWND(dialog_owner),
                    t("添加文件夹入口", "Add folder portal"),
                ) {
                    self.undo.push((self.config.clone(), self.revision));
                    self.config.portals.push(PortalEntry {
                        dir: dir.to_string_lossy().into_owned(),
                        name: file_name(&dir),
                        sort: "folder".into(),
                        bounds: None,
                        always_on_top: false,
                        collapsed: false,
                        color: None,
                        opacity: None,
                        backdrop: None,
                    });
                    self.dirs.push(dir);
                    self.rebuild()?;
                }
            }
            tray::NEW => {
                let mut name = format!("{} {}", t("新分组", "New fence"), self.config.groups.len());
                if dialog_owner != self.hwnd {
                    let mode = s.theme_mode;
                    let Some(input) = dialog::prompt_text(
                        windows::Win32::Foundation::HWND(dialog_owner),
                        t("新建分组", "New Group"),
                        t("分组名称", "Group name"),
                        &name,
                        mode,
                    ) else {
                        return Ok(true);
                    };
                    if !input.trim().is_empty() {
                        name = input.trim().to_owned();
                    }
                }
                self.undo.push((self.config.clone(), self.revision));
                self.config.groups.push(groups::new_group(name));
                self.rebuild()?;
            }
            tray::APPLY_GROUP_RULES => {
                let candidates: Vec<_> = self
                    .windows
                    .borrow()
                    .iter()
                    .take(self.config.groups.len())
                    .flat_map(|window| window.search_items().1)
                    .map(|item| (item.label, item.path.to_string_lossy().into_owned()))
                    .collect();
                self.edit(|c| {
                    if let Some(fallback) = groups::fallback_index(c) {
                        groups::apply_all_group_rules(c, fallback, &candidates);
                    }
                })?;
            }
            tray::REBUILD_ICON_CACHE => self.rebuild_icon_cache()?,
            tray::RESET_FENCE_OVERRIDES => {
                let before = self.config.clone();
                if groups::reset_appearance_overrides(&mut self.config) > 0 {
                    self.undo.push((before, self.revision));
                    self.save();
                    for window in self.windows.borrow().iter() {
                        window.set_opacity(None);
                        window.set_backdrop(None);
                    }
                }
            }
            tray::REFRESH => self.refresh()?,
            tray::ICONS => {
                s.takeover_desktop = !takeover_active;
                self.save();
                self.sync_desktop();
            }
            tray::START => {
                if !tray::set_autostart(!tray::is_autostart_enabled()) {
                    log("开机启动设置失败");
                }
            }
            tray::IMPORT | tray::EXPORT => {
                let owner = windows::Win32::Foundation::HWND(dialog_owner);
                let result = if cmd == tray::IMPORT {
                    dialog::pick_open_json(owner, t("导入配置", "Import settings"))
                        .map(|p| self.import(&p))
                } else {
                    dialog::pick_save_json(
                        owner,
                        t("导出配置", "Export settings"),
                        "LiteFences.json",
                    )
                    .map(|p| export_to_path(&p, &self.config))
                };
                if let Some(Err(e)) = result {
                    let message = to_wide(format!(
                        "{}{e}",
                        t("配置操作失败：", "Settings operation failed: ")
                    ));
                    // SAFETY: 同步消息框返回前，窗口和字符串均有效。
                    unsafe {
                        MessageBoxW(
                            dialog_owner,
                            message.as_ptr(),
                            to_wide("LiteFences").as_ptr(),
                            MB_ICONERROR,
                        );
                    }
                    return Err(e);
                }
            }
            tray::CONFIG => {
                shell::open_item(&config_dir());
            }
            tray::QUIT => return Ok(false),
            10..=13 => {
                if let Some(&value) = tray::MATERIALS.get(cmd - 10) {
                    s.backdrop = value;
                }
            }
            20..=22 => {
                if let Some(&value) = tray::THEMES.get(cmd - 20) {
                    s.theme_mode = value;
                }
            }
            50..=52 => {
                if let Some(&value) = i18n::LANGUAGES.get(cmd - 50) {
                    s.lang = value.into();
                }
            }
            60..=63 => {
                if let Some(&value) = tray::OPACITIES.get(cmd - 60) {
                    s.fence_opacity = value;
                }
            }
            30..=32 => {
                if let Some(&value) = tray::SIZES.get(cmd - 30) {
                    s.density = value.into();
                }
            }
            _ => {}
        }
        if matches!(
            cmd,
            tray::SNAP_TO_EDGES | tray::LOCK_LAYOUT | tray::IGNORE_FULLSCREEN | tray::HOVER | tray::AUTO_HIDE_TITLES
                | 10..=13 | 20..=22 | 30..=32 | 50..=52 | 60..=63
        ) {
            if matches!(cmd, 30..=32) && self.config.groups.iter().any(|g| g.frameless) {
                self.rebuild()?;
            }
            self.apply_settings();
            self.save();
            if matches!(cmd,10..=13|20..=22|50..=52|60..=63) {
                self.refresh_search();
            }
        }
        Ok(true)
    }
}
