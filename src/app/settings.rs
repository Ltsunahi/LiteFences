//! 设置窗口只持有快照。所有系统操作与配置变更均在外层队列执行。
use super::*;
use crate::model::version::format_hotkey;

impl App {
    pub(super) fn dialog_owner(&self) -> HWND {
        self.settings_window
            .as_ref()
            .filter(|w| !w.closed())
            .map_or(self.hwnd, SettingsWindow::hwnd)
    }
    pub(super) fn settings_snapshot(&self) -> SettingsSnapshot {
        let s = &self.config.settings;
        SettingsSnapshot {
            settings: s.clone(),
            autostart: tray::is_autostart_enabled(),
            native_hidden: host::native_icons_hidden(),
            restore_on_exit: self.flag.is_file(),
            group_count: self.config.groups.iter().filter(|g| !g.frameless).count(),
            portal_count: self.config.portals.len(),
            hidden_count: self.config.hidden.len(),
            has_overrides: groups::has_appearance_overrides(&self.config),
            snapshot_count: SnapshotStore::load_from_path(&config_dir().join("snapshots.json"))
                .map_or(0, |s| s.snapshots.len()),
            hide_hotkey_active: self.active_hotkeys.hide,
            search_hotkey_active: self.active_hotkeys.search,
            hide_key: format_hotkey(s.hotkey_modifiers, s.hotkey_key),
            search_key: format_hotkey(s.search_hotkey_modifiers, s.search_hotkey_key),
        }
    }
    pub(super) fn open_settings(&mut self) -> io::Result<()> {
        if self
            .settings_window
            .as_ref()
            .is_none_or(SettingsWindow::closed)
        {
            self.settings_window = Some(SettingsWindow::new(
                self.shared.clone(),
                self.settings_snapshot(),
                |a| queue(Action::Settings(a)),
            )?);
        }
        if let Some(window) = &self.settings_window {
            window.show();
        }
        Ok(())
    }
    pub(super) fn settings_action(&mut self, action: SettingsAction) -> io::Result<()> {
        match action {
            SettingsAction::Refresh => {}
            SettingsAction::DeviceLost => self.device_lost = true,
            SettingsAction::Preview(value) => {
                for win in self.windows.borrow().iter() {
                    win.preview_opacity(value);
                }
            }
            SettingsAction::Opacity(value) => {
                self.config.settings.fence_opacity = value;
                for win in self.windows.borrow().iter() {
                    win.preview_opacity(value);
                }
                self.refresh_search();
                self.save();
            }
            SettingsAction::Prune => {
                let paths: Vec<_> = self
                    .windows
                    .borrow()
                    .iter()
                    .take(self.config.groups.len())
                    .map(FenceWindow::offline_paths)
                    .collect();
                self.edit(|config| {
                    for (id, items) in paths.iter().enumerate().rev() {
                        groups::prune_paths_from_group(config, id, items);
                    }
                })?;
            }
            SettingsAction::Command(cmd) => {
                let store = if matches!(cmd, tray::CLEAR_SNAPSHOTS | tray::SNAPSHOT_BASE) {
                    SnapshotStore::load_from_path(&config_dir().join("snapshots.json"))?
                } else {
                    SnapshotStore::default()
                };
                self.command(
                    cmd,
                    store,
                    self.config.settings.takeover_desktop,
                    self.dialog_owner(),
                )?;
            }
        }
        Ok(())
    }
}
