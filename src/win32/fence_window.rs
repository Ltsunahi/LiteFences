//! 每个分组由 UI 线程上的 FenceWindow 持有。应用需启用每显示器 DPI 感知并运行消息循环。
use super::{
    d2d::*,
    desktop_host, drop_target, dwm,
    theme::{self, ColorRgba, FluentPalette},
    to_wide,
};
use crate::model::i18n::{self, t};
use crate::model::{
    config::{BackdropStyle, FenceBounds, SettingsSection},
    layout::*,
    rules::find_typeahead_match,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::Win32::UI::Controls::{self as controls, TTTOOLINFOW, WM_MOUSELEAVE};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            Ole::{OleInitialize, OleUninitialize},
        },
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

#[derive(Clone, Debug)]
pub struct FenceItem {
    pub path: PathBuf,
    pub label: String,
    pub custom_icon: Option<PathBuf>,
    pub is_dir: bool,
    pub is_offline: bool,
}
type GroupTargets = Rc<dyn Fn(usize) -> Vec<(usize, String)>>;

pub struct FenceSpec {
    pub is_default: bool,
    pub id: usize,
    pub title: String,
    pub is_portal: bool,
    pub can_go_up: bool,
    /// 始终传入展开时的尺寸。
    pub bounds: FenceBounds,
    pub rolled_up: bool,
    pub backdrop_override: Option<BackdropStyle>,
    pub opacity_override: Option<f32>,
    pub items: Vec<FenceItem>,
    pub accent_override: Option<ColorRgba>,
    pub settings: SettingsSection,
}
impl FenceSpec {
    fn palette(&self) -> FluentPalette {
        theme::resolve_palette(
            self.settings.theme_mode,
            self.opacity_override.unwrap_or(self.settings.fence_opacity),
        )
    }
}
#[derive(Debug)]
pub enum FenceEvent {
    SetBackdrop(usize, Option<BackdropStyle>),
    SetOpacity(usize, Option<f32>),
    DeviceLost,
    ReorderItems {
        id: usize,
        paths: Vec<String>,
        target_path: String,
    },
    MoveItemsToGroup {
        from_id: usize,
        paths: Vec<String>,
        target_group_idx: usize,
    },
    MoveItemsToNewGroup {
        from_id: usize,
        paths: Vec<String>,
    },
    MoveItemsToPoint {
        from_id: usize,
        paths: Vec<String>,
        screen_x: i32,
        screen_y: i32,
    },
    Undo,
    Redo,
    RenameItem(usize, PathBuf),
    ChangeIcon(usize, PathBuf),
    ResetIcon(PathBuf),
    Rename(usize),
    Rules(usize),
    Accent(usize, Option<&'static str>),
    Sort(usize, usize),
    Geometry {
        id: usize,
        bounds: FenceBounds,
        rolled_up: bool,
    },
    AddFiles(usize),
    Dropped(usize, Vec<PathBuf>),
    RemoveItems(usize, Vec<PathBuf>),
    EnterDirectory(usize, PathBuf),
    GoUp(usize),
    OpenPortalFolder(usize),
    GoRoot(usize),
    Refresh(usize),
    Delete(usize),
    ThemeChanged(usize),
    OpenItem(PathBuf),
    RunAsAdmin(PathBuf),
    RevealInExplorer(PathBuf),
    ShowProperties(PathBuf),
    CopyPaths(Vec<PathBuf>),
}
struct Animation {
    start: Instant,
    from: i32,
    to: i32,
}
struct TilePress {
    start: POINT,
    active: bool,
    collapse_to: Option<usize>,
}
struct Marquee {
    start: (i32, i32),
    end: (i32, i32),
    initial: Vec<usize>,
}
struct State {
    edge_pointer: Option<(i32, i32)>,
    scrubbing: bool,
    marquee: Option<Marquee>,
    press: Option<TilePress>,
    insertion: Option<usize>,
    hover_unrolled: bool,
    hover_timer: Option<usize>,
    menu_active: bool,
    highlighted: bool,
    spec: FenceSpec,
    expanded_height: i32,
    dpi: u32,
    palette: FluentPalette,
    layout: FenceLayout,
    scroll_y: i32,
    scroll_goal: i32,
    header_hovered: bool,
    back_button_hovered: bool,
    menu_button_hovered: bool,
    hovered_tile: Option<usize>,
    selected_tiles: Vec<usize>,
    selection_anchor: Option<usize>,
    typeahead: String,
    typeahead_at: Instant,
    high_surrogate: Option<u16>,
    drop_active: bool,
    drag: Option<POINT>,
    resizing: bool,
    animation: Option<Animation>,
}
impl State {
    fn title(&self) -> &str {
        if self.spec.is_default && self.spec.title == "其它" {
            t("其它", "Other")
        } else {
            &self.spec.title
        }
    }

    fn over_back(&self, x: i32, y: i32) -> bool {
        self.spec.is_portal
            && self.spec.can_go_up
            && header_back_button_rect(self.layout.header, self.dpi).contains(x, y)
    }

