//! 非模态设置窗口。窗口过程只修改局部交互状态，并向控制器投递操作。
use super::{
    d2d::{self, D2dShared, FenceSurface},
    desktop_host, dwm,
    theme::{self, ColorRgba, FluentPalette},
    to_wide, tray,
};
use crate::model::{
    config::SettingsSection,
    i18n::{self, t},
    settings::*,
};
use std::{
    cell::{Cell, RefCell},
    io,
    ptr::{null, null_mut},
    rc::Rc,
};
use windows::Win32::Foundation::HWND as Native;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(PartialEq)]
pub(crate) struct SettingsSnapshot {
    pub settings: SettingsSection,
    pub autostart: bool,
    pub native_hidden: Option<bool>,
    pub restore_on_exit: bool,
    pub group_count: usize,
    pub portal_count: usize,
    pub hidden_count: usize,
    pub has_overrides: bool,
    pub snapshot_count: usize,
    pub hide_hotkey_active: bool,
    pub search_hotkey_active: bool,
    pub hide_key: String,
    pub search_key: String,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SettingsAction {
    Command(usize),
    Prune,
    Preview(f32),
    Opacity(f32),
    DeviceLost,
    Refresh,
}
use SettingsAction::Command;
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Nav(Tab),
    Action(SettingsAction),
    Slider,
}

