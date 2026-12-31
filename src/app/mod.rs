//! 控制器只在外层消息循环处理事件，避免菜单、OLE 等嵌套消息循环重入应用状态。
mod self_test;
mod settings;
mod tray_actions;
use crate::win32::settings_window::{SettingsAction, SettingsSnapshot, SettingsWindow};
pub use self_test::run_self_test;

use crate::model::i18n::{self, t};
use crate::{
    model::{
        config::*,
        groups,
        icon_cache::{ICON_SIZE, IconCache},
        layout::{Density, RectI, move_bounds_to_monitor},
        snapshots::{SnapshotStore, apply_snapshot},
        topology::{TopologyStore, topology_key},
        undo::UndoStack,
    },
    win32::{
        d2d::{D2dShared, IconLoader},
        desktop_host as host, dialog,
        fence_window::*,
        hooks,
        quick_search::QuickSearch,
        shell, theme, to_wide, tray, update, watcher,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    ptr::null_mut,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

pub fn config_dir() -> PathBuf {
    env::var_os("LITEFENCES_DESKTOP_LOG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(
                env::var_os("LOCALAPPDATA").unwrap_or_else(|| env::temp_dir().into_os_string()),
            )
            .join("LiteFencesDesktop")
        })
}
pub fn log(message: &str) {
    let dir = config_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("launcher.log");
    if path.metadata().is_ok_and(|m| m.len() > 512 * 1024)
        && fs::rename(&path, dir.join("launcher.log.old")).is_err()
    {
        return;
    }
    if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(path) {
        let _ = writeln!(f, "{message}");
    }
}
const SAVE_ICONS: usize = 1;
const RETRY_DEVICE: usize = 2;
const DEVICE_REFRESH: usize = 3;
const DESKTOP_SETTLE_TIMER: usize = 4;