    fn px(&self, v: i32) -> i32 {
        (v * self.dpi as i32 + 48) / 96
    }
    fn edge_step(&self, x: i32, y: i32) -> i32 {
        self.layout
            .edge_scroll_delta(x, y, self.px(28), self.px(10))
    }
    fn layout(&mut self) {
        let b = self.spec.bounds;
        let folded = self.spec.rolled_up && !self.hover_unrolled && self.animation.is_none();
        self.layout = compute_fence_layout(
            b.width,
            b.height,
            self.dpi,
            Density::from_str_lossy(&self.spec.settings.density),
            self.spec.items.len(),
            self.scroll_y,
            folded,
        );
        if !folded && self.animation.is_none() {
            self.scroll_y = self.layout.scroll_y;
            self.scroll_goal = self.scroll_goal.clamp(0, self.layout.max_scroll);
        }
    }
    fn select_visible(&mut self, i: usize) {
        let tile = self.layout.tiles[i];
        let v = self.layout.viewport;
        let offset = if tile.y < v.y || tile.height > v.height {
            tile.y - v.y
        } else {
            (tile.bottom() - v.bottom()).max(0)
        };
        self.scroll_y = (self.layout.scroll_y + offset).clamp(0, self.layout.max_scroll);
        self.scroll_goal = self.scroll_y;
        self.selected_tiles = vec![i];
        self.hovered_tile = None;
        self.selection_anchor = Some(i);
        self.layout();
    }
    fn apply_theme(&mut self) {
        self.palette = self.spec.palette();
    }
}
// 提示窗口由 Win32 随所属分组一起销毁。只转发可显示提示的鼠标消息。
struct TileTooltip {
    hwnd: HWND,
    owner: HWND,
    tile: Cell<Option<usize>>,
}
impl TileTooltip {
    fn new(owner: HWND) -> Result<Self> {
        let init = controls::INITCOMMONCONTROLSEX {
            dwSize: size_of::<controls::INITCOMMONCONTROLSEX>() as u32,
            dwICC: controls::ICC_WIN95_CLASSES,
        };
        // SAFETY: 初始化结构有效，所属窗口在当前线程创建且仍然存活。
        let hwnd = unsafe {
            controls::InitCommonControlsEx(&init).ok()?;
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                controls::TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(controls::TTS_NOPREFIX | controls::TTS_ALWAYSTIP),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )?
        };
        let tip = Self {
            hwnd,
            owner,
            tile: Cell::new(None),
        };
        tip.send(controls::TTM_SETMAXTIPWIDTH, 360);
        tip.text(controls::TTM_ADDTOOLW, "");
        Ok(tip)
    }
    fn send(&self, msg: u32, param: isize) {
        // SAFETY: 同线程同步发送，调用处提供的结构在调用期间有效。
        unsafe {
            SendMessageW(self.hwnd, msg, None, Some(LPARAM(param)));
        }
    }
    fn text(&self, msg: u32, text: &str) {
        let mut wide = to_wide(text);
        let info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.owner,
            uId: self.owner.0 as usize,
            uFlags: controls::TTF_IDISHWND,
            lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
            ..Default::default()
        };
        self.send(msg, &raw const info as isize);
    }
    fn hide(&self) {
        if self.tile.take().is_some() {
            self.send(controls::TTM_POP, 0);
            self.text(controls::TTM_UPDATETIPTEXTW, "");
        }
    }
    fn mouse_move(&self, state: &RefCell<State>, w: WPARAM, l: LPARAM) {
        let s = state.borrow();
        let Some(i) = s.hovered_tile.filter(|_| {
            !s.menu_active
                && !s.highlighted
                && !s.drop_active
                && !s.resizing
                && s.press.is_none()
                && s.drag.is_none()
                && s.marquee.is_none()
        }) else {
            drop(s);
            self.hide();
            return;
        };
        let text = (self.tile.get() != Some(i)).then(|| {
            let item = &s.spec.items[i];
            i18n::format_tile_tooltip(&item.label, &item.path.to_string_lossy(), item.is_offline)
        });
        drop(s);
        if let Some(text) = text {
            self.tile.set(Some(i));
            self.text(controls::TTM_UPDATETIPTEXTW, &text);
        }
        let event = MSG {
            hwnd: self.owner,
            message: WM_MOUSEMOVE,
            wParam: w,
            lParam: l,
            ..Default::default()
        };
        self.send(controls::TTM_RELAYEVENT, &raw const event as isize);
    }
}
struct Runtime {
    tooltip: Option<TileTooltip>,
    hwnd: HWND,
    state: RefCell<State>,
    surface: RefCell<Option<FenceSurface>>,
    loader: IconLoader,
    emit: Rc<dyn Fn(FenceEvent)>,
    group_targets: GroupTargets,
    siblings: Rc<dyn Fn(usize) -> Vec<FenceBounds>>,
    registered: Cell<bool>,
    alive: Cell<bool>,
    _ole: Apartment,
}
thread_local! {
    // 窗口过程临时升级弱引用，允许菜单或事件回调中同步销毁窗口。
    static WINDOWS:RefCell<HashMap<isize,Weak<Runtime>>>=RefCell::new(HashMap::new());
}
const HOVER_CHECK_TIMER: usize = 5;
const HOVER_OPEN_TIMER: usize = 3;
const HOVER_CLOSE_TIMER: usize = 4;
const TIMER: usize = 1;
const HIDE_TIMER: usize = 2;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: 与本线程成功的 OleInitialize 配对。
        unsafe { OleUninitialize() }
    }
}
pub struct FenceWindow {
    inner: Rc<Runtime>,
}
impl Drop for FenceWindow {
    fn drop(&mut self) {
        if self.inner.alive.get() {
            // SAFETY: Rc 保证在创建窗口的线程销毁。
            unsafe {
                let _ = DestroyWindow(self.hwnd());
            }
        }
    }
}
impl FenceWindow {
    /// 按目标屏幕的 DPI 限制展开尺寸，折叠时仍保留可恢复的高度。
    pub fn fit_bounds(b: FenceBounds, areas: &[RectI], monitors: &[(RectI, u32)]) -> FenceBounds {
        let fit = clamp_to_nearest_monitor(b, areas, 1, 1);
        let Some(&(area, dpi)) = monitors
            .iter()
            .find(|(area, _)| area.contains(fit.x, fit.y))
        else {
            return fit;
        };
        let dpi = dpi.max(96);
        clamp_bounds(fit, area, (144 * dpi / 96) as i32, (72 * dpi / 96) as i32)
    }
    pub fn create(
        shared: Rc<D2dShared>,
        loader: IconLoader,
        mut spec: FenceSpec,
        emit: Rc<dyn Fn(FenceEvent)>,
        group_targets: GroupTargets,
        siblings: Rc<dyn Fn(usize) -> Vec<FenceBounds>>,
    ) -> Result<Self> {
        static CLASS: OnceLock<Result<()>> = OnceLock::new();
        let name = w!("LiteFences.NativeFence");
        // SAFETY: STA 由本窗口的守卫平衡，模块与窗口过程在进程内常驻。
        unsafe {
            OleInitialize(None)?;
        }
        let ole = Apartment;
        // SAFETY: 空模块名取得当前进程实例。
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
        CLASS
            .get_or_init(|| {
                // SAFETY: 类名为静态字符串，使用系统共享光标。
                unsafe {
                    let class = WNDCLASSW {
                        style: CS_DBLCLKS,
                        lpfnWndProc: Some(window_proc),
                        hInstance: instance,
                        hCursor: LoadCursorW(None, IDC_ARROW)?,
                        lpszClassName: name,
                        ..Default::default()
                    };
                    if RegisterClassW(&class) == 0 {
                        return Err(windows::core::Error::from_thread());
                    }
                }
                Ok(())
            })
            .clone()?;
        let b = spec.bounds;
        // SAFETY: 创建阶段不传递状态指针，默认过程处理早期消息。
        let hwnd = unsafe {
            CreateWindowExW(
                desktop_host::FENCE_EX_STYLE | WS_EX_NOREDIRECTIONBITMAP,
                name,
                name,
                WS_POPUP | WS_CLIPSIBLINGS,
                b.x,
                b.y,
                b.width,
                b.height,
                None,
                None,
                Some(instance),
                None,
            )?
        };
        desktop_host::pin_to_desktop_bottom(hwnd);
        // SAFETY: hwnd 刚创建且仍隐藏。
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        // fit_bounds 已将最小尺寸限制在工作区内，避免在小屏上再次撑大。
        let expanded_height = b.height;
        if spec.rolled_up {
            spec.bounds.height = expanded_height.min(((36 * dpi + 48) / 96) as i32);
        }
        let b = spec.bounds;
        let surface = match position(hwnd, b)
            .and_then(|_| FenceSurface::new(shared, hwnd, b.width as u32, b.height as u32))
        {
            Ok(surface) => surface,
            Err(e) => {
                // SAFETY: 初始化失败，尚未交给 FenceWindow 管理。
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return Err(e);
            }
        };
        let mut state = State {
            palette: spec.palette(),
            spec,
            expanded_height,
            dpi,
            layout: Default::default(),
            scroll_y: 0,
            scroll_goal: 0,
            header_hovered: false,
            back_button_hovered: false,
            menu_button_hovered: false,
            hovered_tile: None,
            selected_tiles: vec![],
            selection_anchor: None,
            typeahead: String::new(),
            typeahead_at: Instant::now(),
            high_surrogate: None,
            drop_active: false,
            edge_pointer: None,
            scrubbing: false,
            marquee: None,
            press: None,
            insertion: None,
            hover_unrolled: false,
            hover_timer: None,
            menu_active: false,
            highlighted: false,
            drag: None,
            resizing: false,
            animation: None,
        };
        state.layout();
        let id = state.spec.id;
        let window = Self {
            inner: Rc::new(Runtime {
                tooltip: TileTooltip::new(hwnd)
                    .inspect_err(|e| crate::app::log(&format!("创建图标提示失败 {e}")))
                    .ok(),
                hwnd,
                state: RefCell::new(state),
                surface: RefCell::new(Some(surface)),
                loader,
                emit,
                group_targets,
                siblings,
                registered: Cell::new(false),
                alive: Cell::new(true),
                _ole: ole,
            }),
        };
        let rt = &window.inner;
        let hover = Rc::downgrade(rt);
        let drop = hover.clone();
        WINDOWS.with_borrow_mut(|map| map.insert(hwnd.0 as isize, hover.clone()));
        rt.material();
        // 入口映射真实目录，不接收会被误认为复制文件的拖放。
        if rt.state.borrow().spec.is_portal {
            return Ok(window);
        }
        drop_target::register_drop_target(
            hwnd,
            Box::new(move |active| {
                if let Some(rt) = hover.upgrade()
                    && rt.alive.get()
                    && let Ok(mut s) = rt.state.try_borrow_mut()
                    && s.drop_active != active
                {
                    s.drop_active = active;
                    std::mem::drop(s);
                    rt.hide_tooltip();
                    rt.hover(false);
                    rt.invalidate();
                }
            }),
            Box::new(move |paths| {
                if let Some(rt) = drop.upgrade()
                    && rt.alive.get()
                {
                    (rt.emit)(FenceEvent::Dropped(id, paths));
                }
            }),
        )?;
        rt.registered.set(true);

        Ok(window)
    }
    pub fn hwnd(&self) -> HWND {
        self.inner.hwnd
    }
    pub(crate) fn item_count(&self) -> usize {
        self.inner.state.borrow().spec.items.len()
    }
    pub(crate) fn search_items(&self) -> (String, Vec<FenceItem>) {
        let s = self.inner.state.borrow();
        (s.title().to_owned(), s.spec.items.clone())
    }
    pub fn group_title(&self) -> Option<String> {
        let s = self.inner.state.borrow();
        (!s.spec.is_portal).then(|| s.title().to_owned())
    }
    pub fn bounds(&self) -> FenceBounds {
        self.inner.state.borrow().spec.bounds
    }
    pub fn recreate_surface(&self, shared: Rc<D2dShared>) -> Result<()> {
        let b = self.bounds();
        // 同一 HWND 的同一层只能绑定一个合成目标，先释放旧目标。
        self.inner.surface.take();
        let surface = FenceSurface::new(shared, self.hwnd(), b.width as u32, b.height as u32)?;
        self.inner.surface.replace(Some(surface));
        self.inner.paint()
    }
    pub fn quick_show(&self, visible: bool) {
        // SAFETY: 窗口独占此定时器，反向切换时取消待执行的隐藏。
        unsafe {
            let _ = KillTimer(Some(self.hwnd()), HIDE_TIMER);
        }
        if !desktop_host::animations_enabled() {
            if let Some(surface) = self.inner.surface.borrow().as_ref() {
                let _ = surface.clear_fade();
            }
            self.show(visible);
            return;
        }
        let animated = self
            .inner
            .surface
            .borrow()
            .as_ref()
            .is_some_and(|s| s.fade(visible).is_ok());
        // SAFETY: 不传回调，淡出结束后由本窗口处理 WM_TIMER。
        if visible
            || !animated
            || unsafe { SetTimer(Some(self.hwnd()), HIDE_TIMER, 100, None) } == 0
        {
            self.show(visible);
        }
    }
    pub fn show(&self, visible: bool) {
        if self.inner.alive.get() {
            // SAFETY: 只显示或隐藏本窗口，不激活。
            unsafe {
                let _ = ShowWindow(
                    self.hwnd(),
                    if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
                );
            }
            if visible {
                desktop_host::pin_to_desktop_bottom(self.hwnd());
                self.inner.invalidate();
            }
        }
    }
    pub fn set_items(&self, spec: FenceSpec) {
        self.inner.end_press();
        let mut s = self.inner.state.borrow_mut();
        if spec.is_portal && s.spec.title != spec.title {
            s.scroll_y = 0;
            s.scroll_goal = 0;
        }
        // 目录变化可能改变图标顺序，按路径保留仍存在的选中项。
        s.selection_anchor = s
            .selection_anchor
            .and_then(|i| s.spec.items.get(i))
            .and_then(|anchor| spec.items.iter().position(|item| item.path == anchor.path));
        let selected: std::collections::HashSet<_> = s
            .selected_tiles
            .iter()
            .filter_map(|&i| s.spec.items.get(i))
            .map(|item| &item.path)
            .collect();
        s.selected_tiles = spec
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| selected.contains(&item.path))
            .map(|(i, _)| i)
            .collect();
        s.spec.title = spec.title;
        s.spec.items = spec.items;
        s.spec.can_go_up = spec.can_go_up;
        s.back_button_hovered &= spec.can_go_up;
        s.spec.accent_override = spec.accent_override;
        s.spec.is_default = spec.is_default;
        s.hovered_tile = None;
        s.layout();
        drop(s);
        self.inner.hide_tooltip();
        if let Ok(mut surface) = self.inner.surface.try_borrow_mut()
            && let Some(surface) = surface.as_mut()
        {
            surface.clear_icons();
        }
        self.inner.invalidate();
    }
    pub fn item_label(&self, path: &Path) -> Option<String> {
        self.inner
            .state
            .borrow()
            .spec
            .items
            .iter()
            .find(|item| item.path == path)
            .map(|item| item.label.clone())
    }
    pub fn update_item(&self, path: &Path, label: &str, custom_icon: Option<&str>) {
        let mut s = self.inner.state.borrow_mut();
        if s.spec.is_portal {
            return;
        }
        let Some(item) = s.spec.items.iter_mut().find(|i| i.path == path) else {
            return;
        };
        label.clone_into(&mut item.label);
        item.custom_icon = custom_icon.map(PathBuf::from);
        drop(s);
        self.inner.hide_tooltip();
        if let Some(surface) = self.inner.surface.borrow_mut().as_mut() {
            surface.invalidate_icon(path);
        }
        self.inner.invalidate();
    }
    pub fn set_backdrop(&self, backdrop: Option<BackdropStyle>) {
        self.inner.state.borrow_mut().spec.backdrop_override = backdrop;
        self.inner.material();
    }
    pub fn set_opacity(&self, opacity: Option<f32>) {
        let mut s = self.inner.state.borrow_mut();
        s.spec.opacity_override = opacity;
        s.apply_theme();
        drop(s);
        self.inner.invalidate();
    }
    pub fn set_rolled_up(&self, rolled_up: bool) {
        self.inner.set_rolled_up(rolled_up);
    }
    pub fn set_settings(&self, settings: SettingsSection) {
        let mut s = self.inner.state.borrow_mut();
        s.spec.settings = settings;
        s.apply_theme();
        s.layout();
        drop(s);
        self.inner.material();
        self.inner.hover(false);
        self.inner.invalidate();
    }
}
fn position(hwnd: HWND, b: FenceBounds) -> Result<()> {
    // SAFETY: 只改变所属窗口的几何位置。
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            b.x,
            b.y,
            b.width,
            b.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
}
impl Runtime {
    fn invalidate(&self) {
        // SAFETY: 整帧透明重绘，无需擦除背景。
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
    fn hide_tooltip(&self) {
        if let Some(tip) = &self.tooltip {
            tip.hide();
        }
    }
    fn material(&self) {
        let (style, palette) = {
            let s = self.state.borrow();
            (
                s.spec.backdrop_override.unwrap_or(s.spec.settings.backdrop),
                s.palette,
            )
        };
        dwm::apply_window_material(self.hwnd, style, &palette);
        let dark = palette.is_dark;
        if let Some(tip) = &self.tooltip {
            tip.hide();
            // SAFETY: 提示窗口属于当前线程，主题名为静态宽字符串。
            unsafe {
                let _ = controls::SetWindowTheme(
                    tip.hwnd,
                    if dark {
                        w!("DarkMode_Explorer")
                    } else {
                        w!("Explorer")
                    },
                    None,
                );
            }
            dwm::apply_window_theme(tip.hwnd, dark);
        }
        theme::enable_native_dark_menus(dark);
    }
    fn paint(&self) -> Result<()> {
        let Ok(mut slot) = self.surface.try_borrow_mut() else {
            return Ok(());
        };
        let Some(surface) = slot.as_mut() else {
            return Ok(());
        };
        // Shell 扩展可能重入消息循环，先复制缺少图标的可见路径，查询期间释放状态借用。
        let missing: Vec<_> = {
            let s = self.state.borrow();
            s.layout
                .tiles
                .iter()
                .zip(&s.spec.items)
                .filter(|(r, item)| {
                    r.intersects(s.layout.viewport) && !surface.has_icon(&item.path)
                })
                .map(|(_, item)| (item.path.clone(), item.custom_icon.clone()))
                .collect()
        };
        let mut loaded: HashMap<_, _> = missing
            .into_iter()
            .filter_map(|(path, custom)| {
                (self.loader)(&path, custom.as_deref()).map(|icon| (path, icon))
            })
            .collect();
        if !self.alive.get() {
            return Ok(());
        }
        let s = self.state.borrow();
        let b = s.spec.bounds;
        surface.resize(b.width as u32, b.height as u32)?;
        let items: Vec<_> = s
            .spec
            .items
            .iter()
            .map(|i| FenceRenderItem {
                path: &i.path,
                label: &i.label,
                is_dir: i.is_dir,
                is_offline: i.is_offline,
            })
            .collect();
        let state = FenceRenderState {
            title: s.title(),
            accent_override: if s.palette.high_contrast {
                None
            } else {
                s.spec.accent_override
            },
            items: &items,
            header_hovered: s.header_hovered,
            locked: s.spec.settings.locked,
            back_button_hovered: s.back_button_hovered,
            menu_button_hovered: s.menu_button_hovered,
            hovered_tile: s.hovered_tile,
            selected_tiles: &s.selected_tiles,
            marquee: s
                .marquee
                .as_ref()
                .map(|m| marquee_rect(&s.layout, m.start, m.end)),
            rolled_up: s.spec.rolled_up && !s.hover_unrolled && s.animation.is_none(),
            drop_active: s.drop_active || s.highlighted,
            insertion: s.insertion,
            is_portal: s.spec.is_portal,
            can_go_up: s.spec.can_go_up,
            dpi: s.dpi,
        };
        surface.render(&state, &s.layout, &s.palette, &mut |path| {
            loaded.remove(path)
        })
    }
    fn persist(&self) {
        let s = self.state.borrow();
        let event = FenceEvent::Geometry {
            id: s.spec.id,
            bounds: FenceBounds {
                height: s.expanded_height,
                ..s.spec.bounds
            },
            rolled_up: s.spec.rolled_up,
        };
        drop(s);
        (self.emit)(event);
    }
    fn timer(&self) {
        // SAFETY: 使用本窗口的 WM_TIMER，不传回调指针。
        if unsafe { SetTimer(Some(self.hwnd), TIMER, 15, None) } == 0 {
            self.tick(true);
        }
    }
    fn inside(&self) -> bool {
        let mut pt = POINT::default();
        let mut r = RECT::default();
        // SAFETY: 两个输出缓冲区均在本栈帧内有效。
        unsafe {
            IsWindowVisible(self.hwnd).as_bool()
                && GetCursorPos(&mut pt).is_ok()
                && GetWindowRect(self.hwnd, &mut r).is_ok()
                && pt.x >= r.left
                && pt.x < r.right
                && pt.y >= r.top
                && pt.y < r.bottom
        }
    }
    fn hover(&self, entering: bool) {
        if !self.alive.get() {
            return;
        }
        {
            let s = self.state.borrow();
            if !s.spec.rolled_up && s.hover_timer.is_none() {
                return;
            }
        }
        let inside = self.inside();
        let mut s = self.state.borrow_mut();
        let busy = s.menu_active
            || s.drag.is_some()
            || s.scrubbing
            || s.marquee.is_some()
            || s.press.is_some()
            || s.resizing
            || s.drop_active
            || s.highlighted;
        let next = if !s.spec.rolled_up || busy {
            None
        } else if s.hover_unrolled {
            // 捕获和菜单循环可能吞掉离开消息，仅在临时展开时复查。
            Some(if inside && s.spec.settings.hover_unroll {
                HOVER_CHECK_TIMER
            } else {
                HOVER_CLOSE_TIMER
            })
        } else {
            (entering && inside && s.spec.settings.hover_unroll && s.animation.is_none())
                .then_some(HOVER_OPEN_TIMER)
        };
        if next == s.hover_timer {
            return;
        }
        // SAFETY: 计时器只绑定当前窗口，不保存回调或状态指针。
        unsafe {
            if let Some(id) = s.hover_timer.take() {
                let _ = KillTimer(Some(self.hwnd), id);
            }
            if let Some(id) = next {
                if SetTimer(
                    Some(self.hwnd),
                    id,
                    match id {
                        HOVER_OPEN_TIMER => 180,
                        HOVER_CLOSE_TIMER => 260,
                        _ => 100,
                    },
                    None,
                ) != 0
                {
                    s.hover_timer = next;
                } else if s.hover_unrolled {
                    // 无法继续检查鼠标位置时，结束临时展开。
                    s.hover_unrolled = false;
                    drop(s);
                    self.animate();
                }
            }
        }
    }
    fn hover_timeout(&self, id: usize) {
        if self.state.borrow().hover_timer != Some(id) {
            return;
        }
        self.hover(true);
        let mut s = self.state.borrow_mut();
        if s.hover_timer != Some(id) {
            return;
        }
        // SAFETY: 只停止本窗口已登记的悬停计时器。
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
        s.hover_timer = None;
        s.hover_unrolled = id == HOVER_OPEN_TIMER;
        drop(s);
        self.animate();
    }
    fn toggle(&self) {
        let rolled_up = !self.state.borrow().spec.rolled_up;
        self.set_rolled_up(rolled_up);
        self.persist();
    }
    fn set_rolled_up(&self, rolled_up: bool) {
        let mut s = self.state.borrow_mut();
        let changed = s.spec.rolled_up != rolled_up || s.hover_unrolled;
        s.spec.rolled_up = rolled_up;
        s.hover_unrolled = false;
        drop(s);
        self.hover(false);
        if !changed {
            return;
        }
        self.animate();
    }
    fn animate(&self) {
        let mut s = self.state.borrow_mut();
        s.animation = Some(Animation {
            start: Instant::now(),
            from: s.spec.bounds.height,
            to: if s.spec.rolled_up && !s.hover_unrolled {
                s.px(36)
            } else {
                s.expanded_height
            },
        });
        s.scroll_goal = s.scroll_y;
        drop(s);
        if desktop_host::animations_enabled() {
            self.timer();
        } else {
            self.tick(true);
        }
    }
    fn track_edge(&self, x: i32, y: i32) {
        let mut s = self.state.borrow_mut();
        let was_scrolling = s.edge_pointer.is_some();
        let active = s.marquee.is_some() || s.press.as_ref().is_some_and(|p| p.active);
        s.edge_pointer =
            (active && s.animation.is_none() && s.edge_step(x, y) != 0).then_some((x, y));
        if !was_scrolling && s.edge_pointer.is_some() {
            s.scroll_goal = s.scroll_y;
            drop(s);
            self.timer();
        }
    }

    fn tick(&self, finish: bool) {
        let mut s = self.state.borrow_mut();
        let mut done = false;
        let mut moved = None;
        if finish || s.animation.is_some() {
            s.edge_pointer = None;
        }
        let mut next = None;
        if let Some(a) = &s.animation {
            let t = if finish {
                1.
            } else {
                (a.start.elapsed().as_secs_f32() / 0.16).min(1.)
            };
            let height = a.to + ((a.from - a.to) as f32 * (1. - t).powi(3)).round() as i32;
            next = Some(FenceBounds {
                height,
                ..s.spec.bounds
            });
            if t >= 1. {
                s.animation = None;
                done = true;
            }
        } else {
            if let Some((x, y)) = s.edge_pointer {
                let step = s.edge_step(x, y);
                if step == 0 {
                    s.edge_pointer = None;
                } else {
                    s.scroll_y += step;
                    s.scroll_goal = s.scroll_y;
                    if let Some(m) = &mut s.marquee {
                        m.start.1 -= step;
                    }
                    moved = Some((x, y, s.marquee.is_some()));
                }
            }
            let delta = s.scroll_goal - s.scroll_y;
            s.scroll_y += if finish {
                delta
            } else {
                delta.signum() * ((delta.abs() + 2) / 3)
            };
        }
        s.layout();
        let stop = s.edge_pointer.is_none() && s.animation.is_none() && s.scroll_y == s.scroll_goal;
        drop(s);
        if let Some((x, y, marquee)) = moved {
            if marquee {
                self.update_marquee(x, y);
            } else {
                self.tile_motion(x, y, false);
            }
        }
        if stop {
            // SAFETY: 仅取消本窗口的动画计时器。
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
        }
        if let Some(b) = next {
            let _ = position(self.hwnd, b);
        }
        self.invalidate();
        if done {
            self.hover(false);
        }
    }
    fn tile_motion(&self, x: i32, y: i32, release: bool) {
        let mut point = POINT { x, y };
        // SAFETY: 消息坐标来自当前客户区，命中测试使用真实窗口层级。
        let hit = unsafe {
            if !ClientToScreen(self.hwnd, &mut point).as_bool() {
                return;
            }
            WindowFromPoint(point)
        };
        let mut s = self.state.borrow_mut();
        let Some(press) = s.press.as_mut() else {
            return;
        };
        // SAFETY: 仅读取系统拖动阈值。
        let (dx, dy) = unsafe {
            (
                GetSystemMetrics(SM_CXDRAG).max(5),
                GetSystemMetrics(SM_CYDRAG).max(5),
            )
        };
        press.active |= (x - press.start.x).abs() > dx || (y - press.start.y).abs() > dy;
        if !press.active {
            if release && let Some(i) = press.collapse_to {
                s.selected_tiles = vec![i];
            }
            return;
        }
        let id = s.spec.id;
        let insertion = match s.layout.hit_test(x, y) {
            HitTarget::Tile(i) if hit == self.hwnd && !s.selected_tiles.contains(&i) => Some(i),
            _ => None,
        };
        s.insertion = insertion;
        s.hovered_tile = None;
        let sibling = WINDOWS
            .with_borrow(|all| all.get(&(hit.0 as isize)).and_then(Weak::upgrade))
            .is_some_and(|rt| rt.hwnd != self.hwnd && !rt.state.borrow().spec.is_portal);
        let event = if release {
            let paths = s
                .spec
                .items
                .iter()
                .enumerate()
                .filter(|(i, _)| s.selected_tiles.contains(i))
                .map(|(_, e)| e.path.to_string_lossy().into_owned())
                .collect();
            if sibling {
                Some(FenceEvent::MoveItemsToPoint {
                    from_id: id,
                    paths,
                    screen_x: point.x,
                    screen_y: point.y,
                })
            } else {
                insertion.map(|i| FenceEvent::ReorderItems {
                    id,
                    paths,
                    target_path: s.spec.items[i].path.to_string_lossy().into_owned(),
                })
            }
        } else {
            None
        };
        drop(s);
        Self::highlight((sibling && !release).then_some(hit));
        self.invalidate();
        if let Some(e) = event {
            (self.emit)(e);
        }
    }
    fn highlight(target: Option<HWND>) {
        // 提示窗口会同步回调，期间允许 WM_NCDESTROY 修改窗口表。
        let windows =
            WINDOWS.with_borrow(|all| all.values().filter_map(Weak::upgrade).collect::<Vec<_>>());
        for rt in windows {
            if !rt.alive.get() {
                continue;
            }
            let mut s = rt.state.borrow_mut();
            let active = target == Some(rt.hwnd);
            if s.highlighted != active {
                s.highlighted = active;
                drop(s);
                rt.hide_tooltip();
                rt.hover(false);
                rt.invalidate();
            }
        }
    }
    fn update_marquee(&self, x: i32, y: i32) {
        let mut s = self.state.borrow_mut();
        let State {
            marquee,
            layout,
            selected_tiles,
            ..
        } = &mut *s;
        let Some(m) = marquee else { return };
        m.end = (x, y);
        *selected_tiles = tiles_in_scrolled_marquee(layout, m.start, m.end);
        selected_tiles.extend_from_slice(&m.initial);
        selected_tiles.sort_unstable();
        selected_tiles.dedup();
        self.invalidate();
    }

    fn type_char(&self, unit: u16) {
        // SAFETY: 仅查询当前输入队列中的修饰键。
        if unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 || GetKeyState(VK_MENU.0 as i32) < 0 } {
            return;
        }
        let mut s = self.state.borrow_mut();
        if s.layout.tiles.is_empty()
            || s.scrubbing
            || s.marquee.is_some()
            || s.press.is_some()
            || s.drag.is_some()
        {
            return;
        }
        let now = Instant::now();
        if now.duration_since(s.typeahead_at) > Duration::from_millis(900) {
            s.typeahead.clear();
            s.high_surrogate = None;
        }
        // Unicode 窗口按 UTF-16 码元接收 WM_CHAR。
        let high = s.high_surrogate.take();
        let ch = match unit {
            0xd800..=0xdbff => {
                s.high_surrogate = Some(unit);
                s.typeahead_at = now;
                return;
            }
            0xdc00..=0xdfff => char::decode_utf16(high.into_iter().chain([unit]))
                .next()
                .and_then(|r| r.ok()),
            _ => char::from_u32(unit.into()),
        };
        let Some(ch) = ch.filter(|c| !c.is_control()) else {
            return;
        };
        s.typeahead_at = now;
        // 连按同一字母保持单字符查询，依次跳到下一项。
        if !s.typeahead.eq_ignore_ascii_case(&ch.to_string()) {
            s.typeahead.push(ch);
        }
        let labels: Vec<_> = s
            .spec
            .items
            .iter()
            .map(|item| item.label.as_str())
            .collect();
        if let Some(i) =
            find_typeahead_match(&labels, &s.typeahead, s.selected_tiles.last().copied())
        {
            s.select_visible(i);
            drop(s);
            self.invalidate();
        }
    }