enum Control<'a> {
    Switch(usize, bool),
    Button(&'a str, SettingsAction, bool),
    Options(Vec<(&'a str, usize, bool)>),
    Slider,
    Info,
}
struct Row<'a> {
    title: &'a str,
    hint: String,
    control: Control<'a>,
}
impl<'a> Row<'a> {
    fn new(title: &'a str, hint: impl Into<String>, control: Control<'a>) -> Self {
        Self {
            title,
            hint: hint.into(),
            control,
        }
    }
}
impl SettingsSnapshot {
    fn palette(&self) -> FluentPalette {
        let s = &self.settings;
        theme::resolve_palette_for_backdrop(s.theme_mode, s.fence_opacity, s.backdrop)
    }
    fn rows(&self, tab: Tab) -> Vec<Row<'_>> {
        use Control::*;
        use Row as R;
        let s = &self.settings;
        let hotkey = |key: &str, active: bool| {
            if active {
                key.to_owned()
            } else {
                format!(
                    "{key}{}",
                    t(
                        "（注册失败，可能已被占用，请更改）",
                        " (Unavailable or in use — click Change)"
                    )
                )
            }
        };
        let button = |label, id| Button(label, Command(id), true);
        match tab {
            Tab::Appearance => vec![
                R::new(
                    t("背景材质", "Backdrop"),
                    t("窗口玻璃效果", "Window finish"),
                    Options(
                        ["Liquid Glass", "Acrylic", "Mica", "Mica Alt"]
                            .into_iter()
                            .zip(tray::MATERIALS)
                            .enumerate()
                            .map(|(i, (name, m))| (name, 10 + i, m == s.backdrop))
                            .collect(),
                    ),
                ),
                R::new(
                    t("主题模式", "Theme"),
                    t("界面配色", "Color mode"),
                    Options(vec![
                        (
                            t("跟随系统", "System"),
                            20,
                            s.theme_mode == crate::model::config::ThemeMode::System,
                        ),
                        (
                            t("深色", "Dark"),
                            22,
                            s.theme_mode == crate::model::config::ThemeMode::Dark,
                        ),
                        (
                            t("浅色", "Light"),
                            21,
                            s.theme_mode == crate::model::config::ThemeMode::Light,
                        ),
                    ]),
                ),
                R::new(
                    t("分区不透明度", "Fence opacity"),
                    t("拖动预览桌面效果", "Drag to preview on desktop"),
                    Slider,
                ),
                R::new(
                    t("图标密度", "Icon density"),
                    t("图标大小与间距", "Size and spacing"),
                    Options(
                        [t("紧凑", "Compact"), t("标准", "Normal"), t("大", "Large")]
                            .into_iter()
                            .zip(tray::SIZES)
                            .enumerate()
                            .map(|(i, (name, v))| (name, 30 + i, v == s.density))
                            .collect(),
                    ),
                ),
                R::new(
                    i18n::auto_hide_titles(),
                    t("指针移入时显示标题", "Show titles on hover"),
                    Switch(tray::AUTO_HIDE_TITLES, s.auto_hide_titles),
                ),
                R::new(
                    i18n::reset_fence_overrides(),
                    t(
                        "清除各分区单独设置的材质和不透明度",
                        "Use global material and opacity for every fence",
                    ),
                    Button(
                        t("重置", "Reset"),
                        Command(tray::RESET_FENCE_OVERRIDES),
                        self.has_overrides,
                    ),
                ),
            ],
            Tab::Desktop => vec![
                R::new(
                    t("接管原生桌面", "Take over native desktop"),
                    match self.native_hidden {
                        Some(true) if self.restore_on_exit => t(
                            "系统图标已隐藏 · 退出时恢复",
                            "Native icons hidden · Restored on exit",
                        ),
                        Some(true) => t(
                            "系统图标已隐藏 · 保留原设置",
                            "Native icons hidden · Existing preference preserved",
                        ),
                        Some(false) if s.takeover_desktop => t(
                            "系统图标仍可见 · 接管未生效",
                            "Native icons still visible · Takeover inactive",
                        ),
                        Some(false) => t(
                            "系统图标可见 · 启用后启动时隐藏",
                            "Native icons visible · Enable to hide at startup",
                        ),
                        None => t("无法读取系统图标状态", "Native icon status unavailable"),
                    },
                    Switch(tray::ICONS, s.takeover_desktop),
                ),
                R::new(
                    i18n::double_click_hide(),
                    t(
                        "双击空白处隐藏或显示分区",
                        "Toggle fences on empty desktop space",
                    ),
                    Switch(tray::DOUBLE_CLICK_HIDE, s.double_click_hide),
                ),
                R::new(
                    t("悬停展开", "Expand on hover"),
                    t("临时展开已折叠的分区", "Temporarily open collapsed fences"),
                    Switch(tray::HOVER, s.hover_unroll),
                ),
                R::new(
                    i18n::snap_to_edges(),
                    t(
                        "移动时对齐屏幕边缘和其他分区",
                        "Align with screen edges and other fences",
                    ),
                    Switch(tray::SNAP_TO_EDGES, s.snap_to_edges),
                ),
                R::new(
                    t("锁定布局", "Lock layout"),
                    t(
                        "禁止移动和调整分区大小",
                        "Prevent moving or resizing fences",
                    ),
                    Switch(tray::LOCK_LAYOUT, s.locked),
                ),
                R::new(
                    t("全屏时暂停快捷键", "Pause hotkeys in full screen"),
                    t(
                        "全屏应用退出后自动恢复",
                        "Resume when the foreground app leaves full screen",
                    ),
                    Switch(tray::IGNORE_FULLSCREEN, s.ignore_fullscreen),
                ),
                R::new(
                    t("开机启动", "Launch at startup"),
                    t(
                        "登录 Windows 后启动 LiteFences",
                        "Start LiteFences when you sign in to Windows",
                    ),
                    Switch(tray::START, self.autostart),
                ),
            ],
            Tab::Groups => vec![
                R::new(
                    t("桌面概览", "Desktop overview"),
                    format!(
                        "{} {}   ·   {} {}   ·   {} {}",
                        self.group_count,
                        t("个分组", "groups"),
                        self.portal_count,
                        t("个文件夹入口", "folder portals"),
                        self.hidden_count,
                        t("个隐藏图标", "hidden icons")
                    ),
                    Info,
                ),
                R::new(
                    t("普通分组", "Groups"),
                    t("在桌面上添加空白分组", "Add an empty desktop fence"),
                    button(t("新建分组…", "New Group..."), tray::NEW),
                ),
                R::new(
                    t("文件夹入口", "Folder portals"),
                    t("直接浏览本地文件夹", "Browse a folder on the desktop"),
                    button(t("新建文件夹入口…", "New Folder Portal..."), tray::PORTAL),
                ),
                R::new(
                    i18n::apply_group_rules(),
                    t(
                        "按分组顺序采用首条匹配规则",
                        "Use the first matching rule in group order",
                    ),
                    button(t("应用", "Apply"), tray::APPLY_GROUP_RULES),
                ),
                R::new(
                    i18n::prune_offline(),
                    t(
                        "仅移除失效引用，保留磁盘文件",
                        "Remove broken references only, keeping files on disk",
                    ),
                    Button(t("清理", "Remove"), SettingsAction::Prune, true),
                ),
                R::new(
                    t("恢复全部隐藏图标", "Restore All Hidden Icons"),
                    t(
                        "让隐藏的桌面项目重新出现",
                        "Show all hidden desktop items again",
                    ),
                    Button(
                        t("全部恢复", "Restore all"),
                        Command(tray::RESTORE_ALL),
                        self.hidden_count > 0,
                    ),
                ),
            ],
            Tab::Hotkeys => vec![
                R::new(
                    t("快速隐藏桌面", "Quick-hide desktop"),
                    hotkey(&self.hide_key, self.hide_hotkey_active),
                    button(t("更改…", "Change..."), tray::HOTKEY),
                ),
                R::new(
                    t("快速搜索", "Quick search"),
                    hotkey(&self.search_key, self.search_hotkey_active),
                    button(t("更改…", "Change..."), tray::SEARCH_HOTKEY),
                ),
            ],
            Tab::Layout => vec![
                R::new(
                    t("保存布局快照", "Save Layout Snapshot"),
                    format!(
                        "{} {}",
                        self.snapshot_count,
                        t("个已保存快照", "saved snapshots")
                    ),
                    button(t("保存…", "Save..."), tray::SAVE_LAYOUT),
                ),
                R::new(
                    t("恢复最近快照", "Restore Latest Snapshot"),
                    t(
                        "还原上一次保存的桌面布局",
                        "Return to the last saved layout",
                    ),
                    Button(
                        t("恢复", "Restore"),
                        Command(tray::SNAPSHOT_BASE),
                        self.snapshot_count > 0,
                    ),
                ),
                R::new(
                    i18n::clear_snapshots(),
                    t(
                        "永久删除所有布局快照",
                        "Permanently delete all saved layouts",
                    ),
                    Button(
                        t("清空", "Clear"),
                        Command(tray::CLEAR_SNAPSHOTS),
                        self.snapshot_count > 0,
                    ),
                ),
                R::new(
                    t("导出配置", "Export Config"),
                    t("保存一份 JSON 备份", "Save a JSON backup"),
                    button(t("导出…", "Export..."), tray::EXPORT),
                ),
                R::new(
                    t("导入配置", "Import Config"),
                    t(
                        "从 JSON 还原设置和分组",
                        "Load settings and groups from JSON",
                    ),
                    button(t("导入…", "Import..."), tray::IMPORT),
                ),
                R::new(
                    i18n::rebuild_icon_cache(),
                    t("从系统重新加载项目图标", "Reload item icons from Windows"),
                    button(t("重建", "Rebuild"), tray::REBUILD_ICON_CACHE),
                ),
                R::new(
                    t("重置自动布局", "Reset Auto Layout"),
                    t(
                        "将分区重新排列到主屏幕",
                        "Arrange fences on the primary display",
                    ),
                    button(t("重排", "Arrange"), tray::ARRANGE),
                ),
            ],
            Tab::About => vec![
                R::new(
                    t("语言", "Language"),
                    t("即时切换界面语言", "Display language"),
                    Options(
                        [t("自动", "Auto"), "简体中文", "English"]
                            .into_iter()
                            .zip(i18n::LANGUAGES)
                            .enumerate()
                            .map(|(i, (name, v))| (name, 50 + i, s.lang == v))
                            .collect(),
                    ),
                ),
                R::new(
                    i18n::check_on_startup(),
                    t("启动时查找新版本", "Look for new versions at launch"),
                    Switch(tray::CHECK_ON_STARTUP, s.check_updates),
                ),
                R::new(
                    t("立即检查更新", "Check for Updates Now"),
                    t("获取最新发布信息", "View the latest release information"),
                    button(t("检查更新", "Check now"), tray::CHECK_UPDATE),
                ),
                R::new(
                    t("打开配置文件夹", "Open Config Folder"),
                    t(
                        "在资源管理器中查看配置与日志",
                        "View settings and logs in File Explorer",
                    ),
                    button(t("打开", "Open"), tray::CONFIG),
                ),
                R::new(
                    concat!("LiteFences v", env!("CARGO_PKG_VERSION")),
                    t(
                        "Windows 11 原生桌面接管 · 零注入",
                        "Native Win11 zero-injection desktop takeover.",
                    ),
                    Info,
                ),
            ],
        }
    }
}