enum Action {
    UpdateResult,
    UpdateDownloaded,
    SaveIcons,
    RetryDevice,
    SearchHotkey,
    ToggleHotkey,
    DesktopRaised,
    DesktopSettled,
    AppForeground,
    Search,
    SearchEvent(FenceEvent),
    Resume,
    DevicesChanged,
    DesktopChanged,
    DisplayChanged,
    Fence(usize, FenceEvent),
    History(bool),
    OpenSettings,
    Settings(SettingsAction),
    DesktopDoubleClick,
    Check(i32, i32),
    Menu,
    Theme,
    Restart,
    Quit,
}
thread_local! {
 static QUEUE:RefCell<VecDeque<Action>>=const{RefCell::new(VecDeque::new())};
 static TASKBAR:Cell<u32>=const{Cell::new(0)};
}
fn queue(a: Action) {
    QUEUE.with_borrow_mut(|q| q.push_back(a));
}
unsafe extern "system" fn controller(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER
            if matches!(
                w,
                SAVE_ICONS | RETRY_DEVICE | DEVICE_REFRESH | DESKTOP_SETTLE_TIMER
            ) =>
        {
            // SAFETY: 当前控制器的一次性定时器。
            unsafe {
                KillTimer(hwnd, w);
            }
            queue(match w {
                SAVE_ICONS => Action::SaveIcons,
                RETRY_DEVICE => Action::RetryDevice,
                DESKTOP_SETTLE_TIMER => Action::DesktopSettled,
                _ => Action::DevicesChanged,
            });
        }
        WM_POWERBROADCAST if matches!(w as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
            queue(Action::Resume)
        }
        WM_DEVICECHANGE
            if matches!(
                w as u32,
                DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE | DBT_DEVNODES_CHANGED
            ) =>
        {
            // SAFETY: 同一控制器复用定时器编号，连续广播重置等待时间。
            if unsafe { SetTimer(hwnd, DEVICE_REFRESH, 300, None) } == 0 {
                queue(Action::DevicesChanged);
            }
        }
        WM_HOTKEY if w == hooks::SEARCH_ID as usize => queue(Action::SearchHotkey),
        WM_DISPLAYCHANGE => queue(Action::DisplayChanged),
        update::WM_APP_UPDATE_DOWNLOADED => queue(Action::UpdateDownloaded),
        update::WM_APP_UPDATE_RESULT => queue(Action::UpdateResult),
        watcher::WM_APP_DESKTOP_CHANGED => queue(Action::DesktopChanged),
        WM_HOTKEY if w == 1 => queue(Action::ToggleHotkey),
        hooks::WM_APP_APP_FOREGROUND => queue(Action::AppForeground),
        hooks::WM_APP_DESKTOP_RAISED => queue(Action::DesktopRaised),
        hooks::WM_APP_QUICK_HIDE => queue(Action::DesktopDoubleClick),
        hooks::CHECK_DESKTOP => queue(Action::Check(w as i32, l as i32)),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED | WM_THEMECHANGED => queue(Action::Theme),
        tray::CALLBACK => match l as u32 {
            WM_RBUTTONUP | WM_CONTEXTMENU => queue(Action::Menu),
            WM_LBUTTONUP => queue(Action::OpenSettings),
            _ => {}
        },
        WM_CLOSE => queue(Action::Quit),
        m if m != 0 && m == TASKBAR.get() => queue(Action::Restart),
        // SAFETY: 其余消息保留原始参数交由默认窗口过程处理。
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    // SAFETY: 广播可能在 GetMessage 内同步送达，唤醒外层循环。
    unsafe {
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
    isize::from(matches!(msg, WM_POWERBROADCAST | WM_DEVICECHANGE))
}
struct Controller(HWND);
impl Controller {
    fn create() -> io::Result<Self> {
        TASKBAR.set(host::register_taskbar_created_message());
        let name = to_wide("LiteFences.Controller");
        // SAFETY: 类名在注册和创建期间有效，顶层工具窗口保持隐藏以接收广播。
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(controller),
                hInstance: GetModuleHandleW(std::ptr::null()),
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.lpszClassName,
                class.lpszClassName,
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                class.hInstance,
                null_mut(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(hwnd))
        }
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        tray::remove(self.0);
        hooks::unregister_hotkey(windows::Win32::Foundation::HWND(self.0), hooks::SEARCH_ID);
        hooks::unregister_hotkey(windows::Win32::Foundation::HWND(self.0), 1);
        // SAFETY: 控制器由创建线程独占。
        unsafe {
            for id in [
                SAVE_ICONS,
                RETRY_DEVICE,
                DEVICE_REFRESH,
                DESKTOP_SETTLE_TIMER,
            ] {
                KillTimer(self.0, id);
            }
            DestroyWindow(self.0);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Revision {
    imports: u64,
    clears: u64,
}

struct App {
    settings_window: Option<SettingsWindow>,
    search: Option<QuickSearch>,
    cache: Rc<RefCell<IconCache>>,
    desktop_settle_remaining: u8,
    update_download: Option<(update::PendingDownload, String)>,
    update_check: Option<update::PendingCheck>,
    save_pending: bool,
    device_lost: bool,
    retry_pending: bool,
    hwnd: HWND,
    config: Config,
    monitors: Vec<(RectI, u32)>,
    topology_key: String,
    topologies: TopologyStore,
    path: PathBuf,
    flag: PathBuf,
    hidden: bool,
    shared: Rc<D2dShared>,
    windows: Rc<RefCell<Vec<FenceWindow>>>,
    generation: usize,
    dirs: Vec<PathBuf>,
    watcher: Option<watcher::DesktopWatcher>,
    watched_dirs: Vec<PathBuf>,
    desktop: HashSet<String>,
    active_hotkeys: hooks::ActiveHotkeys,
    mouse_hook: Option<hooks::MouseHook>,
    // 同一次导入内的普通编辑保留实时设置与使用次数，跨导入撤销则恢复完整快照。
    revision: Revision,
    undo: UndoStack<(Config, Revision)>,
}
fn path_key(p: &Path) -> String {
    groups::key(&p.to_string_lossy())
}
impl App {
    fn emitter(&self) -> Rc<dyn Fn(FenceEvent)> {
        let generation = self.generation;
        let hwnd = self.hwnd;
        Rc::new(move |e| {
            queue(Action::Fence(generation, e));
            // SAFETY: OLE 拖放可能在 GetMessage 内同步回调，唤醒外层消息循环。
            unsafe {
                PostMessageW(hwnd, WM_NULL, 0, 0);
            }
        })
    }

    fn icon_loader(&self) -> IconLoader {
        let cache = self.cache.clone();
        Rc::new(move |path, custom| {
            // 自定义图标只缓存到当前绘制表面，避免覆盖原始 Shell 图标。
            if let Some(icon) = custom.and_then(shell::extract_ico_file_pixels) {
                return Some(icon);
            }
            let key = path_key(path);
            let fingerprint = fs::metadata(path).ok().and_then(|meta| {
                let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                Some((u64::try_from(time.as_nanos()).ok()?, meta.len()))
            });
            if let Some((time, size)) = fingerprint
                && let Some(pixels) = cache.borrow().get(&key, time, size)
            {
                return Some(shell::IconPixels {
                    width: ICON_SIZE,
                    height: ICON_SIZE,
                    bgra_premultiplied: pixels.to_vec(),
                });
            }
            // Shell 可能重入窗口过程，调用时不持有缓存借用。
            let icon = shell::extract_icon_pixels(path)?;
            if let Some((time, size)) = fingerprint
                && (icon.width, icon.height) == (ICON_SIZE, ICON_SIZE)
            {
                cache
                    .borrow_mut()
                    .put(key, time, size, icon.bgra_premultiplied.clone());
            }
            Some(icon)
        })
    }

    fn rebuild_icon_cache(&mut self) -> io::Result<()> {
        self.cache.borrow_mut().clear();
        if let Err(e) = fs::remove_file(self.path.with_file_name("icons.bin"))
            && e.kind() != io::ErrorKind::NotFound
        {
            log(&format!("删除图标缓存失败 {e}"));
        }
        for window in self.windows.borrow().iter() {
            window.rebuild_icons();
        }
        if let Some(search) = &mut self.search {
            search.rebuild_icons()?;
        }
        Ok(())
    }

    fn save_icons(&self) {
        let mut cache = self.cache.borrow_mut();
        if cache.is_dirty()
            && let Err(e) = cache.save(&self.path.with_file_name("icons.bin"))
        {
            log(&format!("保存图标缓存失败 {e}"));
        }
    }

    fn recover(&mut self) -> windows::core::Result<()> {
        let shared = Rc::new(D2dShared::new()?);
        self.shared = shared.clone();
        let mut failure = None;
        for window in self.windows.borrow().iter() {
            if let Err(e) = window.recreate_surface(shared.clone()) {
                failure = Some(e);
            }
        }
        if let Some(window) = &self.settings_window
            && let Err(e) = window.recreate_surface(shared.clone())
        {
            failure = Some(e);
        }
        if let Some(search) = &self.search
            && let Err(e) = search.recreate_surface(shared)
        {
            failure = Some(e);
        }
        failure.map_or(Ok(()), Err)
    }

    fn maintenance(&mut self) {
        // 一轮队列中多个窗口可能同时报告同一台设备丢失。
        if self.device_lost && !self.retry_pending {
            self.device_lost = false;
            match self.recover() {
                Ok(()) => log("图形设备和窗口表面已恢复"),
                Err(e) => {
                    log(&format!("恢复图形设备失败，稍后重试 {e}"));
                    // SAFETY: 控制器存活，不注册回调。
                    self.retry_pending =
                        unsafe { SetTimer(self.hwnd, RETRY_DEVICE, 2000, None) != 0 };
                    self.device_lost = true;
                }
            }
        }
        if !self.save_pending && self.cache.borrow().is_dirty() {
            // SAFETY: 合并启动和滚动期间的多次图标写入。
            self.save_pending = unsafe { SetTimer(self.hwnd, SAVE_ICONS, 750, None) != 0 };
            if !self.save_pending {
                self.save_icons();
            }
        }
    }

    fn save_topology(&mut self) {
        if self.topology_key.is_empty() {
            return;
        }
        self.topologies
            .record(self.topology_key.clone(), unix_now(), &self.config);
        if let Err(e) = self
            .topologies
            .save_to_path(&self.path.with_file_name("topologies.json"))
        {
            log(&format!("保存显示器布局失败 {e}"));
        }
    }

    fn save_layout(&mut self) {
        self.save();
        self.save_topology();
    }

    fn save(&self) {
        if let Err(e) = save_to_path(&self.path, &self.config) {
            log(&format!("保存配置失败 {e}"));
        }
    }
    fn items(
        c: &mut Config,
        desktop: &mut HashSet<String>,
        fallback: usize,
    ) -> Vec<Vec<FenceItem>> {
        let mut result = vec![vec![]; c.groups.len()];
        let mut entries = shell::enumerate_desktop_entries();
        *desktop = entries.iter().map(|e| path_key(&e.path)).collect();
        let mut seen: HashSet<_> = c.hidden.iter().map(|p| groups::key(p)).collect();
        let names: HashMap<_, _> = c
            .items
            .iter()
            .enumerate()
            .map(|(i, e)| (groups::key(&e.path), (i, &e.name)))
            .collect();
        entries.extend(
            c.custom
                .iter()
                .filter(|p| !desktop.contains(&groups::key(p)))
                .map(|p| {
                    let path = PathBuf::from(p);
                    shell::ShellEntry {
                        display_name: file_name(&path),
                        is_dir: path.is_dir(),
                        path,
                        modified_unix: 0,
                    }
                }),
        );
        entries.sort_by_key(|e| names.get(&path_key(&e.path)).map_or(usize::MAX, |v| v.0));
        let mut discovered = vec![];
        let mut unnamed = vec![];
        for e in entries {
            let k = path_key(&e.path);
            if !seen.insert(k.clone()) {
                continue;
            }
            let label = names
                .get(&k)
                .filter(|v| !v.1.is_empty())
                .map_or(e.display_name, |v| v.1.clone());
            let i = groups::destination(c, fallback, &label, &e.path.to_string_lossy());
            if let Some(&(index, name)) = names.get(&k) {
                if name.is_empty() {
                    unnamed.push((index, label.clone()));
                }
            } else {
                discovered.push(ItemEntry {
                    path: e.path.to_string_lossy().into_owned(),
                    name: label.clone(),
                    icon: None,
                });
            }
            let Some(bucket) = result.get_mut(i) else {
                continue;
            };
            bucket.push(FenceItem {
                custom_icon: names
                    .get(&k)
                    .and_then(|(i, _)| c.items.get(*i))
                    .and_then(|item| item.icon.as_deref())
                    .filter(|p| !p.trim().is_empty())
                    .map(PathBuf::from),
                is_offline: !desktop.contains(&k) && !e.path.exists(),
                path: e.path,
                label,
                is_dir: e.is_dir,
            });
        }
        for (i, name) in unnamed {
            if let Some(item) = c.items.get_mut(i) {
                item.name = name;
            }
        }
        c.items.extend(discovered);
        result
    }
    fn refresh_desktop(&mut self) -> io::Result<()> {
        let (area, dpi) = host::primary_work_area();
        let fallback = groups::prepare(&mut self.config, area, dpi);
        // 仅在创建窗口前校正位置，避免桌面文件变动打断拖放。
        if self.windows.borrow().is_empty() {
            let monitors = &self.monitors;
            let areas: Vec<_> = monitors.iter().map(|&(area, _)| area).collect();
            let c = &mut self.config;
            let density = Density::from_str_lossy(&c.settings.density);
            for (b, icon) in c
                .groups
                .iter_mut()
                .filter_map(|g| g.bounds.as_mut().map(|b| (b, g.frameless)))
                .chain(
                    c.portals
                        .iter_mut()
                        .filter_map(|p| p.bounds.as_mut().map(|b| (b, false))),
                )
            {
                *b = FenceWindow::fit_bounds(*b, &areas, monitors, icon.then_some(density));
            }
        }
        let items = Self::items(&mut self.config, &mut self.desktop, fallback);
        for (i, items) in items.into_iter().enumerate() {
            let Some(g) = self.config.groups.get(i) else {
                continue;
            };
            self.display(i, g.name.clone(), g.bounds, g.collapsed, items, false)?;
        }
        Ok(())
    }
    fn sync_watcher(&mut self, restart: bool) {
        let dirs: Vec<_> = self
            .dirs
            .iter()
            .cloned()
            .chain(self.config.portals.iter().map(|p| PathBuf::from(&p.dir)))
            .collect();
        if !restart && self.watcher.is_some() && self.watched_dirs == dirs {
            return;
        }
        match watcher::DesktopWatcher::start(self.hwnd, dirs.clone()) {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                self.watched_dirs = dirs;
            }
            Err(e) => log(&format!("启动目录监听失败 {e}")),
        }
    }
    fn refresh_search(&mut self) {
        if let Some(search) = self.search.as_mut()
            && let Err(e) = search.refresh(&self.config, &self.windows.borrow())
        {
            log(&format!("刷新快速搜索失败 {e}"));
            self.search = None;
        }
    }
    fn refresh(&mut self) -> io::Result<()> {
        // 分组下标也是窗口和入口的事件编号。删除独立图标后，旧编号不能复用。
        let count = self.windows.borrow().len();
        if count != 0 && count != self.config.groups.len() + self.config.portals.len() {
            return self.rebuild();
        }
        let rebuilding = count == 0;
        if let Err(e) = self.refresh_windows() {
            self.search = None;
            if rebuilding {
                // 丢弃未完成的窗口及其排队操作，下一次刷新从头创建。
                self.generation += 1;
                drop(self.windows.take());
            }
            self.sync_watcher(false);
            return Err(e);
        }
        // 重建时即使路径相同，原目录也可能已被删除再创建。
        self.sync_watcher(rebuilding);
        self.refresh_search();
        Ok(())
    }
    fn refresh_windows(&mut self) -> io::Result<()> {
        self.refresh_desktop()?;
        for i in 0..self.dirs.len() {
            self.portal(i)?;
        }
        Ok(())
    }
    fn refresh_portal(&mut self, i: usize) -> io::Result<()> {
        self.sync_watcher(false);
        self.portal(i)?;
        self.refresh_search();
        Ok(())
    }
    fn portal(&self, i: usize) -> io::Result<()> {
        let Some((p, dir)) = self.config.portals.get(i).zip(self.dirs.get(i)) else {
            return Ok(());
        };
        let up = dir != Path::new(&p.dir);
        let title = if up || p.name.is_empty() {
            file_name(dir)
        } else {
            p.name.clone()
        };
        let mut entries = shell::enumerate_folder_entries(dir, usize::MAX);
        match p.sort.as_str() {
            "time" => entries.sort_by_key(|e| std::cmp::Reverse(e.modified_unix)),
            "name" => entries.sort_by_cached_key(|e| e.display_name.to_lowercase()),
            _ => entries.sort_by_cached_key(|e| (!e.is_dir, e.display_name.to_lowercase())),
        }
        let items = entries
            .into_iter()
            .map(|e| FenceItem {
                path: e.path,
                custom_icon: None,
                label: e.display_name,
                is_dir: e.is_dir,
                is_offline: false,
            })
            .collect();
        self.display(
            self.config.groups.len() + i,
            title,
            p.bounds,
            p.collapsed,
            items,
            up,
        )
    }
    fn display(
        &self,
        id: usize,
        title: String,
        bounds: Option<FenceBounds>,
        rolled_up: bool,
        items: Vec<FenceItem>,
        can_go_up: bool,
    ) -> io::Result<()> {
        let (color, opacity_override, backdrop_override, always_on_top) =
            if let Some(group) = self.config.groups.get(id) {
                (
                    &group.color,
                    group.opacity,
                    group.backdrop,
                    group.always_on_top,
                )
            } else {
                let Some(portal) = id
                    .checked_sub(self.config.groups.len())
                    .and_then(|i| self.config.portals.get(i))
                else {
                    return Ok(());
                };
                (
                    &portal.color,
                    portal.opacity,
                    portal.backdrop,
                    portal.always_on_top,
                )
            };
        let frameless = self.config.groups.get(id).is_some_and(|g| g.frameless);
        let spec = FenceSpec {
            frameless,
            always_on_top,
            is_default: groups::fallback_index(&self.config) == Some(id),
            id,
            title,
            bounds: bounds.ok_or_else(|| {
                io::Error::other(t("没有可用桌面工作区", "No desktop work area available"))
            })?,
            rolled_up: rolled_up && !frameless,
            opacity_override,
            backdrop_override,
            items,
            can_go_up,
            is_portal: id >= self.config.groups.len(),
            accent_override: groups::group_accent_color(color.as_deref())
                .map(|(r, g, b)| theme::ColorRgba::rgb(r, g, b)),
            settings: self.config.settings.clone(),
        };
        if let Some(win) = self.windows.borrow().get(id) {
            win.set_items(spec);
            return Ok(());
        }
        let siblings = Rc::downgrade(&self.windows);
        let groups = siblings.clone();
        let win = FenceWindow::create(
            self.shared.clone(),
            self.icon_loader(),
            spec,
            self.emitter(),
            Rc::new(move |id| {
                let Some(all) = groups.upgrade() else {
                    return vec![];
                };
                all.borrow()
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != id)
                    .filter_map(|(i, w)| w.group_title().map(|name| (i, name)))
                    .collect()
            }),
            Rc::new(move |id| {
                let Some(all) = siblings.upgrade() else {
                    return vec![];
                };
                all.borrow()
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != id)
                    .map(|(_, w)| w.bounds())
                    .collect()
            }),
        )
        .map_err(io::Error::other)?;
        if !self.hidden {
            win.show(true);
        }
        self.windows.borrow_mut().push(win);
        Ok(())
    }
    fn rebuild(&mut self) -> io::Result<()> {
        self.generation += 1;
        let old = self.windows.take();
        // SAFETY: 记录当前线程的焦点，重建后让连续撤销和重做仍能收到按键。
        let focus = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
        let focused = old.iter().position(|w| w.hwnd().0 == focus);
        // 新窗口就绪后再释放旧窗口，避免切换显示器时桌面短暂留白。
        self.refresh()?;
        drop(old);
        if let Some(index) = focused
            && !self.hidden
        {
            let windows = self.windows.borrow();
            if let Some(win) = windows.get(index).or_else(|| windows.first()) {
                // SAFETY: 仅为之前有焦点的分组恢复输入。
                unsafe {
                    SetForegroundWindow(win.hwnd().0);
                }
            }
        }
        self.save_layout();
        Ok(())
    }
    fn apply_settings(&self) {
        i18n::set_language(&self.config.settings.lang);
        tray::update(self.hwnd, self.hidden);
        self.theme();
    }
    fn theme(&self) {
        let s = &self.config.settings;
        theme::enable_native_dark_menus(
            theme::resolve_palette(s.theme_mode, s.fence_opacity).is_dark,
        );
        for win in self.windows.borrow().iter() {
            win.set_settings(s.clone());
        }
    }
    fn toggle_quick_hide(&mut self) {
        self.hidden = !self.hidden;
        for w in self.windows.borrow().iter() {
            w.quick_show(!self.hidden);
        }
        if !self.hidden {
            self.arrange_fences(host::is_desktop_raised());
        }
        tray::update(self.hwnd, self.hidden);
    }
    fn bind_inputs(&mut self) {
        let hwnd = self.hwnd;
        let owner = windows::Win32::Foundation::HWND(hwnd);
        hooks::unregister_hotkey(owner, 1);
        hooks::unregister_hotkey(owner, hooks::SEARCH_ID);
        let s = &self.config.settings;
        self.active_hotkeys.hide =
            hooks::register_hotkey(owner, 1, s.hotkey_modifiers, s.hotkey_key);
        if !self.active_hotkeys.hide {
            log("隐藏快捷键注册失败");
        }
        self.active_hotkeys.search = hooks::register_hotkey(
            owner,
            hooks::SEARCH_ID,
            s.search_hotkey_modifiers,
            s.search_hotkey_key,
        );
        if !self.active_hotkeys.search {
            log("快速搜索快捷键注册失败");
        }
        self.sync_mouse_hook();
    }
    fn sync_mouse_hook(&mut self) {
        if !self.config.settings.double_click_hide {
            self.mouse_hook = None;
        } else if self.mouse_hook.is_none() {
            let hook = hooks::MouseHook::install(self.hwnd);
            if hook.is_none() {
                log("桌面双击钩子安装失败");
            }
            self.mouse_hook = hook;
        }
    }
    fn reset_dirs(&mut self) {
        self.dirs = self
            .config
            .portals
            .iter()
            .map(|p| PathBuf::from(&p.dir))
            .collect();
    }
    fn history(&mut self, redo: bool) -> io::Result<()> {
        let mut state = (self.config.clone(), self.revision);
        let changed = if redo {
            self.undo.redo(&mut state)
        } else {
            self.undo.undo(&mut state)
        };
        if !changed {
            return Ok(());
        }
        let imported = state.1.imports != self.revision.imports;
        // 跨清空操作只恢复常用记录，保留当前设置和桌面窗口。
        if !imported && state.1.clears != self.revision.clears {
            self.revision = state.1;
            self.config.usage = state.0.usage;
            self.save_usage_and_refresh();
            return Ok(());
        }
        if !imported {
            state.0.settings = self.config.settings.clone();
            state.0.usage = std::mem::take(&mut self.config.usage);
        }
        (self.config, self.revision) = state;
        self.search = None;
        self.reset_dirs();
        self.rebuild()?;
        if imported {
            self.apply_settings();
            self.sync_desktop();
            self.bind_inputs();
        }
        Ok(())
    }
    fn capture_layout(&self, label: &str) -> io::Result<()> {
        let path = config_dir().join("snapshots.json");
        let result = save_snapshot(&path, label, &self.config);
        if let Err(e) = &result {
            self.message(
                &format!(
                    "{} {e}",
                    t("保存布局快照失败", "Failed to save layout snapshot")
                ),
                MB_ICONERROR,
            );
        }
        result
    }

    fn import(&mut self, path: &Path) -> io::Result<()> {
        let config = parse_import_bytes(&fs::read(path)?)?;
        self.capture_layout(t("导入配置前", "Before import"))?;
        self.replace_config(config, true)
    }

    fn replace_config(&mut self, config: Config, imported: bool) -> io::Result<()> {
        let before = std::mem::replace(&mut self.config, config);
        let dirs = std::mem::take(&mut self.dirs);
        self.reset_dirs();
        // 保留旧窗口直到新窗口和配置都就绪，失败时恢复现场。
        let old = self.windows.take();
        let generation = self.generation;
        let desktop = std::mem::take(&mut self.desktop);
        self.generation += 1;
        if let Err(e) = self
            .refresh_windows()
            .and_then(|_| save_to_path(&self.path, &self.config))
        {
            drop(self.windows.replace(old));
            // 回滚后下次重建会复用失败的代次，先清除临时窗口留下的操作。
            QUEUE.with_borrow_mut(|queue| {
                queue.retain(|a| match a {
                    Action::Fence(_, FenceEvent::DeviceLost) => true,
                    Action::Fence(g, _) => *g != self.generation,
                    _ => true,
                });
            });
            self.generation = generation;
            self.desktop = desktop;
            self.config = before;
            self.dirs = dirs;
            return Err(e);
        }
        self.save_topology();
        self.sync_watcher(true);
        drop(old);
        self.search = None;
        self.undo.push((before, self.revision));
        if imported {
            self.revision.imports += 1;
            self.apply_settings();
            self.sync_desktop();
            self.bind_inputs();
        }
        Ok(())
    }
    fn edit(&mut self, change: impl FnOnce(&mut Config)) -> io::Result<()> {
        let before = self.config.clone();
        change(&mut self.config);
        if before != self.config {
            self.undo.push((before, self.revision));
            self.refresh()?;
            self.save_layout();
        }
        Ok(())
    }
    fn edit_item(
        &mut self,
        path: &Path,
        change: impl FnOnce(&mut Config, &str) -> bool,
    ) -> io::Result<()> {
        let before = self.config.clone();
        if change(&mut self.config, &path.to_string_lossy()) {
            self.undo.push((before, self.revision));
            let key = path_key(path);
            self.cache.borrow_mut().invalidate(&key);
            self.save();
            if let Some(item) = self
                .config
                .items
                .iter()
                .find(|i| groups::key(&i.path) == key)
            {
                let icon = groups::custom_icon_for(&self.config, &key);
                for win in self.windows.borrow().iter() {
                    win.update_item(path, &item.name, icon);
                }
            }
            self.refresh_search();
        }
        Ok(())
    }
    fn add_files(&mut self, id: usize, paths: Vec<PathBuf>) -> io::Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        self.edit(|c| {
            let paths = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            groups::attach_files(c, id, &paths);
        })
    }
    fn record_geometry(&mut self, id: usize, bounds: FenceBounds, rolled_up: bool) {
        let n = self.config.groups.len();
        let before = self.config.clone();
        if let Some(g) = self.config.groups.get_mut(id) {
            g.bounds = Some(bounds);
            g.collapsed = rolled_up;
        } else if let Some(p) = id
            .checked_sub(n)
            .and_then(|i| self.config.portals.get_mut(i))
        {
            p.bounds = Some(bounds);
            p.collapsed = rolled_up;
        }
        if before != self.config {
            self.undo.push((before, self.revision));
            self.save_layout();
        }
    }

    fn fold_all(&mut self, rolled_up: bool) {
        let before = self.config.clone();
        for group in &mut self.config.groups {
            group.collapsed = rolled_up && !group.frameless;
        }
        for portal in &mut self.config.portals {
            portal.collapsed = rolled_up;
        }
        for window in self.windows.borrow().iter() {
            window.set_rolled_up(rolled_up);
        }
        if before != self.config {
            self.undo.push((before, self.revision));
            self.save_layout();
        }
    }

    fn event(&mut self, event: FenceEvent) -> io::Result<()> {
        use FenceEvent::*;
        let n = self.config.groups.len();
        match event {
            OpenSettings => queue(Action::OpenSettings),
            DeviceLost => self.device_lost = true,
            FocusSibling { id, reverse } => {
                let windows = self.windows.borrow();
                let len = windows.len();
                if id >= len {
                    return Ok(());
                }
                for step in 1..len {
                    let offset = if reverse { len - step } else { step };
                    let Some(target) = windows.get((id + offset) % len) else {
                        continue;
                    };
                    // SAFETY: 窗口列表在本线程持有有效句柄。
                    if unsafe { IsWindowVisible(target.hwnd().0) } != 0 {
                        target.focus();
                        break;
                    }
                }
            }
            PruneOffline(id) => {
                if id < n {
                    let Some(paths) = self.windows.borrow().get(id).map(|w| w.offline_paths())
                    else {
                        return Ok(());
                    };
                    self.edit(|c| {
                        groups::prune_paths_from_group(c, id, &paths);
                    })?;
                }
            }
            ReorderItems {
                id,
                paths,
                target_path,
            } => self.edit(|c| {
                groups::reorder_in_group(c, id, &paths, &target_path);
            })?,
            MoveItemsToGroup {
                from_id,
                paths,
                target_group_idx,
            } => {
                if from_id < n && target_group_idx != from_id {
                    self.edit(|c| {
                        groups::move_to_group(c, target_group_idx, &paths);
                    })?;
                }
            }
            MoveItemsToNewGroup { from_id, paths } => {
                if from_id >= n || paths.is_empty() {
                    return Ok(());
                }
                let Some(owner) = self.windows.borrow().get(from_id).map(|w| w.hwnd()) else {
                    return Ok(());
                };
                let settings = &self.config.settings;
                let mode = settings.theme_mode;
                let mut initial = format!("{} {}", t("新分组", "New Group"), n);
                while let Some(value) = dialog::prompt_text(
                    owner,
                    i18n::new_group_and_move(),
                    t("输入分组名称", "Enter a group name"),
                    &initial,
                    mode,
                ) {
                    let name = value.trim();
                    if name.is_empty() || self.config.groups.iter().any(|g| g.name == name) {
                        self.message(
                            t(
                                "请输入非空且未使用的分组名称。",
                                "Enter a nonempty, unused group name.",
                            ),
                            MB_ICONWARNING,
                        );
                        initial = value;
                        continue;
                    }
                    self.undo.push((self.config.clone(), self.revision));
                    self.config.groups.push(groups::new_group(name.to_owned()));
                    groups::move_to_group(&mut self.config, n, &paths);
                    self.rebuild()?;
                    break;
                }
            }
            MoveItemsToPoint {
                from_id,
                paths,
                screen_x,
                screen_y,
            } => {
                // SAFETY: 屏幕坐标命中最上方的真实窗口，排除入口和外部窗口。
                let hit = unsafe {
                    WindowFromPoint(POINT {
                        x: screen_x,
                        y: screen_y,
                    })
                };
                let target = self
                    .windows
                    .borrow()
                    .iter()
                    .take(n)
                    .position(|w| w.hwnd().0 == hit);
                if let Some(id) = target
                    && id != from_id
                    && from_id < n
                {
                    self.edit(|c| {
                        groups::move_to_group(c, id, &paths);
                    })?;
                }
            }
            FoldAll(rolled_up) => self.fold_all(rolled_up),
            Undo => self.history(false)?,
            Redo => self.history(true)?,
            RenameItem(id, path) => {
                let Some(label) = self
                    .windows
                    .borrow()
                    .get(id)
                    .and_then(|w| w.item_label(&path))
                else {
                    return Ok(());
                };
                let Some(owner) = self.windows.borrow().get(id).map(|w| w.hwnd()) else {
                    return Ok(());
                };
                let s = &self.config.settings;
                let mode = s.theme_mode;
                if let Some(name) = dialog::prompt_text(
                    owner,
                    t("重命名", "Rename"),
                    t("输入新名称", "Enter a new name"),
                    &label,
                    mode,
                ) {
                    self.edit_item(&path, |c, p| groups::set_item_name(c, p, name))?;
                }
            }
            ChangeIcon(id, path) => {
                let Some(owner) = self.windows.borrow().get(id).map(|w| w.hwnd()) else {
                    return Ok(());
                };
                if let Some(ico) = dialog::pick_ico_file(owner, t("更换图标", "Change Icon")) {
                    self.edit_item(&path, |c, p| {
                        groups::set_item_icon(c, p, Some(ico.to_string_lossy().into_owned()))
                    })?;
                }
            }
            ResetIcon(path) => self.edit_item(&path, |c, p| groups::set_item_icon(c, p, None))?,
            Rename(id) | Rules(id) => {
                let rules = matches!(event, Rules(_));
                let default = groups::fallback_index(&self.config) == Some(id);
                let (title, prompt, initial) = if rules {
                    let Some(group) = self.config.groups.get(id).filter(|_| !default) else {
                        return Ok(());
                    };
                    (
                        t("自动归组规则", "Auto-grouping rules"),
                        t(
                            "扩展名或关键词，用逗号分隔（如 .pdf, 会议）",
                            "Extensions or keywords, e.g. .pdf, meeting",
                        ),
                        group.rules.join(", "),
                    )
                } else {
                    (
                        t("重命名分组", "Rename fence"),
                        t("输入新名称", "Enter a new name"),
                        if let Some(g) = self.config.groups.get(id) {
                            g.name.clone()
                        } else if let Some(p) =
                            id.checked_sub(n).and_then(|i| self.config.portals.get(i))
                        {
                            p.name.clone()
                        } else {
                            return Ok(());
                        },
                    )
                };
                let settings = &self.config.settings;
                let mode = settings.theme_mode;
                let Some(owner) = self.windows.borrow().get(id).map(|w| w.hwnd()) else {
                    return Ok(());
                };
                if let Some(value) = dialog::prompt_text(owner, title, prompt, &initial, mode) {
                    let name = value.trim();
                    self.edit(|c| {
                        if rules {
                            let Some(g) = c.groups.get_mut(id) else {
                                return;
                            };
                            g.rules = name
                                .split([',', '，', ';', '；'])
                                .map(str::trim)
                                .filter(|v| !v.is_empty())
                                .map(String::from)
                                .collect();
                        } else if !name.is_empty() {
                            if let Some(p) = id.checked_sub(n).and_then(|i| c.portals.get_mut(i)) {
                                p.name = name.into();
                            } else if !c.groups.iter().any(|g| g.name == name)
                                && let Some(g) = c.groups.get_mut(id)
                            {
                                g.fallback = default;
                                g.name = name.into();
                            }
                        }
                    })?;
                }
            }
            Accent(id, key) => self.edit(|c| {
                let color = key.map(String::from);
                if let Some(g) = c.groups.get_mut(id) {
                    g.color = color;
                } else if let Some(p) = id.checked_sub(n).and_then(|i| c.portals.get_mut(i)) {
                    p.color = color;
                }
            })?,
            Sort(id, mode) => self.edit(|c| {
                use crate::model::rules::SortMode::*;
                if id < n {
                    if let Some(&sort) = [Name, Extension, Usage].get(mode) {
                        groups::sort_group_items(c, id, sort);
                    }
                } else if let Some(p) = id.checked_sub(n).and_then(|i| c.portals.get_mut(i))
                    && let Some(&sort) = ["folder", "name", "time"].get(mode)
                {
                    p.sort = sort.into();
                }
            })?,
            OpenItem(p) => self.launch([p], shell::open_item),
            OpenItems(paths) => {
                self.launch(paths.into_iter().take(MAX_BATCH_OPEN), shell::open_item)
            }
            RunAsAdmin(p) => self.launch([p], shell::run_as_admin),
            RevealInExplorer(p) => {
                shell::reveal_in_explorer(&p);
            }
            ShowProperties(p) => {
                shell::show_properties(&p);
            }
            CopyPaths(paths) => {
                shell::copy_paths_to_clipboard(&paths);
            }
            SetBackdrop(id, backdrop) => {
                let before = self.config.clone();
                if let Some(g) = self.config.groups.get_mut(id) {
                    g.backdrop = backdrop;
                } else if let Some(p) = id
                    .checked_sub(n)
                    .and_then(|i| self.config.portals.get_mut(i))
                {
                    p.backdrop = backdrop;
                }
                if before != self.config {
                    self.undo.push((before, self.revision));
                    if let Some(window) = self.windows.borrow().get(id) {
                        window.set_backdrop(backdrop);
                    }
                    self.save();
                }
            }
            SetAlwaysOnTop(id, pinned) => {
                let before = self.config.clone();
                if let Some(g) = self.config.groups.get_mut(id) {
                    g.always_on_top = pinned;
                } else if let Some(p) = id
                    .checked_sub(n)
                    .and_then(|i| self.config.portals.get_mut(i))
                {
                    p.always_on_top = pinned;
                }
                if before != self.config {
                    self.undo.push((before, self.revision));
                    if let Some(window) = self.windows.borrow().get(id) {
                        window.set_always_on_top(pinned);
                    }
                    self.save();
                }
            }
            SetOpacity(id, opacity) => {
                let before = self.config.clone();
                if let Some(g) = self.config.groups.get_mut(id) {
                    g.opacity = opacity;
                } else if let Some(p) = id
                    .checked_sub(n)
                    .and_then(|i| self.config.portals.get_mut(i))
                {
                    p.opacity = opacity;
                }
                if before != self.config {
                    self.undo.push((before, self.revision));
                    if let Some(window) = self.windows.borrow().get(id) {
                        window.set_opacity(opacity);
                    }
                    self.save();
                }
            }
            Geometry {
                id,
                bounds,
                rolled_up,
            } => self.record_geometry(id, bounds, rolled_up),
            MoveToNextMonitor(id) => {
                if self.config.settings.locked {
                    return Ok(());
                }
                let monitors = host::enumerate_monitor_work_areas();
                if monitors.len() < 2 || topology_key(&monitors) != self.topology_key {
                    // 菜单打开期间显示器组合可能改变，等待显示变更事件恢复布局。
                    return Ok(());
                }
                let windows = self.windows.borrow();
                let Some(window) = windows.get(id) else {
                    return Ok(());
                };
                let (area, dpi) = window.current_monitor().map_err(io::Error::other)?;
                let Some(index) = monitors.iter().position(|m| m.0 == area) else {
                    return Ok(());
                };
                let Some(&(next, next_dpi)) = monitors.get(index + 1).or_else(|| monitors.first())
                else {
                    return Ok(());
                };
                let bounds =
                    move_bounds_to_monitor(window.persisted_bounds(), area, dpi, next, next_dpi);
                let rolled_up = window
                    .move_to_monitor(bounds, next_dpi)
                    .map_err(io::Error::other)?;
                drop(windows);
                self.record_geometry(id, bounds, rolled_up);
            }
            FitToContent(id) => {
                if self.config.settings.locked {
                    return Ok(());
                }
                let bounds = {
                    let windows = self.windows.borrow();
                    let Some(window) = windows.get(id) else {
                        return Ok(());
                    };
                    window.fit_to_content().map_err(io::Error::other)?
                };
                self.record_geometry(id, bounds, false);
            }
            DeleteItems(id, paths, permanent) => {
                let (mut missing, existing): (Vec<_>, Vec<_>) = paths
                    .into_iter()
                    .partition(|p| matches!(p.try_exists(), Ok(false)));
                if !existing.is_empty() {
                    shell::delete_to_recycle_bin(
                        windows::Win32::Foundation::HWND(self.hwnd),
                        &existing,
                        permanent,
                    );
                    // 取消或失败时可能已删除部分文件，无法确认的路径保留引用。
                    missing.extend(
                        existing
                            .into_iter()
                            .filter(|p| matches!(p.try_exists(), Ok(false))),
                    );
                }
                if !missing.is_empty() {
                    if id < n {
                        for p in missing {
                            groups::remove(&mut self.config, &p.to_string_lossy(), false);
                        }
                        self.save();
                    }
                    self.refresh()?;
                }
            }
            DropToDesktop(id, paths, (x, y)) => {
                if id < n {
                    if self.config.settings.locked || paths.is_empty() {
                        return Ok(());
                    }
                    let paths = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect::<Vec<_>>();
                    let before = self.config.clone();
                    let monitor = host::work_area_at_point(x, y);
                    if groups::detach_to_desktop(&mut self.config, id, &paths, (x, y), monitor) {
                        let moved = before
                            .groups
                            .get(id)
                            .is_some_and(|g| g.frameless && g.paths.len() == 1)
                            && before.groups.len() == self.config.groups.len();
                        self.undo.push((before, self.revision));
                        let positioned = moved
                            && self
                                .config
                                .groups
                                .get(id)
                                .and_then(|g| g.bounds)
                                .is_some_and(|bounds| {
                                    self.windows.borrow().get(id).is_some_and(|w| {
                                        w.move_to_monitor(bounds, monitor.1).is_ok()
                                    })
                                });
                        if positioned {
                            self.save_layout();
                        } else {
                            self.rebuild()?;
                        }
                    }
                } else if id - n < self.config.portals.len() && !paths.is_empty() {
                    shell::copy_files_to_desktop(
                        windows::Win32::Foundation::HWND(self.hwnd),
                        &paths,
                    );
                    self.refresh()?;
                }
            }
            RemoveItems(id, paths) if id < n => {
                self.undo.push((self.config.clone(), self.revision));
                for p in paths {
                    groups::remove(
                        &mut self.config,
                        &p.to_string_lossy(),
                        self.desktop.contains(&path_key(&p)),
                    );
                }
                self.save();
                self.refresh()?;
            }
            AddFiles(id) if id < n => {
                let Some(owner) = self.windows.borrow().get(id).map(|w| w.hwnd()) else {
                    return Ok(());
                };
                self.add_files(id, dialog::pick_files(owner, i18n::add_files()))?;
            }
            Dropped(id, paths) if id < n => self.add_files(id, paths)?,
            AddFiles(..) | Dropped(..) | RemoveItems(..) => {}
            Delete(id) => {
                let before = self.config.clone();
                if let Some(i) = id.checked_sub(n) {
                    if self.config.portals.get(i).is_none() || self.dirs.get(i).is_none() {
                        return Ok(());
                    }
                    self.config.portals.remove(i);
                    self.dirs.remove(i);
                } else {
                    self.config.groups.remove(id);
                }
                self.undo.push((before, self.revision));
                self.rebuild()?;
            }
            EnterDirectory(id, path) => {
                let Some(i) = id.checked_sub(n) else {
                    return Ok(());
                };
                if let Some(dir) = self.dirs.get_mut(i)
                    && self.config.portals.get(i).is_some()
                    && path.parent() == Some(dir.as_path())
                {
                    *dir = path;
                    self.refresh_portal(i)?;
                }
            }
            OpenPortalFolder(id) => {
                if let Some(dir) = id.checked_sub(n).and_then(|i| self.dirs.get(i)) {
                    shell::open_item(dir);
                }
            }
            GoRoot(id) | GoUp(id) => {
                let Some(i) = id.checked_sub(n) else {
                    return Ok(());
                };
                let Some((portal, dir)) = self.config.portals.get(i).zip(self.dirs.get_mut(i))
                else {
                    return Ok(());
                };
                if matches!(event, GoRoot(_)) {
                    *dir = PathBuf::from(&portal.dir);
                } else if *dir == Path::new(&portal.dir) || !dir.pop() {
                    return Ok(());
                }
                self.refresh_portal(i)?;
            }
            Refresh(id) => {
                if let Some(i) = id.checked_sub(n) {
                    self.refresh_portal(i)?
                } else {
                    self.refresh()?
                }
            }
            ThemeChanged(_) => {
                let s = &self.config.settings;
                theme::enable_native_dark_menus(
                    theme::resolve_palette(s.theme_mode, s.fence_opacity).is_dark,
                );
            }
        }
        Ok(())
    }
    fn save_usage_and_refresh(&mut self) {
        self.save();
        self.refresh_search();
    }

    fn launch(&mut self, paths: impl IntoIterator<Item = PathBuf>, open: fn(&Path) -> bool) {
        let mut changed = false;
        for p in paths {
            if !open(&p) {
                continue;
            }
            let usage = self.config.usage.entry(path_key(&p)).or_default();
            usage.count = usage.count.saturating_add(1);
            usage.last_used = unix_now();
            changed = true;
        }
        if changed {
            self.save();
        }
    }
    fn message(&self, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
        // SAFETY: 同步消息框返回前控制器及宽字符串均有效。
        unsafe {
            MessageBoxW(
                self.dialog_owner(),
                to_wide(text).as_ptr(),
                to_wide("LiteFences").as_ptr(),
                style,
            )
        }
    }

    fn change_hotkey(&mut self, search: bool, dialog_owner: HWND) {
        let owner = windows::Win32::Foundation::HWND(self.hwnd);
        let s = &self.config.settings;
        let hide_keys = (s.hotkey_modifiers, s.hotkey_key);
        let search_keys = (s.search_hotkey_modifiers, s.search_hotkey_key);
        let (id, title, old, other, active) = if search {
            (
                hooks::SEARCH_ID,
                i18n::search_hotkey_title(),
                search_keys,
                hide_keys,
                &mut self.active_hotkeys.search,
            )
        } else {
            (
                1,
                t("修改隐藏快捷键", "Change Quick-Hide Hotkey"),
                hide_keys,
                search_keys,
                &mut self.active_hotkeys.hide,
            )
        };
        let mode = s.theme_mode;
        let Some(keys) = dialog::prompt_hotkey(
            windows::Win32::Foundation::HWND(dialog_owner),
            owner,
            title,
            old.0,
            old.1,
            mode,
        ) else {
            return;
        };
        if keys == other {
            self.message(
                t(
                    "搜索和隐藏快捷键不能相同。",
                    "Quick Search and Quick Hide must use different hotkeys.",
                ),
                MB_ICONWARNING,
            );
            return;
        }
        if keys == old && *active {
            return;
        }
        hooks::unregister_hotkey(owner, id);
        let error = if hooks::register_hotkey(owner, id, keys.0, keys.1) {
            let mut updated = self.config.clone();
            let s = &mut updated.settings;
            if search {
                (s.search_hotkey_modifiers, s.search_hotkey_key) = keys;
            } else {
                (s.hotkey_modifiers, s.hotkey_key) = keys;
            }
            let Err(e) = save_to_path(&self.path, &updated) else {
                self.config.settings = updated.settings;
                *active = true;
                return;
            };
            log(&format!("保存快捷键失败 {e}"));
            hooks::unregister_hotkey(owner, id);
            t(
                "无法保存快捷键设置。",
                "Could not save the hotkey settings.",
            )
        } else {
            t(
                "快捷键已被占用或不可用，请尝试其他组合。",
                "This hotkey is unavailable. Try another combination.",
            )
        };
        *active = hooks::register_hotkey(owner, id, old.0, old.1);
        if !*active {
            self.message(
                t(
                    "修改失败，原快捷键也无法注册。请重新设置。",
                    "Could not change or restore the hotkey. Choose another combination.",
                ),
                MB_ICONWARNING,
            );
        } else {
            self.message(error, MB_ICONWARNING);
        }
    }

    fn update_result(&mut self) {
        let Some(result) = self
            .update_check
            .as_ref()
            .and_then(update::PendingCheck::result)
        else {
            return;
        };
        self.update_check = None;
        let Some(release) = result.release else {
            let message = t(
                "无法从 GitHub 获取版本信息，请检查网络或稍后重试。",
                "Could not reach GitHub Releases. Check your connection or try again later.",
            );
            if result.silent {
                log(message);
            } else {
                self.message(message, MB_ICONWARNING);
            }
            return;
        };
        let tag = &release.tag_name;
        let current = env!("CARGO_PKG_VERSION");
        if crate::model::version::is_newer_version(current, tag) {
            if let Some(url) = release.msi_download_url() {
                if self.update_download.is_none()
                    && self.message(
                        &i18n::update_prompt(tag, current),
                        MB_YESNO | MB_ICONINFORMATION,
                    ) == IDYES
                {
                    let download =
                        update::download_installer(self.hwnd, url.to_owned(), tag.clone());
                    self.update_download = Some((download, release.html_url));
                }
            } else {
                self.offer_release_page(
                    &release.html_url,
                    t(
                        &format!("发现新版本 {tag}，是否打开 GitHub 发布页？"),
                        &format!("Version {tag} is available. Open the GitHub release page?"),
                    ),
                );
            }
        } else {
            let message = t("已是最新版本", "Already up to date");
            if result.silent {
                log(message);
            } else {
                self.message(message, MB_ICONINFORMATION);
            }
        }
    }

    fn offer_release_page(&self, url: &str, prompt: &str) {
        if self.message(prompt, MB_YESNO | MB_ICONINFORMATION) == IDYES && !shell::open_url(url) {
            self.message(
                t("无法打开发布页。", "Could not open the release page."),
                MB_ICONWARNING,
            );
        }
    }

    fn sync_desktop(&self) {
        host::toggle_native_desktop_icons(self.config.settings.takeover_desktop, &self.flag);
    }
    fn arrange_fences(&self, above_desktop: bool) {
        if self.hidden {
            return;
        }
        // ShowWindow 可能同步分发消息，先释放窗口列表借用。
        let hwnds: Vec<_> = self
            .windows
            .borrow()
            .iter()
            .map(FenceWindow::hwnd)
            .collect();
        host::arrange_desktop_fences(&hwnds, above_desktop);
    }
    fn pin_visible(&self) {
        if !self.hidden {
            for w in self.windows.borrow().iter() {
                w.show(true);
            }
        }
    }
    fn process(&mut self, a: Action) -> io::Result<bool> {
        match a {
            Action::UpdateResult => self.update_result(),
            Action::UpdateDownloaded => {
                let Some((rx, page)) = &self.update_download else {
                    return Ok(true);
                };
                let Ok(download) = rx.try_recv() else {
                    return Ok(true);
                };
                let result = download
                    .map_err(io::Error::other)
                    .and_then(|msi| update::launch_msi_upgrade(&msi, &env::current_exe()?));
                let Err(error) = result else {
                    return Ok(false);
                };
                log(&format!("自动更新失败 {error}"));
                self.offer_release_page(
                    page,
                    t(
                        "下载失败或无法启动安装程序，是否打开 GitHub 发布页？",
                        "Could not download or launch the installer. Open the GitHub release page?",
                    ),
                );
                self.update_download = None;
            }
            Action::SaveIcons => {
                self.save_pending = false;
                self.save_icons();
            }
            Action::RetryDevice => self.retry_pending = false,
            Action::SearchHotkey | Action::ToggleHotkey
                if self.config.settings.ignore_fullscreen && host::is_foreground_fullscreen() => {}
            Action::SearchHotkey | Action::Search => {
                self.search = None;
                self.search = Some(QuickSearch::show(
                    self.shared.clone(),
                    self.icon_loader(),
                    Rc::new(|event| queue(Action::SearchEvent(event))),
                    &self.config,
                    &self.windows.borrow(),
                )?);
            }
            Action::SearchEvent(event) => self.event(event)?,
            Action::DisplayChanged => {
                let monitors = host::enumerate_monitor_work_areas();
                let new_key = topology_key(&monitors);
                if new_key != self.topology_key && !new_key.is_empty() {
                    let now = unix_now();
                    if !self.topology_key.is_empty() {
                        self.topologies
                            .record(self.topology_key.clone(), now, &self.config);
                    }
                    self.monitors = monitors;
                    self.topology_key = new_key;
                    self.topologies
                        .apply(&self.topology_key, now, &mut self.config);
                    // 重建时用同一批工作区校正所有窗口，包括新加入的分组和入口。
                    self.rebuild()?;
                }
            }
            Action::Resume | Action::DevicesChanged => {
                if matches!(a, Action::Resume) {
                    self.sync_desktop();
                    self.pin_visible();
                }
                // 盘符未变时原来的目录监听句柄也可能已失效。
                self.watcher = None;
                queue(Action::DesktopChanged);
            }
            Action::DesktopChanged => self.refresh()?,
            Action::History(redo) => self.history(redo)?,
            Action::Menu => return self.menu(),
            Action::Quit => return Ok(false),
            // 分组重建后搜索窗仍共享同一设备，设备通知不受分组代次限制。
            Action::Fence(_, FenceEvent::DeviceLost) => self.event(FenceEvent::DeviceLost)?,
            Action::Fence(g, e) if g == self.generation => self.event(e)?,
            Action::Fence(..) => {}
            Action::DesktopDoubleClick => {
                if self.config.settings.double_click_hide {
                    self.toggle_quick_hide();
                }
            }
            Action::Check(x, y) => hooks::check_desktop(self.hwnd, x, y),
            Action::OpenSettings => self.open_settings()?,
            Action::Settings(action) => self.settings_action(action)?,
            Action::DesktopRaised => {
                if host::is_desktop_raised() {
                    self.arrange_fences(true);
                }
                // 前台通知可能早于 WorkerW 抬升，即使首次未命中也复查。
                self.desktop_settle_remaining = 2;
                // SAFETY: 控制器存活，相同编号重置一次性定时器。
                unsafe {
                    SetTimer(self.hwnd, DESKTOP_SETTLE_TIMER, 60, None);
                }
            }
            Action::DesktopSettled if self.desktop_settle_remaining > 0 => {
                self.desktop_settle_remaining -= 1;
                if host::is_desktop_raised() {
                    self.arrange_fences(true);
                }
                if self.desktop_settle_remaining > 0 {
                    // SAFETY: 控制器已取消首个定时器，再等待动画稳定。
                    unsafe {
                        SetTimer(self.hwnd, DESKTOP_SETTLE_TIMER, 160, None);
                    }
                }
            }
            Action::AppForeground if !host::is_desktop_raised() => {
                self.desktop_settle_remaining = 0;
                // SAFETY: 仅取消当前控制器的桌面定时器。
                unsafe {
                    KillTimer(self.hwnd, DESKTOP_SETTLE_TIMER);
                }
                self.arrange_fences(false);
            }
            Action::DesktopSettled | Action::AppForeground => {}
            Action::ToggleHotkey => {
                if !self.hidden
                    && self
                        .windows
                        .borrow()
                        .iter()
                        .any(|w| w.obscured_by_desktop())
                {
                    self.arrange_fences(true);
                } else {
                    self.toggle_quick_hide();
                }
            }
            Action::Theme => {
                self.theme();
                self.refresh_search();
            }
            Action::Restart => {
                tray::update(self.hwnd, self.hidden);
                self.sync_desktop();
                if self.windows.borrow().iter().any(|w| !w.is_alive()) {
                    self.rebuild()?;
                }
                self.pin_visible();
            }
        }
        Ok(true)
    }
}
fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn save_snapshot(path: &Path, label: &str, config: &Config) -> io::Result<()> {
    let mut store = SnapshotStore::load_from_path(path)?;

    let mut local = SYSTEMTIME::default();
    // SAFETY: 输出指针指向有效的本地时间结构。
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut local) };
    let name = format!(
        "{label}  {:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    );
    let now = unix_now();
    store.capture(name, now, config);
    store.save_to_path(path)
}

