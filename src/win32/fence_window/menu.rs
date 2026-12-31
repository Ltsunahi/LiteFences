//! 分组标题栏与图块的原生右键菜单。
use super::{FenceEvent, Runtime};
use crate::model::{
    i18n::{self, t},
    layout::HitTarget,
};
use crate::win32::{desktop_host, theme, to_wide, tray};
use windows::Win32::{
    Foundation::POINT, Graphics::Gdi::ClientToScreen, UI::WindowsAndMessaging::*,
};

impl Runtime {
    pub(super) fn menu(&self, x: i32, y: i32, anchor: Option<POINT>) {
        self.state.borrow_mut().menu_active = true;
        self.set_fence_hovered(true);
        self.hover(false);
        self.show_menu(x, y, anchor);
        self.state.borrow_mut().menu_active = false;
        self.set_fence_hovered(self.inside());
        self.hover(false);
    }
    fn show_menu(&self, x: i32, y: i32, anchor: Option<POINT>) {
        let s = self.state.borrow();
        let id = s.spec.id;
        let portal = s.spec.is_portal;
        let target = s.layout.hit_test(x, y);
        let (item, paths) = match target {
            HitTarget::Tile(i) => {
                let Some(item) = s.spec.items.get(i) else {
                    return;
                };
                let paths = if s.selected_tiles.contains(&i) {
                    s.selected_tiles
                        .iter()
                        .filter_map(|&j| s.spec.items.get(j).map(|entry| entry.path.clone()))
                        .collect()
                } else {
                    vec![item.path.clone()]
                };
                (Some(item.clone()), paths)
            }
            _ => (None, vec![]),
        };
        if s.spec.frameless && item.is_none() {
            return;
        }
        let pinned = s.spec.always_on_top;
        let unlocked = !s.spec.settings.locked;
        let can_move =
            item.is_none() && unlocked && desktop_host::enumerate_monitor_work_areas().len() > 1;
        let can_prune = item.is_none() && !portal && s.spec.items.iter().any(|i| i.is_offline);
        let can_go_up = portal && s.spec.can_go_up;
        let rules = !portal && !s.spec.is_default;
        let opacity = s.spec.opacity_override;
        let backdrop = s.spec.backdrop_override;
        let fold = if s.spec.rolled_up {
            t("展开", "Expand")
        } else {
            t("折叠", "Collapse")
        };
        let dark = s.palette.is_dark;
        drop(s);
        theme::enable_native_dark_menus(dark);
        let targets = if item.is_some() && !portal {
            (self.group_targets)(id)
        } else {
            vec![]
        };
        const MATERIAL_BASE: usize = 28;
        let material_at = |i: usize| {
            i.checked_sub(1)
                .and_then(|j| tray::MATERIALS.get(j).copied())
        };
        const OPACITY_BASE: usize = 23;
        let opacity_at = |i: usize| {
            i.checked_sub(1)
                .and_then(|j| tray::OPACITIES.get(j).copied())
        };
        const NEW_GROUP: usize = 30;
        const GROUP_BASE: usize = 31;
        let labels: &[&str] = if item.is_some() {
            &[
                if paths.len() > 1 {
                    i18n::open_selected()
                } else {
                    t("打开", "Open")
                },
                t("以管理员身份运行", "Run as administrator"),
                t("打开文件所在位置", "Open file location"),
                t("复制路径", "Copy paths"),
                t("属性", "Properties"),
                i18n::hide_from_fence(),
                i18n::move_to_recycle_bin(),
            ]
        } else {
            &[fold, t("重命名分组…", "Rename fence…")]
        };
        let mut point = anchor.unwrap_or(POINT { x, y });
        // SAFETY: 弹出菜单独立拥有，模态循环期间不持有状态借用。
        let cmd = unsafe {
            if !ClientToScreen(self.hwnd, &mut point).as_bool() {
                return;
            }
            let Ok(menu) = CreatePopupMenu() else { return };
            if item.is_none() {
                let label = to_wide(i18n::settings());
                let _ = AppendMenuW(menu, MF_STRING, 33, windows::core::PCWSTR(label.as_ptr()));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            for (i, label) in labels.iter().enumerate() {
                if portal && i == 5 {
                    continue;
                }
                let wide = to_wide(label);
                let _ = AppendMenuW(menu, MF_STRING, i + 1, windows::core::PCWSTR(wide.as_ptr()));
            }
            if item.is_some()
                && !portal
                && let Ok(sub) = CreatePopupMenu()
            {
                for (i, (_, name)) in targets.iter().enumerate() {
                    let label = to_wide(name.replace('&', "&&"));
                    let _ = AppendMenuW(
                        sub,
                        MF_STRING,
                        GROUP_BASE + i,
                        windows::core::PCWSTR(label.as_ptr()),
                    );
                }
                if !targets.is_empty() {
                    let _ = AppendMenuW(sub, MF_SEPARATOR, 0, None);
                }
                let new = to_wide(i18n::new_group_and_move().replace('&', "&&"));
                let _ = AppendMenuW(
                    sub,
                    MF_STRING,
                    NEW_GROUP,
                    windows::core::PCWSTR(new.as_ptr()),
                );
                let title = to_wide(t("移到分组", "Move to Group"));
                if AppendMenuW(
                    menu,
                    MF_POPUP,
                    sub.0 as usize,
                    windows::core::PCWSTR(title.as_ptr()),
                )
                .is_err()
                {
                    let _ = DestroyMenu(sub);
                }
            }
            if let Some(tile) = &item
                && !portal
                && paths.len() == 1
            {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                for (cmd, label) in [
                    (8, t("重命名…", "Rename...")),
                    (9, t("更换图标…", "Change Icon...")),
                    (10, t("恢复默认图标", "Reset Default Icon")),
                ] {
                    if cmd != 10 || tile.custom_icon.is_some() {
                        let _ = AppendMenuW(
                            menu,
                            MF_STRING,
                            cmd,
                            windows::core::PCWSTR(to_wide(label).as_ptr()),
                        );
                    }
                }
            }
            if item.is_none() {
                let flags = if pinned { MF_CHECKED } else { MF_UNCHECKED };
                let _ = AppendMenuW(
                    menu,
                    MF_STRING | flags,
                    18,
                    windows::core::PCWSTR(to_wide(i18n::always_on_top()).as_ptr()),
                );
                if unlocked {
                    let fit = to_wide(i18n::fit_to_content());
                    let _ = AppendMenuW(menu, MF_STRING, 17, windows::core::PCWSTR(fit.as_ptr()));
                }
                if can_move {
                    let label = to_wide(i18n::move_to_next_monitor());
                    let _ = AppendMenuW(menu, MF_STRING, 19, windows::core::PCWSTR(label.as_ptr()));
                }
                if portal {
                    let open = to_wide(i18n::open_portal_folder());
                    let _ = AppendMenuW(menu, MF_STRING, 7, windows::core::PCWSTR(open.as_ptr()));
                } else {
                    let add = to_wide(i18n::add_files());
                    let _ = AppendMenuW(menu, MF_STRING, 8, windows::core::PCWSTR(add.as_ptr()));
                }
                if can_prune {
                    let prune = to_wide(i18n::prune_offline());
                    let _ = AppendMenuW(menu, MF_STRING, 9, windows::core::PCWSTR(prune.as_ptr()));
                }
                if can_go_up {
                    let root = to_wide(t("回到入口根目录", "Back to Portal Root"));
                    let _ = AppendMenuW(menu, MF_STRING, 6, windows::core::PCWSTR(root.as_ptr()));
                }
                let sorts = if portal {
                    [
                        t("文件夹优先", "Folders first"),
                        t("名称", "Name"),
                        t("修改时间", "Date modified"),
                    ]
                } else {
                    [
                        t("名称", "Name"),
                        t("扩展名", "Extension"),
                        t("最常用", "Most used"),
                    ]
                };
                let [light, balanced, frosted, solid] = i18n::opacity_labels();
                let [glass, acrylic, mica, alt] = i18n::material_labels();
                let materials = [t("跟随全局", "Follow Global"), glass, acrylic, mica, alt];
                let opacity_labels = [
                    t("跟随全局", "Follow Global"),
                    light,
                    balanced,
                    frosted,
                    solid,
                ];
                for (title, base, entries) in [
                    (
                        t("强调色", "Accent color"),
                        10,
                        &[
                            t("无", "None"),
                            t("蓝色", "Blue"),
                            t("绿色", "Green"),
                            t("琥珀色", "Amber"),
                            t("珊瑚色", "Coral"),
                            t("紫色", "Purple"),
                            t("青色", "Cyan"),
                        ][..],
                    ),
                    (t("材质", "Material"), MATERIAL_BASE, &materials[..]),
                    (t("透明度", "Opacity"), OPACITY_BASE, &opacity_labels[..]),
                    (t("排序方式", "Sort by"), 20, &sorts[..]),
                ] {
                    if let Ok(sub) = CreatePopupMenu() {
                        for (i, label) in entries.iter().enumerate() {
                            let _ = AppendMenuW(
                                sub,
                                if (base == OPACITY_BASE && opacity == opacity_at(i))
                                    || (base == MATERIAL_BASE && backdrop == material_at(i))
                                {
                                    MF_CHECKED
                                } else {
                                    MF_STRING
                                },
                                base + i,
                                windows::core::PCWSTR(to_wide(label).as_ptr()),
                            );
                        }
                        if AppendMenuW(
                            menu,
                            MF_POPUP,
                            sub.0 as usize,
                            windows::core::PCWSTR(to_wide(title).as_ptr()),
                        )
                        .is_err()
                        {
                            let _ = DestroyMenu(sub);
                        }
                    }
                }
                if rules {
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        3,
                        windows::core::PCWSTR(
                            to_wide(t("自动归组规则…", "Auto-grouping rules…")).as_ptr(),
                        ),
                    );
                }
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    4,
                    windows::core::PCWSTR(to_wide(t("刷新", "Refresh")).as_ptr()),
                );
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(
                    menu,
                    MF_STRING,
                    5,
                    windows::core::PCWSTR(to_wide(t("删除分组", "Delete fence")).as_ptr()),
                );
            }
            let result = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
                point.x,
                point.y,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            result.0
        };
        if !self.alive.get() {
            return;
        }
        if let Some(item) = item {
            match cmd {
                1 if paths.len() > 1 => (self.emit)(FenceEvent::OpenItems(paths)),
                1 => self.open(id, item, portal),
                2 => (self.emit)(FenceEvent::RunAsAdmin(item.path)),
                3 => (self.emit)(FenceEvent::RevealInExplorer(item.path)),
                4 => (self.emit)(FenceEvent::CopyPaths(paths)),
                5 => (self.emit)(FenceEvent::ShowProperties(item.path)),
                6 => (self.emit)(FenceEvent::RemoveItems(id, paths)),
                7 => (self.emit)(FenceEvent::DeleteItems(id, paths, false)),
                8 => (self.emit)(FenceEvent::RenameItem(id, item.path)),
                9 => (self.emit)(FenceEvent::ChangeIcon(id, item.path)),
                10 => (self.emit)(FenceEvent::ResetIcon(item.path)),
                value if !portal && value >= NEW_GROUP as i32 => {
                    let paths = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    if value as usize == NEW_GROUP {
                        (self.emit)(FenceEvent::MoveItemsToNewGroup { from_id: id, paths });
                    } else if let Some(&(target_group_idx, _)) =
                        targets.get(value as usize - GROUP_BASE)
                    {
                        (self.emit)(FenceEvent::MoveItemsToGroup {
                            from_id: id,
                            paths,
                            target_group_idx,
                        });
                    }
                }
                _ => {}
            }
        } else {
            match cmd {
                1 => self.toggle(),
                33 => (self.emit)(FenceEvent::OpenSettings),
                2 => (self.emit)(FenceEvent::Rename(id)),
                18 => (self.emit)(FenceEvent::SetAlwaysOnTop(id, !pinned)),
                19 if can_move => (self.emit)(FenceEvent::MoveToNextMonitor(id)),
                17 if unlocked => (self.emit)(FenceEvent::FitToContent(id)),
                3 => (self.emit)(FenceEvent::Rules(id)),
                4 => (self.emit)(FenceEvent::Refresh(id)),
                5 => (self.emit)(FenceEvent::Delete(id)),
                9 if can_prune => (self.emit)(FenceEvent::PruneOffline(id)),
                8 if !portal => (self.emit)(FenceEvent::AddFiles(id)),
                7 if portal => (self.emit)(FenceEvent::OpenPortalFolder(id)),
                6 if can_go_up => (self.emit)(FenceEvent::GoRoot(id)),
                28..=32 => (self.emit)(FenceEvent::SetBackdrop(
                    id,
                    material_at(cmd as usize - MATERIAL_BASE),
                )),
                23..=27 => (self.emit)(FenceEvent::SetOpacity(
                    id,
                    opacity_at(cmd as usize - OPACITY_BASE),
                )),
                10..=16 => (self.emit)(FenceEvent::Accent(
                    id,
                    [
                        None,
                        Some("blue"),
                        Some("green"),
                        Some("amber"),
                        Some("coral"),
                        Some("purple"),
                        Some("cyan"),
                    ]
                    .get((cmd - 10) as usize)
                    .copied()
                    .flatten(),
                )),
                20..=22 => (self.emit)(FenceEvent::Sort(id, (cmd - 20) as usize)),
                _ => {}
            }
        }
    }
}