use Bounds as B;
use d2d::{Canvas, Face::*};
struct View {
    snapshot: SettingsSnapshot,
    palette: FluentPalette,
    tab: Tab,
    scroll: f32,
    max_scroll: f32,
    scale: f32,
    hits: Vec<(B, Target)>,
    hover: Option<Target>,
    pressed: Option<Target>,
    preview: Option<f32>,
    track: B,
}
impl View {
    fn hit(&self, x: f32, y: f32) -> Option<Target> {
        tab_at(x, y).map(Target::Nav).or_else(|| {
            self.hits
                .iter()
                .find(|(b, _)| b.contains(x, y))
                .map(|(_, target)| *target)
        })
    }
    fn draw(&mut self, c: &Canvas<'_>, w: f32, h: f32) {
        let p = self.palette;
        let ink = p.text_primary;
        let muted = if p.high_contrast {
            ink
        } else {
            p.text_secondary
        };
        let edge = if p.liquid_glass {
            p.glass_rim_mid
        } else {
            p.border
        };
        let card = if p.high_contrast {
            p.surface_tint
        } else {
            p.header_tint
                .with_alpha(if p.liquid_glass { 0.12 } else { 0.52 })
        };
        let english = i18n::is_english();
        self.hits.clear();
        c.fill(B::new(210., 0., 1., h), 0., edge);
        c.text(B::new(26., 18., 100., 42.), "LiteFences", Label, ink);
        let version = B::new(122., 27., 66., 24.);
        c.pill(version, p.header_tint);
        c.text(
            version,
            concat!("v", env!("CARGO_PKG_VERSION")),
            Center,
            muted,
        );
        for (i, tab) in TABS.into_iter().enumerate() {
            let r = tab_bounds(i);
            let selected = tab == self.tab;
            let over = self.hover == Some(Target::Nav(tab));
            if selected || over {
                c.pill(
                    r,
                    if selected {
                        p.tile_selected
                    } else {
                        p.tile_hover
                    },
                );
            }
            let fg = p.item_text(selected || over, 1.);
            if selected {
                c.fill(
                    B::new(r.x + 3., r.y + 10., 4., 22.),
                    2.,
                    if p.high_contrast { fg } else { p.accent },
                );
            }
            c.text(
                B::new(r.x + 16., r.y, r.w - 20., r.h),
                tab.label(english),
                if selected { Label } else { Body },
                fg,
            );
        }
        let rows = self.snapshot.rows(self.tab);
        self.max_scroll = scroll_limit(rows.len(), h);
        let content = h + self.max_scroll;
        self.scroll = self.scroll.clamp(0., self.max_scroll);
        let right = w - 40.;
        let y = CONTENT_TOP - self.scroll;
        c.text(
            B::new(236., y - 65., w - 260., 52.),
            self.tab.label(english),
            Heading,
            ink,
        );
        for (i, row) in rows.into_iter().enumerate() {
            let y = y + i as f32 * ROW_STEP;
            let bounds = B::new(234., y, w - 258., 68.);
            c.fill(bounds, 12., card);
            c.outline(bounds, 12., edge);
            let mut end = right;
            let mut interactive = |r: B, target: Target, selected: bool| {
                self.hits.push((r, target));
                let over = self.hover == Some(target);
                let down = over && self.pressed == Some(target);
                if selected || over {
                    c.pill(
                        r,
                        if selected || down {
                            p.tile_selected
                        } else {
                            p.tile_hover
                        },
                    );
                }
                p.item_text(selected || over, 1.)
            };
            match row.control {
                Control::Info => {}
                Control::Switch(id, on) => {
                    let r = B::new(right - 46., y + 22., 46., 24.);
                    end = r.x - 14.;
                    let target = Target::Action(Command(id));
                    self.hits.push((bounds, target));
                    let hover = self.hover == Some(target);
                    if on {
                        c.fill(r, 12., p.accent);
                    }
                    c.outline(
                        r,
                        12.,
                        if hover {
                            ink
                        } else if on {
                            p.accent
                        } else {
                            muted
                        },
                    );
                    let knob = if on {
                        if p.high_contrast {
                            p.highlight_text
                        } else {
                            ColorRgba::rgb(255, 255, 255)
                        }
                    } else {
                        ink
                    };
                    let radius = if hover { 9. } else { 7. };
                    c.fill(
                        B::new(
                            r.x + (if on { 34. } else { 12. }) - radius,
                            r.y + 12. - radius,
                            radius * 2.,
                            radius * 2.,
                        ),
                        radius,
                        knob,
                    );
                }
                Control::Button(label, action, enabled) => {
                    let width = if label.len() > 14 { 160. } else { 116. };
                    let r = B::new(right - width, y + 16., width, 36.);
                    end = r.x - 12.;
                    c.fill(r, 8., p.header_tint);
                    c.outline(r, 8., if p.high_contrast { ink } else { p.border });
                    let fg = if enabled {
                        interactive(r, Target::Action(action), false)
                    } else if p.high_contrast {
                        p.text_secondary
                    } else {
                        ink.with_alpha(0.38)
                    };
                    c.text(r, label, Center, fg);
                }
                Control::Options(options) => {
                    let step = if options.len() == 4 { 91. } else { 94. };
                    let start = right - step * options.len() as f32;
                    end = start - 12.;
                    let track = B::new(start - 2., y + 14., right - start + 4., 40.);
                    c.fill(track, 10., p.header_tint);
                    c.outline(track, 10., edge);
                    for (index, (name, cmd, active)) in options.into_iter().enumerate() {
                        let r = B::new(start + step * index as f32, y + 17., step - 2., 34.);
                        let fg = interactive(r, Target::Action(Command(cmd)), active);
                        if active {
                            c.fill(
                                B::new(r.x + r.w * 0.33, r.y + 30., r.w * 0.34, 2.),
                                1.,
                                if p.high_contrast { fg } else { p.accent },
                            );
                        }
                        c.text(r, name, Center, fg);
                    }
                }
                Control::Slider => {
                    let value = self
                        .preview
                        .unwrap_or(self.snapshot.settings.fence_opacity)
                        .clamp(MIN_OPACITY, 1.);
                    let r = B::new(right - 274., y + 32., 212., 4.);
                    end = r.x - 20.;
                    self.track = r;
                    self.hits
                        .push((B::new(r.x - 12., y + 14., r.w + 24., 40.), Target::Slider));
                    let span = r.w * (value - MIN_OPACITY) / (1. - MIN_OPACITY);
                    c.fill(r, 2., p.scrollbar);
                    c.fill(B::new(r.x, r.y, span, 4.), 2., p.accent);
                    let x = r.x + span;
                    let knob = B::new(x - 10., y + 24., 20., 20.);
                    c.fill(knob, 10., p.surface_tint.with_alpha(1.));
                    c.outline(knob, 10., p.border);
                    let radius = if self.hover == Some(Target::Slider) {
                        8.
                    } else {
                        6.
                    };
                    c.fill(
                        B::new(x - radius, y + 34. - radius, 2. * radius, 2. * radius),
                        radius,
                        p.accent,
                    );
                    c.text(
                        B::new(right - 48., y, 50., 68.),
                        &format!("{:.0}%", value * 100.),
                        Center,
                        ink,
                    );
                }
            }
            c.text(B::new(250., y + 9., end - 250., 25.), row.title, Label, ink);
            c.text(
                B::new(250., y + 34., end - 250., 23.),
                &row.hint,
                Caption,
                muted,
            );
        }
        if self.max_scroll > 0. {
            let length = (h - 24.) * h / content;
            c.fill(
                B::new(
                    w - 10.,
                    12. + (h - 24. - length) * self.scroll / self.max_scroll,
                    4.,
                    length,
                ),
                2.,
                p.scrollbar,
            );
        }
    }
}