fn reset_layout(path: &Path, config: &mut Config) -> io::Result<()> {
    let (area, dpi) = host::primary_work_area();
    if area.width <= 0 || area.height <= 0 {
        return Err(io::Error::other(t(
            "没有可用桌面工作区",
            "No desktop work area available",
        )));
    }
    save_snapshot(
        &path.with_file_name("snapshots.json"),
        t("重置布局前", "Before layout reset"),
        config,
    )?;
    let fallback = groups::ensure_fallback(config);
    // 枚举会补录桌面项目，重置布局只保存窗口位置。
    let items = App::items(&mut config.clone(), &mut HashSet::new(), fallback);
    let counts: Vec<_> = items
        .iter()
        .map(Vec::len)
        .chain(
            config
                .portals
                .iter()
                .map(|p| shell::enumerate_folder_entries(Path::new(&p.dir), usize::MAX).len()),
        )
        .collect();
    groups::reset_layout(config, area, dpi, &counts);
    save_to_path(path, config)
}

pub fn run(reset: bool) -> io::Result<()> {
    let path = config_dir().join("config.json");
    let mut config = load_from_path(&path)?;
    i18n::set_language(&config.settings.lang);
    if reset {
        reset_layout(&path, &mut config)?;
    }
    let controller = Controller::create()?;
    let hwnd = controller.0;
    let monitors = host::enumerate_monitor_work_areas();
    let mut app = App {
        topology_key: topology_key(&monitors),
        monitors,
        topologies: TopologyStore::load_from_path(&path.with_file_name("topologies.json")),
        settings_window: None,
        search: None,
        cache: Rc::new(RefCell::new(IconCache::load(
            &config_dir().join("icons.bin"),
        ))),
        desktop_settle_remaining: 0,
        update_download: None,
        update_check: None,
        save_pending: false,
        device_lost: false,
        retry_pending: false,
        hwnd,
        path,
        flag: config_dir().join("icons.hidden"),
        hidden: false,
        shared: Rc::new(D2dShared::new().map_err(io::Error::other)?),
        windows: Default::default(),
        generation: 0,
        desktop: Default::default(),
        watcher: None,
        watched_dirs: Vec::new(),
        dirs: config
            .portals
            .iter()
            .map(|p| PathBuf::from(&p.dir))
            .collect(),
        config,
        active_hotkeys: hooks::ActiveHotkeys::default(),
        mouse_hook: None,
        revision: Revision::default(),
        undo: UndoStack::new(20),
    };
    let initial = app.config.clone();
    if !reset {
        app.topologies
            .apply(&app.topology_key, unix_now(), &mut app.config);
    }
    app.refresh()?;
    if app.config != initial {
        app.save();
    }
    app.save_topology();
    drop(initial);
    app.theme();
    if !tray::update(hwnd, false) {
        return Err(io::Error::other("无法创建托盘图标"));
    }
    if env::var_os("LITEFENCES_DESKTOP_LOG_DIR").is_none() {
        tray::migrate_autostart();
    }
    let desktop_hook = hooks::DesktopHook::install(hwnd);
    if desktop_hook.is_none() {
        log("无法监听桌面前台变化，仍可使用快捷键恢复分区");
    }
    app.bind_inputs();
    app.sync_desktop();
    app.maintenance();
    if app.config.settings.check_updates {
        app.update_check = Some(update::check(hwnd, true));
    }
    let mut msg = MSG::default();
    let mut pending_desktop = false;
    'pump: loop {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        // SAFETY: 当前线程处理全部窗口，消息存储覆盖整个分派过程。
        if unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } <= 0 {
            break;
        }
        let mut handled = false;
        let mut editing = false;
        if let Some(search) = app.search.as_mut().filter(|s| s.visible()) {
            editing = search.owns_edit(&msg);
            match search.handle(&msg) {
                Ok(value) => handled = value,
                Err(e) => log(&format!("快速搜索失败 {e}")),
            }
        }
        if !editing
            && msg.message == WM_KEYDOWN
            && matches!(msg.wParam, 0x59 | 0x5a)
            && !app.windows.borrow().iter().any(|win| win.hwnd().0 == msg.hwnd)
            // SAFETY: 查询本线程当前按键状态。
            && unsafe { GetKeyState(VK_CONTROL as i32) } < 0
        {
            // SAFETY: 查询本线程当前按键状态。
            let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
            queue(Action::History(msg.wParam == 0x59 || shift));
        } else if !handled {
            // SAFETY: 原样分派刚取出的消息。
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if app.search.as_ref().is_some_and(|s| !s.visible()) {
            app.search = None;
        }
        // 拖动期间推迟刷新，避免替换鼠标捕获中的图标。
        // SAFETY: 只查询当前线程的捕获窗口。
        let captured = unsafe { !GetCapture().is_null() };
        if pending_desktop && !captured {
            pending_desktop = false;
            queue(Action::DesktopChanged);
        }
        let mut sync_settings = false;
        while let Some(action) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            if captured && matches!(action, Action::DesktopChanged) {
                pending_desktop = true;
                continue;
            }
            sync_settings |= !matches!(
                action,
                Action::Settings(SettingsAction::Preview(_))
                    | Action::SaveIcons
                    | Action::DesktopRaised
                    | Action::DesktopSettled
                    | Action::AppForeground
                    | Action::Check(..)
            );
            match app.process(action) {
                Ok(false) => break 'pump,
                Err(e) => log(&e.to_string()),
                _ => {}
            }
        }
        if app
            .settings_window
            .as_ref()
            .is_some_and(SettingsWindow::closed)
        {
            app.settings_window = None;
        }
        if sync_settings && let Some(window) = &app.settings_window {
            window.refresh(app.settings_snapshot());
        }
        app.maintenance();
    }
    let keep = app
        .windows
        .borrow()
        .iter()
        .flat_map(|w| w.search_items().1)
        .map(|item| path_key(&item.path))
        .collect();
    app.cache.borrow_mut().prune(&keep);
    app.save_icons();
    host::toggle_native_desktop_icons(false, &app.flag);
    Ok(())
}