    fn key_down(&self, key: VIRTUAL_KEY) -> bool {
        if key == VK_ESCAPE {
            self.end_press();
            let mut s = self.state.borrow_mut();
            s.selected_tiles.clear();
            s.selection_anchor = None;
            s.typeahead.clear();
            drop(s);
            self.invalidate();
            return true;
        }
        let mut s = self.state.borrow_mut();
        if s.scrubbing || s.marquee.is_some() || s.press.is_some() || s.drag.is_some() {
            return false;
        }
        let direction = match key {
            VK_LEFT => Some((-1, 0)),
            VK_RIGHT => Some((1, 0)),
            VK_UP => Some((0, -1)),
            VK_DOWN => Some((0, 1)),
            _ => None,
        };
        let current = s.selected_tiles.last().copied();
        if let Some((dx, dy)) = direction {
            if let Some(i) = move_selection(&s.layout, current, dx, dy) {
                s.typeahead.clear();
                s.select_visible(i);
                self.invalidate();
            }
            return true;
        }
        let id = s.spec.id;
        let portal = s.spec.is_portal;
        // SAFETY: 只查询当前线程输入队列中的修饰键。
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        // SAFETY: 只查询本线程的 Shift 状态。
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let paths = || {
            s.selected_tiles
                .iter()
                .map(|&i| s.spec.items[i].path.clone())
                .collect()
        };
        let event = match key {
            VK_A if ctrl => {
                s.selected_tiles = (0..s.spec.items.len()).collect();
                self.invalidate();
                return true;
            }
            VK_F2 => match s.selected_tiles.as_slice() {
                [] => FenceEvent::Rename(id),
                &[i] if !portal => FenceEvent::RenameItem(id, s.spec.items[i].path.clone()),
                _ => return false,
            },
            VK_Z if ctrl && !shift => FenceEvent::Undo,
            VK_Y | VK_Z if ctrl => FenceEvent::Redo,
            VK_BACK if portal && s.spec.can_go_up => FenceEvent::GoUp(id),
            VK_C if ctrl && current.is_some() => FenceEvent::CopyPaths(paths()),
            VK_DELETE if !portal && current.is_some() => FenceEvent::RemoveItems(id, paths()),
            VK_RETURN => {
                let Some(i) = current else { return false };
                let item = s.spec.items[i].clone();
                if !ctrl {
                    drop(s);
                    self.open(id, item, portal);
                    return true;
                }
                if shift {
                    FenceEvent::RunAsAdmin(item.path)
                } else {
                    FenceEvent::RevealInExplorer(item.path)
                }
            }
            _ => return false,
        };
        drop(s);
        (self.emit)(event);
        true
    }
    fn end_press(&self) {
        let mut s = self.state.borrow_mut();
        s.edge_pointer = None;
        let scrubbing = std::mem::take(&mut s.scrubbing);
        let marquee = s.marquee.take();
        if s.press.take().is_none() && marquee.is_none() && !scrubbing {
            return;
        }
        s.insertion = None;
        drop(s);
        Self::highlight(None);
        self.invalidate();
        // SAFETY: 只释放本窗口仍然持有的鼠标捕获。
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
    fn scrub(&self, y: i32) {
        let mut s = self.state.borrow_mut();
        let scroll = scroll_from_track_y(&s.layout, y);
        s.scroll_goal = scroll;
        if s.scroll_y != scroll {
            s.scroll_y = scroll;
            s.layout();
        }
        drop(s);
        self.invalidate();
    }
    fn mouse_move(&self, x: i32, y: i32) {
        if self.state.borrow().scrubbing {
            self.scrub(y);
            return;
        }
        // SAFETY: 跟踪结构只在本次调用期间使用。
        unsafe {
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                ..Default::default()
            });
        }
        let mut s = self.state.borrow_mut();
        if s.marquee.is_some() {
            drop(s);
            self.update_marquee(x, y);
            self.track_edge(x, y);
            return;
        }
        if s.press.is_some() {
            drop(s);
            self.tile_motion(x, y, false);
            self.track_edge(x, y);
            return;
        }
        let Some(offset) = s.drag else {
            let target = s.layout.hit_test(x, y);
            let header = s.layout.header.contains(x, y);
            let menu = target == HitTarget::MenuButton;
            let tile = match target {
                HitTarget::Tile(i) => Some(i),
                _ => None,
            };
            let back = s.over_back(x, y);
            if back != s.back_button_hovered
                || tile != s.hovered_tile
                || header != s.header_hovered
                || menu != s.menu_button_hovered
            {
                s.back_button_hovered = back;
                s.header_hovered = header;
                s.menu_button_hovered = menu;
                s.hovered_tile = tile;
                self.invalidate();
            }
            return;
        };
        let mut b = s.spec.bounds;
        let id = s.spec.id;
        let threshold = s
            .spec
            .settings
            .snap_to_edges
            .then(|| s.px(s.spec.settings.snap_distance));
        drop(s);
        let mut cursor = POINT::default();
        // SAFETY: 拖动时使用屏幕坐标，避免吸附造成累计偏移。
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return;
        }
        b.x = cursor.x - offset.x;
        b.y = cursor.y - offset.y;
        let area = desktop_host::enumerate_monitor_work_areas()
            .into_iter()
            .map(|(a, _)| a)
            .min_by_key(|a| {
                let dx = cursor.x - cursor.x.clamp(a.x, a.right());
                let dy = cursor.y - cursor.y.clamp(a.y, a.bottom());
                i64::from(dx).pow(2) + i64::from(dy).pow(2)
            })
            .unwrap_or_else(|| desktop_host::primary_work_area().0);
        if let Some(distance) = threshold {
            b = snap_bounds(b, &(self.siblings)(id), area, distance);
        }
        if self.alive.get() {
            let _ = position(self.hwnd, clamp_bounds(b, area, 1, 1));
        }
    }
    fn click(&self, x: i32, y: i32, double: bool) {
        let mut s = self.state.borrow_mut();
        s.typeahead.clear();
        let id = s.spec.id;
        match s.layout.hit_test(x, y) {
            HitTarget::Header if s.over_back(x, y) => {
                drop(s);
                if !double {
                    (self.emit)(FenceEvent::GoUp(id));
                }
            }
            HitTarget::Header if double => {
                drop(s);
                self.toggle();
            }
            HitTarget::MenuButton if !double => {
                let button = s.layout.menu_button_rect;
                drop(s);
                self.menu(
                    x,
                    y,
                    Some(POINT {
                        x: button.x,
                        y: button.bottom(),
                    }),
                );
            }
            HitTarget::FoldButton if !double => {
                drop(s);
                self.toggle();
            }
            HitTarget::Header if !s.spec.settings.locked => {
                s.drag = Some(POINT { x, y });
                drop(s);
                // SAFETY: 抬起或失去捕获时结束拖动。
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            HitTarget::Tile(i) if double => {
                let item = s.spec.items[i].clone();
                let portal = s.spec.is_portal;
                drop(s);
                self.open(id, item, portal);
            }
            HitTarget::Tile(i) => {
                // SAFETY: 查询当前输入队列中的 Ctrl 状态。
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                // SAFETY: 查询当前输入队列中的 Shift 状态。
                if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 {
                    let range =
                        select_range(s.selection_anchor.unwrap_or(0), i, s.spec.items.len());
                    if ctrl {
                        s.selected_tiles.extend(range);
                        s.selected_tiles.sort_unstable();
                        s.selected_tiles.dedup();
                    } else {
                        s.selected_tiles = range;
                    }
                    drop(s);
                    self.invalidate();
                    return;
                }
                s.selection_anchor = Some(i);
                let selected = s.selected_tiles.iter().position(|&v| v == i);
                if ctrl && let Some(k) = selected {
                    s.selected_tiles.remove(k);
                } else {
                    let draggable = !s.spec.is_portal && !s.spec.settings.locked;
                    if selected.is_none() || !draggable {
                        if !ctrl {
                            s.selected_tiles.clear();
                        }
                        s.selected_tiles.push(i);
                    }
                    if draggable {
                        s.press = Some(TilePress {
                            start: POINT { x, y },
                            active: false,
                            collapse_to: (!ctrl).then_some(i),
                        });
                        drop(s);
                        // SAFETY: 按下时捕获以跟踪跨窗移动，越过阈值后才启动拖放。
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                }
                self.invalidate();
            }
            HitTarget::Scrollbar => {
                s.scrubbing = true;
                s.hovered_tile = None;
                drop(s);
                // SAFETY: 捕获当前窗口的拖动，抬起或取消时由 end_press 释放。
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.scrub(y);
            }
            HitTarget::ContentEmpty => {
                // SAFETY: 仅在按下时读取 Ctrl，回拖时沿用初始选区。
                if unsafe { GetKeyState(VK_CONTROL.0 as i32) } >= 0 {
                    s.selected_tiles.clear();
                    s.selection_anchor = None;
                }
                s.scroll_goal = s.scroll_y;
                s.hovered_tile = None;
                s.marquee = Some(Marquee {
                    start: (x, y),
                    end: (x, y),
                    initial: s.selected_tiles.clone(),
                });
                drop(s);
                // SAFETY: 抬起、取消或失去捕获时统一结束框选。
                unsafe {
                    SetCapture(self.hwnd);
                }

                self.invalidate();
            }
            _ => {}
        }
    }
    fn open(&self, id: usize, item: FenceItem, portal: bool) {
        if portal && item.is_dir {
            (self.emit)(FenceEvent::EnterDirectory(id, item.path));
        } else {
            (self.emit)(FenceEvent::OpenItem(item.path));
        }
    }
    fn menu(&self, x: i32, y: i32, anchor: Option<POINT>) {
        self.state.borrow_mut().menu_active = true;
        self.hover(false);
        self.show_menu(x, y, anchor);
        self.state.borrow_mut().menu_active = false;
        self.hover(false);
    }
    fn show_menu(&self, x: i32, y: i32, anchor: Option<POINT>) {
        let s = self.state.borrow();
        let id = s.spec.id;
        let portal = s.spec.is_portal;
        let target = s.layout.hit_test(x, y);
        let paths = match target {
            HitTarget::Tile(i) if s.selected_tiles.contains(&i) => s
                .selected_tiles
                .iter()
                .map(|&j| s.spec.items[j].path.clone())
                .collect(),
            HitTarget::Tile(i) => vec![s.spec.items[i].path.clone()],
            _ => vec![],
        };
        let item = match target {
            HitTarget::Tile(i) => Some(s.spec.items[i].clone()),
            _ => None,
        };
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
        let material_at = |i: usize| i.checked_sub(1).map(|j| super::tray::MATERIALS[j]);
        const OPACITY_BASE: usize = 23;
        let opacity_at = |i: usize| i.checked_sub(1).map(|j| super::tray::OPACITIES[j]);
        const NEW_GROUP: usize = 30;
        const GROUP_BASE: usize = 31;
        let labels: &[&str] = if item.is_some() {
            &[
                t("打开", "Open"),
                t("以管理员身份运行", "Run as administrator"),
                t("打开文件所在位置", "Open file location"),
                t("复制路径", "Copy paths"),
                t("属性", "Properties"),
                t("从分组移除", "Remove from fence"),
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
                    (7, t("重命名…", "Rename...")),
                    (8, t("更换图标…", "Change Icon...")),
                    (9, t("恢复默认图标", "Reset Default Icon")),
                ] {
                    if cmd != 9 || tile.custom_icon.is_some() {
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
                if portal {
                    let open = to_wide(i18n::open_portal_folder());
                    let _ = AppendMenuW(menu, MF_STRING, 7, windows::core::PCWSTR(open.as_ptr()));
                } else {
                    let add = to_wide(i18n::add_files());
                    let _ = AppendMenuW(menu, MF_STRING, 8, windows::core::PCWSTR(add.as_ptr()));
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
                let [acrylic, mica, alt] = i18n::material_labels();
                let materials = [t("跟随全局", "Follow Global"), acrylic, mica, alt];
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
                1 => self.open(id, item, portal),
                2 => (self.emit)(FenceEvent::RunAsAdmin(item.path)),
                3 => (self.emit)(FenceEvent::RevealInExplorer(item.path)),
                4 => (self.emit)(FenceEvent::CopyPaths(paths)),
                5 => (self.emit)(FenceEvent::ShowProperties(item.path)),
                6 => (self.emit)(FenceEvent::RemoveItems(id, paths)),
                7 => (self.emit)(FenceEvent::RenameItem(id, item.path)),
                8 => (self.emit)(FenceEvent::ChangeIcon(id, item.path)),
                9 => (self.emit)(FenceEvent::ResetIcon(item.path)),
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
                2 => (self.emit)(FenceEvent::Rename(id)),
                3 => (self.emit)(FenceEvent::Rules(id)),
                4 => (self.emit)(FenceEvent::Refresh(id)),
                5 => (self.emit)(FenceEvent::Delete(id)),
                8 if !portal => (self.emit)(FenceEvent::AddFiles(id)),
                7 if portal => (self.emit)(FenceEvent::OpenPortalFolder(id)),
                6 if can_go_up => (self.emit)(FenceEvent::GoRoot(id)),
                28..=31 => (self.emit)(FenceEvent::SetBackdrop(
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
                    ][(cmd - 10) as usize],
                )),
                20..=22 => (self.emit)(FenceEvent::Sort(id, (cmd - 20) as usize)),
                _ => {}
            }
        }
    }
    fn hit(&self, mut pt: POINT) -> LRESULT {
        // SAFETY: WM_NCHITTEST 提供屏幕坐标。
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let s = self.state.borrow();
        let b = s.spec.bounds;
        // 滑块所在区域优先接收点击，最外侧仍可缩放。
        if s.over_back(pt.x, pt.y)
            || (pt.x < b.width - s.px(3)
                && s.layout.scrollbar.is_some_and(|r| r.contains(pt.x, pt.y)))
        {
            return LRESULT(HTCLIENT as isize);
        }
        let edge = hit_test_resize_edge(pt.x, pt.y, b.width, b.height, s.px(6));
        let ht = match edge {
            _ if s.spec.settings.locked || s.animation.is_some() => HTCLIENT,
            ResizeEdge::Left => HTLEFT,
            ResizeEdge::Right => HTRIGHT,
            _ if s.spec.rolled_up => HTCLIENT,
            ResizeEdge::Top => HTTOP,
            ResizeEdge::Bottom => HTBOTTOM,
            ResizeEdge::TopLeft => HTTOPLEFT,
            ResizeEdge::TopRight => HTTOPRIGHT,
            ResizeEdge::BottomLeft => HTBOTTOMLEFT,
            ResizeEdge::BottomRight => HTBOTTOMRIGHT,
            ResizeEdge::None => HTCLIENT,
        };
        LRESULT(ht as isize)
    }
}
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let default = || {
        // SAFETY: 原样转交当前消息。
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    };
    let Some(rt) = WINDOWS.with_borrow(|map| map.get(&(hwnd.0 as isize)).and_then(Weak::upgrade))
    else {
        return default();
    };
    if matches!(
        msg,
        WM_MOUSELEAVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_MBUTTONUP
            | WM_CHAR
            | WM_KEYDOWN
            | WM_MOUSEWHEEL
            | WM_CANCELMODE
            | WM_ENTERSIZEMOVE
            | WM_SHOWWINDOW
    ) {
        rt.hide_tooltip();
    }
    let x = l.0 as i16 as i32;
    let y = (l.0 >> 16) as i16 as i32;
    match msg {
        // 分组由应用统一管理，Alt+F4 不能单独销毁仍在使用的句柄。
        WM_CLOSE => {}
        WM_DESTROY => {
            rt.alive.set(false);
            // SAFETY: 这些编号仅用于本窗口，无需借用可能正被回调使用的状态。
            for id in [
                TIMER,
                HIDE_TIMER,
                HOVER_OPEN_TIMER,
                HOVER_CLOSE_TIMER,
                HOVER_CHECK_TIMER,
            ] {
                unsafe {
                    let _ = KillTimer(Some(hwnd), id);
                }
            }
            if rt.registered.replace(false) {
                let _ = drop_target::revoke_drop_target(hwnd);
            }
        }
        WM_NCDESTROY => {
            WINDOWS.with_borrow_mut(|map| map.remove(&(hwnd.0 as isize)));
            return default();
        }
        _ if !rt.alive.get() => return default(),
        WM_WINDOWPOSCHANGING => {
            let s = rt.state.borrow();
            if !s.resizing && s.drag.is_none() {
                // SAFETY: 当前消息携带可写 WINDOWPOS。
                unsafe {
                    desktop_host::keep_at_bottom_in_windowposchanging(l);
                }
            }
            drop(s);
            return default();
        }
        // 仅在用户主动点击时接收键盘输入，显示和刷新仍不抢焦点。
        WM_MOUSEACTIVATE if (l.0 >> 16) as u32 == WM_LBUTTONDOWN => {
            return LRESULT(MA_ACTIVATE as isize);
        }
        WM_NCHITTEST => return rt.hit(POINT { x, y }),
        WM_GETMINMAXINFO => {
            let s = rt.state.borrow();
            // SAFETY: 此消息的 lParam 指向系统提供的尺寸约束。
            unsafe {
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: s.px(144),
                    y: s.px(if s.spec.rolled_up { 36 } else { 72 }),
                };
            }
        }
        WM_ENTERSIZEMOVE => rt.state.borrow_mut().resizing = true,
        WM_EXITSIZEMOVE => {
            rt.state.borrow_mut().resizing = false;
            rt.hover(false);
            desktop_host::pin_to_desktop_bottom(hwnd);
            rt.persist();
        }
        WM_MOVE => {
            let mut s = rt.state.borrow_mut();
            s.spec.bounds.x = x;
            s.spec.bounds.y = y;
        }
        WM_DPICHANGED => {
            // SAFETY: 在消息返回前复制建议矩形。
            let rect = unsafe { *(l.0 as *const RECT) };
            let mut s = rt.state.borrow_mut();
            let dpi = w.0 as u16 as u32;
            if dpi == 0 {
                drop(s);
                return default();
            }
            s.expanded_height = scale_for_dpi(s.expanded_height, s.dpi, dpi);
            s.dpi = dpi;
            let animating = s.animation.take().is_some();
            s.layout();
            // 动画中建议矩形只反映当前帧，不能用它替代展开目标。
            let height = if s.spec.rolled_up && !s.hover_unrolled {
                s.px(36).min(s.expanded_height)
            } else if s.hover_unrolled || animating {
                s.expanded_height
            } else {
                rect.bottom - rect.top
            };
            drop(s);
            let _ = position(
                hwnd,
                FenceBounds {
                    x: rect.left,
                    y: rect.top,
                    width: rect.right - rect.left,
                    height,
                },
            );
            if animating {
                // 动画被 DPI 切换终止，补上正常结束时的悬停检查。
                rt.hover(false);
            }
            rt.invalidate();
        }
        // 合并密集的尺寸变更，在下一次 WM_PAINT 统一调整交换链并提交。
        WM_SIZE if w.0 != SIZE_MINIMIZED as usize => {
            let mut s = rt.state.borrow_mut();
            s.spec.bounds.width = x as u16 as i32;
            s.spec.bounds.height = y as u16 as i32;
            if !s.spec.rolled_up && s.animation.is_none() {
                s.expanded_height = s.spec.bounds.height;
            }
            s.layout();
            drop(s);
            rt.invalidate();
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: 配对验证更新区域，实际绘制由合成表面完成。
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            if let Err(err) = rt.paint() {
                if is_device_lost(&err) {
                    (rt.emit)(FenceEvent::DeviceLost);
                } else {
                    eprintln!("分组绘制失败：{err}");
                }
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            rt.mouse_move(x, y);
            if let Some(tip) = &rt.tooltip {
                tip.mouse_move(&rt.state, w, l);
            }
            rt.hover(true);
        }
        WM_TIMER if w.0 == HOVER_CHECK_TIMER => rt.hover(false),
        WM_TIMER if matches!(w.0, HOVER_OPEN_TIMER | HOVER_CLOSE_TIMER) => rt.hover_timeout(w.0),
        WM_MOUSELEAVE => {
            rt.hover(false);
            let mut s = rt.state.borrow_mut();
            s.hovered_tile = None;
            s.back_button_hovered = false;
            s.header_hovered = false;
            s.menu_button_hovered = false;
            drop(s);
            rt.invalidate();
        }
        WM_CHAR => rt.type_char(w.0 as u16),
        WM_MBUTTONUP => {
            let s = rt.state.borrow();
            if let HitTarget::Tile(i) = s.layout.hit_test(x, y) {
                let path = s.spec.items[i].path.clone();
                drop(s);
                (rt.emit)(FenceEvent::RevealInExplorer(path));
            }
        }
        WM_KEYDOWN if rt.key_down(VIRTUAL_KEY(w.0 as u16)) => {}
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            // SAFETY: 仅用户点击时将焦点交给本线程的分组窗口。
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
            rt.click(x, y, msg == WM_LBUTTONDBLCLK);
        }
        WM_CANCELMODE => {
            rt.end_press();
            rt.hover(false);
            return default();
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if rt.state.borrow().scrubbing {
                if msg == WM_LBUTTONUP {
                    rt.scrub(y);
                }
                rt.end_press();
            } else if rt.state.borrow().marquee.is_some() {
                if msg == WM_LBUTTONUP {
                    rt.update_marquee(x, y);
                }
                rt.end_press();
            } else if rt.state.borrow().press.is_some() {
                if msg == WM_LBUTTONUP {
                    rt.tile_motion(x, y, true);
                }
                rt.end_press();
            }
            let dragging = rt.state.borrow_mut().drag.take().is_some();
            rt.hover(false);
            if dragging {
                if msg == WM_LBUTTONUP {
                    // SAFETY: 只释放本次标题拖动持有的捕获。
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                desktop_host::pin_to_desktop_bottom(hwnd);
                rt.persist();
            }
        }
        WM_RBUTTONUP => {
            rt.menu(x, y, None);
        }
        WM_MOUSEWHEEL => {
            let mut s = rt.state.borrow_mut();
            if !s.scrubbing
                && s.marquee.is_none()
                && s.layout.max_scroll > 0
                && s.animation.is_none()
            {
                let delta = (w.0 >> 16) as i16 as i32;
                s.scroll_goal =
                    (s.scroll_goal - delta * s.px(72) / 120).clamp(0, s.layout.max_scroll);
                s.hovered_tile = None;
                drop(s);
                rt.timer();
            }
        }
        WM_TIMER if w.0 == HIDE_TIMER => {
            // SAFETY: 仅在定时器仍有效时隐藏，忽略已取消的排队消息。
            unsafe {
                if KillTimer(Some(hwnd), HIDE_TIMER).is_ok() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
        WM_TIMER if w.0 == TIMER => rt.tick(false),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED | WM_THEMECHANGED => {
            let mut s = rt.state.borrow_mut();
            s.apply_theme();
            let id = s.spec.id;
            drop(s);
            rt.material();
            rt.invalidate();
            (rt.emit)(FenceEvent::ThemeChanged(id));
        }
        _ => return default(),
    }
    LRESULT(0)
}
