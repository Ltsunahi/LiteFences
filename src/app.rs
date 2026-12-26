//! 控制器只在外层消息循环处理事件，避免菜单、OLE 等嵌套消息循环重入应用状态。
use crate::{
    model::{config::*, groups, layout, undo::UndoStack},
    win32::{
        d2d::D2dShared, desktop_host as host, fence_window::*, hooks, shell, theme, to_wide, tray,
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
    if let Ok(mut f) = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(dir.join("launcher.log"))
    {
        let _ = writeln!(f, "{message}");
    }
}
enum Action {
    Fence(usize, FenceEvent),
    Toggle,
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
        WM_HOTKEY if w == 1 => queue(Action::Toggle),
        hooks::WM_APP_QUICK_HIDE => queue(Action::Toggle),
        hooks::CHECK_DESKTOP => queue(Action::Check(w as i32, l as i32)),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED | WM_THEMECHANGED => queue(Action::Theme),
        tray::CALLBACK => match l as u32 {
            WM_RBUTTONUP | WM_CONTEXTMENU => queue(Action::Menu),
            WM_LBUTTONUP => queue(Action::Toggle),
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
    0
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
        hooks::unregister_hotkey(windows::Win32::Foundation::HWND(self.0), 1);
        // SAFETY: 控制器由创建线程独占。
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

struct App {
    hwnd: HWND,
    config: Config,
    path: PathBuf,
    flag: PathBuf,
    hidden: bool,
    shared: Rc<D2dShared>,
    windows: Rc<RefCell<Vec<FenceWindow>>>,
    generation: usize,
    dirs: Vec<PathBuf>,
    desktop: HashSet<String>,
    undo: UndoStack<Config>,
}
fn path_key(p: &Path) -> String {
    groups::key(&p.to_string_lossy())
}
impl App {
    fn save(&self) {
        if let Err(e) = save_to_path(&self.path, &self.config) {
            log(&format!("保存配置失败 {e}"));
        }
    }
    fn items(&mut self, fallback: usize) -> Vec<Vec<FenceItem>> {
        let c = &self.config;
        let mut result = vec![vec![]; c.groups.len()];
        let mut entries = shell::enumerate_desktop_entries();
        self.desktop = entries.iter().map(|e| path_key(&e.path)).collect();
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
                .filter(|p| !self.desktop.contains(&groups::key(p)))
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
            result[i].push(FenceItem {
                is_offline: !self.desktop.contains(&k) && !e.path.exists(),
                path: e.path,
                label,
                is_dir: e.is_dir,
            });
        }
        result
    }
    fn refresh(&mut self) -> io::Result<()> {
        let (area, dpi) = host::primary_work_area();
        let fallback = groups::prepare(&mut self.config, area, dpi);
        let items = self.items(fallback);
        for (i, items) in items.into_iter().enumerate() {
            let g = &self.config.groups[i];
            self.display(i, g.name.clone(), g.bounds, g.collapsed, items, false)?;
        }
        for i in 0..self.dirs.len() {
            self.portal(i)?;
        }
        Ok(())
    }
    fn portal(&self, i: usize) -> io::Result<()> {
        let p = &self.config.portals[i];
        let dir = &self.dirs[i];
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
        if let Some(win) = self.windows.borrow().get(id) {
            win.set_items(title, items, can_go_up);
            return Ok(());
        }
        let spec = FenceSpec {
            id,
            title,
            bounds: bounds.ok_or_else(|| io::Error::other("没有可用桌面工作区"))?,
            rolled_up,
            items,
            can_go_up,
            is_portal: id >= self.config.groups.len(),
            accent_override: None,
            settings: self.config.settings.clone(),
        };
        let siblings = Rc::downgrade(&self.windows);
        let generation = self.generation;
        let hwnd = self.hwnd;
        let win = FenceWindow::create(
            self.shared.clone(),
            spec,
            Rc::new(move |e| {
                queue(Action::Fence(generation, e));
                // SAFETY: OLE 拖放可能在 GetMessage 内同步回调，唤醒外层消息循环。
                unsafe {
                    PostMessageW(hwnd, WM_NULL, 0, 0);
                }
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
        drop(old);
        self.refresh()?;
        self.save();
        Ok(())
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
        tray::update(self.hwnd, self.hidden);
    }
    fn event(&mut self, event: FenceEvent) -> io::Result<()> {
        use FenceEvent::*;
        let n = self.config.groups.len();
        match event {
            OpenItem(p) => self.launch(p, shell::open_item),
            RunAsAdmin(p) => self.launch(p, shell::run_as_admin),
            RevealInExplorer(p) => {
                shell::reveal_in_explorer(&p);
            }
            ShowProperties(p) => {
                shell::show_properties(&p);
            }
            CopyPaths(paths) => {
                shell::copy_paths_to_clipboard(&paths);
            }
            Geometry {
                id,
                bounds,
                rolled_up,
            } => {
                if id < n {
                    let g = &mut self.config.groups[id];
                    g.bounds = Some(bounds);
                    g.collapsed = rolled_up;
                } else {
                    let p = &mut self.config.portals[id - n];
                    p.bounds = Some(bounds);
                    p.collapsed = rolled_up;
                }
                self.save();
            }
            RemoveItems(id, paths) if id < n => {
                self.undo.push(self.config.clone());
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
            Dropped(id, paths) if id < n => {
                self.undo.push(self.config.clone());
                for p in paths {
                    groups::attach(&mut self.config, id, p.to_string_lossy().into_owned());
                }
                self.save();
                self.refresh()?;
            }
            Dropped(..) | RemoveItems(..) => {}
            Delete(id) => {
                self.undo.push(self.config.clone());
                if id < n {
                    self.config.groups.remove(id);
                } else {
                    self.config.portals.remove(id - n);
                    self.dirs.remove(id - n);
                }
                self.rebuild()?;
            }
            EnterDirectory(id, path) => {
                let i = id - n;
                if path.parent() == Some(&self.dirs[i]) {
                    self.dirs[i] = path;
                    self.portal(i)?;
                }
            }
            GoUp(id) => {
                let i = id - n;
                if self.dirs[i] != Path::new(&self.config.portals[i].dir) {
                    self.dirs[i].pop();
                    self.portal(i)?;
                }
            }
            Refresh(id) if id >= n => self.portal(id - n)?,
            Refresh(_) => self.refresh()?,
            ThemeChanged(_) => {
                let s = &self.config.settings;
                theme::enable_native_dark_menus(
                    theme::resolve_palette(s.theme_mode, s.fence_opacity).is_dark,
                );
            }
        }
        Ok(())
    }
    fn launch(&mut self, p: PathBuf, open: fn(&Path) -> bool) {
        if open(&p) {
            let usage = self.config.usage.entry(path_key(&p)).or_default();
            usage.count = usage.count.saturating_add(1);
            usage.last_used = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            self.save();
        }
    }
    fn menu(&mut self) -> io::Result<bool> {
        let icons = self.flag.is_file();
        let cmd = tray::menu(self.hwnd, &self.config.settings, self.hidden, icons);
        let s = &mut self.config.settings;
        match cmd {
            tray::TOGGLE => self.toggle_quick_hide(),
            tray::NEW => {
                let name = format!("新分组 {}", self.config.groups.len());
                self.config.groups.push(groups::new_group(name));
                self.rebuild()?;
            }
            tray::REFRESH => self.refresh()?,
            tray::ICONS => host::toggle_native_desktop_icons(!icons, &self.flag),
            tray::START => {
                if !tray::set_autostart(!tray::is_autostart_enabled()) {
                    log("开机启动设置失败");
                }
            }
            tray::CONFIG => {
                shell::open_item(&config_dir());
            }
            tray::QUIT => return Ok(false),
            10..=12 => s.backdrop = tray::MATERIALS[cmd - 10],
            20..=22 => s.theme_mode = tray::THEMES[cmd - 20],
            30..=32 => s.density = tray::SIZES[cmd - 30].into(),
            _ => {}
        }
        if matches!(cmd,10..=12|20..=22|30..=32) {
            self.theme();
            self.save();
        }
        Ok(true)
    }
    fn process(&mut self, a: Action) -> io::Result<bool> {
        match a {
            Action::Menu => return self.menu(),
            Action::Quit => return Ok(false),
            Action::Fence(g, e) if g == self.generation => self.event(e)?,
            Action::Fence(..) => {}
            Action::Check(x, y) => hooks::check_desktop(self.hwnd, x, y),
            Action::Toggle => self.toggle_quick_hide(),
            Action::Theme => self.theme(),
            Action::Restart => {
                tray::update(self.hwnd, self.hidden);
                if self.flag.is_file() {
                    host::toggle_native_desktop_icons(true, &self.flag);
                }
                if !self.hidden {
                    for w in self.windows.borrow().iter() {
                        host::pin_to_desktop_bottom(w.hwnd());
                    }
                }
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
pub fn run() -> io::Result<()> {
    let path = config_dir().join("config.json");
    let config = load_from_path(&path)?;
    let controller = Controller::create()?;
    let hwnd = controller.0;
    let mut app = App {
        hwnd,
        path,
        flag: config_dir().join("icons.hidden"),
        hidden: false,
        shared: Rc::new(D2dShared::new().map_err(io::Error::other)?),
        windows: Default::default(),
        generation: 0,
        desktop: Default::default(),
        dirs: config
            .portals
            .iter()
            .map(|p| PathBuf::from(&p.dir))
            .collect(),
        config,
        undo: UndoStack::new(20),
    };
    let initial = app.config.clone();
    app.refresh()?;
    if app.config != initial {
        app.save();
    }
    drop(initial);
    app.theme();
    if !tray::update(hwnd, false) {
        return Err(io::Error::other("无法创建托盘图标"));
    }
    if env::var_os("LITEFENCES_DESKTOP_LOG_DIR").is_none() {
        tray::migrate_autostart();
    }
    let s = &app.config.settings;
    if !hooks::register_hotkey(
        windows::Win32::Foundation::HWND(hwnd),
        1,
        s.hotkey_modifiers,
        s.hotkey_key,
    ) {
        log("快捷键注册失败");
    }
    let _hook = if s.double_click_hide {
        let hook = hooks::MouseHook::install(hwnd);
        if hook.is_none() {
            log("桌面双击钩子安装失败");
        }
        hook
    } else {
        None
    };
    host::toggle_native_desktop_icons(false, &app.flag);
    let mut msg = MSG::default();
    'pump: loop {
        // SAFETY: 当前线程处理全部窗口，消息存储覆盖整个分派过程。
        unsafe {
            if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        while let Some(action) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            match app.process(action) {
                Ok(false) => break 'pump,
                Err(e) => log(&e.to_string()),
                _ => {}
            }
        }
    }
    host::toggle_native_desktop_icons(false, &app.flag);
    Ok(())
}

pub fn run_self_test() -> i32 {
    let path = config_dir().join(format!("self-test-{}.json", std::process::id()));
    let mut c = Config::default();
    c.groups.push(groups::new_group("其它".into()));
    let config = !path.exists() && save_to_path(&path, &c).is_ok() && {
        let matches = load_from_path(&path).is_ok_and(|v| v == c);
        let _ = fs::remove_file(path);
        matches
    };
    let d2d = D2dShared::new().is_ok();
    let areas = host::enumerate_monitor_work_areas();
    let monitors = !areas.is_empty()
        && areas
            .iter()
            .all(|(a, d)| a.width > 0 && a.height > 0 && *d > 0);
    let layout = monitors
        && areas
            .iter()
            .all(|&(a, d)| layout::auto_place_fences(3, a, d).len() == 3);
    let failures = [config, d2d, monitors, layout]
        .into_iter()
        .filter(|v| !*v)
        .count() as i32;
    let summary = format!(
        "config={config} d2d={d2d} monitors={monitors} layout={layout} failures={failures}"
    );
    log(&summary);
    println!("{summary}");
    failures
}