struct Runtime {
    hwnd: HWND,
    closed: Cell<bool>,
    shared: RefCell<Rc<D2dShared>>,
    surface: RefCell<Option<FenceSurface>>,
    view: RefCell<View>,
    emit: fn(SettingsAction),
}
pub(crate) struct SettingsWindow(Rc<Runtime>);
fn title() -> Vec<u16> {
    to_wide(t("LiteFences 设置", "LiteFences Settings"))
}
impl SettingsWindow {
    pub fn new(
        shared: Rc<D2dShared>,
        snapshot: SettingsSnapshot,
        emit: fn(SettingsAction),
    ) -> io::Result<Self> {
        let class = to_wide("LiteFences.Settings");
        // SAFETY: 类名和标题在创建期间有效，窗口在安装状态之前只使用默认过程。
        let hwnd = unsafe {
            let mut point = POINT::default();
            let (area, dpi) = if GetCursorPos(&mut point) != 0 {
                desktop_host::work_area_at_point(point.x, point.y)
            } else {
                desktop_host::primary_work_area()
            };
            let d = dpi.max(96) as f32 / 96.;
            let width = ((840. * d).round() as i32).min(area.width);
            let height = ((580. * d).round() as i32).min(area.height);
            let instance = GetModuleHandleW(null());
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: LoadIconW(instance, 1usize as _),
                ..Default::default()
            });
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                class.as_ptr(),
                title().as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                area.x + (area.width - width) / 2,
                area.y + (area.height - height) / 2,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let palette = snapshot.palette();
        let backdrop = snapshot.settings.backdrop;
        let runtime = Rc::new(Runtime {
            hwnd,
            closed: Cell::new(false),
            shared: RefCell::new(shared),
            surface: RefCell::new(None),
            emit,
            view: RefCell::new(View {
                snapshot,
                palette,
                tab: Tab::Appearance,
                scroll: 0.,
                max_scroll: 0.,
                scale: 1.,
                hits: vec![],
                hover: None,
                pressed: None,
                preview: None,
                track: B::new(0., 0., 0., 0.),
            }),
        });
        // SAFETY: Rc 内部地址固定，Drop 同步销毁窗口，WM_NCDESTROY 清空指针。
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&runtime) as isize);
        }
        dwm::apply_window_material(Native(hwnd), backdrop, &palette, None);
        Ok(Self(runtime))
    }
    pub fn hwnd(&self) -> HWND {
        self.0.hwnd
    }
    pub fn closed(&self) -> bool {
        self.0.closed.get()
    }
    pub fn show(&self) {
        // SAFETY: 控制器只显示当前线程仍然存活的窗口。
        unsafe {
            let hwnd = self.0.hwnd;
            ShowWindow(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
        }
    }
    pub fn refresh(&self, snapshot: SettingsSnapshot) {
        let palette = snapshot.palette();
        let backdrop = snapshot.settings.backdrop;
        let mut v = self.0.view.borrow_mut();
        let material = v.palette != palette || v.snapshot.settings.backdrop != backdrop;
        let language = v.snapshot.settings.lang != snapshot.settings.lang;
        if !material && v.snapshot == snapshot {
            return;
        }
        v.snapshot = snapshot;
        v.palette = palette;
        drop(v);
        if language {
            // SAFETY: 同步设置标题，UTF-16 缓冲区覆盖调用。
            unsafe {
                SetWindowTextW(self.0.hwnd, title().as_ptr());
            }
        }
        if material {
            dwm::apply_window_material(Native(self.0.hwnd), backdrop, &palette, None);
        }
        self.0.invalidate();
    }
    pub fn recreate_surface(&self, shared: Rc<D2dShared>) -> windows::core::Result<()> {
        self.0.surface.take();
        self.0.shared.replace(shared);
        self.0.paint()
    }
}
impl Drop for SettingsWindow {
    fn drop(&mut self) {
        if !self.closed() {
            // SAFETY: 当前线程拥有此窗口，状态直到销毁完成仍存活。
            unsafe {
                DestroyWindow(self.0.hwnd);
            }
        }
    }
}
impl Runtime {
    fn invalidate(&self) {
        // SAFETY: 空矩形指针表示使整个客户区失效。
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    fn paint(&self) -> windows::core::Result<()> {
        let mut rect = RECT::default();
        // SAFETY: 在所属窗口线程查询客户区与 DPI，输出矩形可写。
        let dpi = unsafe {
            GetClientRect(self.hwnd, &mut rect);
            GetDpiForWindow(self.hwnd)
        };
        if rect.right <= 0 || rect.bottom <= 0 {
            return Ok(());
        }
        let (w, h) = (rect.right as u32, rect.bottom as u32);
        let d = (dpi.max(96) as f32 / 96.)
            .min(w as f32 / 800.)
            .min(h as f32 / 376.);
        let mut surface = self.surface.borrow_mut();
        if surface.is_none() {
            *surface = Some(FenceSurface::new(
                self.shared.borrow().clone(),
                Native(self.hwnd),
                w,
                h,
            )?);
        }
        if let Some(surface) = surface.as_mut() {
            surface.resize(w, h)?;
            let mut view = self.view.borrow_mut();
            view.scale = d;
            let palette = view.palette;
            surface.render_settings(d, &palette, |canvas| {
                view.draw(canvas, w as f32 / d, h as f32 / d)
            })?;
        }
        Ok(())
    }
    fn mouse(&self, msg: u32, l: LPARAM) {
        let mut v = self.view.borrow_mut();
        let x = l as i16 as f32 / v.scale;
        let y = (l >> 16) as i16 as f32 / v.scale;
        let hit = v.hit(x, y);
        let old = v.hover;
        v.hover = hit;
        if msg == WM_LBUTTONDOWN {
            v.pressed = hit;
        }
        if v.pressed == Some(Target::Slider) {
            let value = opacity_at(x, v.track.x, v.track.w);
            if v.preview != Some(value) {
                v.preview = Some(value);
                (self.emit)(SettingsAction::Preview(value));
            }
        } else if msg == WM_MOUSEMOVE && old == hit {
            return;
        }
        if msg == WM_LBUTTONUP {
            let pressed = v.pressed.take();
            if let Some(value) = v.preview.take() {
                (self.emit)(SettingsAction::Opacity(value));
            } else if pressed == hit {
                match hit {
                    Some(Target::Nav(tab)) => {
                        v.tab = tab;
                        v.scroll = 0.;
                        v.hits.clear();
                    }
                    Some(Target::Action(action)) => (self.emit)(action),
                    _ => {}
                }
            }
        }
        drop(v);
        // SAFETY: 捕获变更可能同步发送消息，此处已释放交互状态借用。
        unsafe {
            if msg == WM_LBUTTONDOWN && hit.is_some() {
                SetCapture(self.hwnd);
            }
            if msg == WM_LBUTTONUP && GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
        self.invalidate();
    }
    fn finish_drag(&self) {
        let mut v = self.view.borrow_mut();
        v.pressed = None;
        if let Some(value) = v.preview.take() {
            (self.emit)(SettingsAction::Opacity(value));
        }
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: 仅创建成功后设置指向固定 Rc 分配区的指针，销毁时清除，所有访问都在 UI 线程。
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Runtime).as_ref() };
    let Some(rt) = state else {
        // SAFETY: 创建期间原样转发系统消息。
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    };
    match msg {
        WM_SETFOCUS => (rt.emit)(SettingsAction::Refresh),
        WM_PAINT => {
            // SAFETY: PAINTSTRUCT 在配对调用期间有效，实际内容由合成表面绘制。
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                EndPaint(hwnd, &ps);
            }
            if let Err(e) = rt.paint() {
                rt.surface.take();
                if d2d::is_device_lost(&e) {
                    (rt.emit)(SettingsAction::DeviceLost);
                } else {
                    crate::app::log(&format!("设置窗口绘制失败 {e}"));
                }
            }
        }
        WM_ERASEBKGND => return 1,
        WM_SIZE => rt.invalidate(),
        WM_DPICHANGED => {
            // SAFETY: WM_DPICHANGED 在本次调用期间提供建议窗口矩形。
            if let Some(r) = unsafe { (l as *const RECT).as_ref() } {
                // SAFETY: 使用建议的屏幕坐标，不更改窗口层级。
                unsafe {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            rt.invalidate();
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            if msg == WM_MOUSEMOVE {
                // SAFETY: 仅请求本窗口的离开通知，结构在调用期间有效。
                unsafe {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
            }
            rt.mouse(msg, l);
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            rt.view.borrow_mut().hover = None;
            rt.invalidate();
        }
        WM_CAPTURECHANGED => {
            rt.finish_drag();
            rt.invalidate();
        }
        WM_MOUSEWHEEL => {
            let mut v = rt.view.borrow_mut();
            if v.pressed.is_none() {
                v.scroll = scroll_by_wheel(v.scroll, (w >> 16) as i16, v.max_scroll);
                v.hover = None;
                v.hits.clear();
                drop(v);
                rt.invalidate();
            }
        }
        WM_KEYDOWN if w == VK_ESCAPE as usize => {
            // SAFETY: 关闭本窗口，不终止控制器的消息循环。
            unsafe {
                DestroyWindow(hwnd);
            }
        }
        WM_CLOSE => {
            // SAFETY: 同步销毁本线程所属窗口。
            unsafe {
                DestroyWindow(hwnd);
            }
        }
        WM_NCDESTROY => {
            rt.finish_drag();
            rt.closed.set(true);
            // SAFETY: 清除关联后默认过程不能再访问即将释放的状态。
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                return DefWindowProcW(hwnd, msg, w, l);
            }
        }
        _ => {
            // SAFETY: 其余消息原样交由系统处理原生标题栏和键盘导航。
            return unsafe { DefWindowProcW(hwnd, msg, w, l) };
        }
    }
    0
}
