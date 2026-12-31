use super::{
    d2d::{D2dShared, IconLoader, SearchSurface, is_device_lost},
    desktop_host, dwm,
    fence_window::{FenceEvent, FenceWindow},
    theme::{self, ColorRgba, FluentPalette},
    to_wide,
};
use crate::model::i18n::{self, t};
use crate::model::{
    config::Config,
    groups,
    layout::quick_search_scale,
    rules::{SearchKey, disambiguate_labels, quick_matches},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    io,
    path::PathBuf,
    ptr::{null, null_mut},
    rc::Rc,
};
use windows::Win32::{
    Foundation::HWND as NativeWindow,
    UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_GETSEL, EM_POSFROMCHAR},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) fn row_bounds(index: usize, width: f32, scale: f32) -> [f32; 4] {
    let y = (62. + 48. * index as f32) * scale;
    [9. * scale, y, width - 9. * scale, y + 46. * scale]
}

fn search_palette(config: &Config) -> FluentPalette {
    theme::resolve_palette_for_backdrop(
        config.settings.theme_mode,
        config.settings.fence_opacity.clamp(0.45, 1.0),
        config.settings.backdrop,
    )
}

const UPDATE: u32 = WM_APP + 5;
thread_local! {
    static COLORS: Cell<(u32,u32)> = const { Cell::new((0,0)) };
}
pub(super) struct SearchRow {
    pub path: PathBuf,
    pub custom_icon: Option<PathBuf>,
    original_name: String,
    pub name: String,
    pub group: String,
    pub accent: Option<ColorRgba>,
    pub is_offline: bool,
    key: SearchKey,
    usage: (u32, u64),
}
struct Window {
    hwnd: HWND,
    font: HFONT,
}
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: 在 UI 线程先销毁使用字体的子控件。
        unsafe {
            DestroyWindow(self.hwnd);
            if !self.font.is_null() {
                DeleteObject(self.font);
            }
        }
    }
}
#[derive(Default, PartialEq)]
struct EditState {
    query: String,
    selection: (usize, usize),
    caret: usize,
    first: usize,
    focused: bool,
}

pub struct QuickSearch {
    input: EditState,
    surface: RefCell<Option<SearchSurface>>,
    loader: IconLoader,
    emit: Rc<dyn Fn(FenceEvent)>,
    size: (u32, u32),
    window: Window,
    edit: HWND,
    palette: FluentPalette,
    scale: f32,
    entries: Vec<SearchRow>,
    matches: Vec<usize>,
    selected: usize,
    wheel_delta: i32,
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    parent: usize,
) -> LRESULT {
    // SAFETY: 先让同线程 EDIT 完成输入和选区更新，再通知父窗口读取状态。
    unsafe {
        let result = DefSubclassProc(hwnd, msg, w, l);
        if matches!(
            msg,
            WM_KEYDOWN
                | WM_KEYUP
                | WM_CHAR
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_LBUTTONDBLCLK
                | WM_IME_COMPOSITION
                | WM_IME_ENDCOMPOSITION
                | WM_SETFOCUS
                | WM_KILLFOCUS
                | windows::Win32::UI::Controls::EM_SETSEL
        ) || (msg == WM_MOUSEMOVE && w & 1 != 0)
        {
            PostMessageW(parent as HWND, UPDATE, 0, 0);
        }
        result
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if w >> 16 == EN_CHANGE as usize => {
            // SAFETY: 外层循环处理文本变化，避免同步重入渲染。
            unsafe {
                PostMessageW(hwnd, UPDATE, 0, 0);
            }
        }
        WM_CTLCOLOREDIT => {
            let (fg, bg) = COLORS.get();
            let dc = w as HDC;
            // SAFETY: EDIT 提供本次绘制的 DC，系统管理返回的库存刷。
            unsafe {
                SetTextColor(dc, fg);
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                return GetStockObject(DC_BRUSH) as isize;
            }
        }
        WM_ERASEBKGND => return 1,
        WM_CLOSE | WM_ACTIVATE if msg == WM_CLOSE || w as u16 == WA_INACTIVE as u16 => {
            // SAFETY: 仅隐藏当前浮窗，资源由外层循环释放。
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
        _ => {
            // SAFETY: 未处理消息原样转发。
            return unsafe { DefWindowProcW(hwnd, msg, w, l) };
        }
    }
    0
}
impl QuickSearch {
    pub fn show(
        shared: Rc<D2dShared>,
        loader: IconLoader,
        emit: Rc<dyn Fn(FenceEvent)>,
        config: &Config,
        fences: &[FenceWindow],
    ) -> io::Result<Self> {
        let mut cursor = POINT::default();
        // SAFETY: 获取鼠标所在显示器，失败时回退主屏。
        let monitor = unsafe {
            GetCursorPos(&mut cursor);
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
        };
        let (area, dpi) =
            desktop_host::monitor_area(windows::Win32::Graphics::Gdi::HMONITOR(monitor))
                .unwrap_or_else(desktop_host::primary_work_area);
        let palette = search_palette(config);
        let class = to_wide("LiteFencesQuickSearch");
        // SAFETY: 同一进程内注册固定窗口过程，类名在创建期间有效。
        let instance = unsafe { GetModuleHandleW(null()) };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            // SAFETY: 使用系统共享光标。
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
            ..Default::default()
        };
        // SAFETY: 重复注册同一类无影响，创建失败时返回系统错误。
        let hwnd = unsafe {
            RegisterClassW(&wc);
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                class.as_ptr(),
                to_wide(t("快速搜索", "Quick search")).as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                area.x + area.width / 2,
                area.y + area.height / 2,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut window = Window {
            hwnd,
            font: null_mut(),
        };
        // SAFETY: 先在目标屏幕创建隐藏窗口，以窗口实际 DPI 统一布局和命中测试。
        let scale = quick_search_scale(unsafe { GetDpiForWindow(hwnd) }, dpi, area);
        if scale <= 0. {
            return Err(io::Error::other("没有可用的搜索窗口工作区"));
        }
        let px = |n: f32| (n * scale).round() as i32;
        let (width, height) = (px(600.), px(454.));
        // SAFETY: 在创建控件和合成表面前确定最终位置及尺寸。
        if unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                area.x + (area.width - width) / 2,
                area.y + (area.height / 3 - height / 2).max(0),
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: 子控件由父窗口管理，宽字符串只在创建期间使用。
        let edit = unsafe {
            CreateWindowExW(
                0,
                to_wide("EDIT").as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
                px(54.),
                px(19.),
                width - px(80.),
                px(27.),
                hwnd,
                null_mut(),
                instance,
                null(),
            )
        };
        if edit.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: 字体由 Window 持有，提示文本由控件同步复制。
        unsafe {
            window.font = CreateFontW(
                -px(19.),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                to_wide("Segoe UI Variable Text").as_ptr(),
            );
            if window.font.is_null() {
                return Err(io::Error::other("创建快速搜索字体失败"));
            }
            if SetWindowSubclass(edit, Some(edit_proc), 1, hwnd as usize) == 0 {
                return Err(io::Error::other("安装快速搜索输入回调失败"));
            }
            SendMessageW(edit, WM_SETFONT, window.font as usize, 1);
        }
        // 合成层覆盖原生控件，EDIT 继续负责键盘、鼠标和输入法。
        let surface = SearchSurface::create(
            shared,
            NativeWindow(hwnd),
            width as u32,
            height as u32,
            true,
        )
        .map_err(io::Error::other)?;
        let mut search = Self {
            input: EditState::default(),
            surface: RefCell::new(Some(surface)),
            loader,
            emit,
            size: (width as u32, height as u32),
            window,
            edit,
            palette,
            scale,
            entries: vec![],
            matches: vec![],
            selected: 0,
            wheel_delta: 0,
        };
        search.refresh(config, fences)?;
        if desktop_host::animations_enabled()
            && let Some(surface) = search.surface.get_mut()
        {
            let _ = surface.fade_in();
        }
        // SAFETY: 父子窗口均属于当前 UI 线程。
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(edit);
        }
        Ok(search)
    }
    pub fn refresh(&mut self, config: &Config, fences: &[FenceWindow]) -> io::Result<()> {
        self.palette = search_palette(config);
        dwm::apply_window_material(
            NativeWindow(self.window.hwnd),
            config.settings.backdrop,
            &self.palette,
            None,
        );
        let text = if self.palette.high_contrast {
            self.palette.text_primary
        } else if self.palette.is_dark {
            ColorRgba::rgb(255, 255, 255)
        } else {
            ColorRgba::rgb(26, 26, 26)
        };
        COLORS.set((
            text.to_colorref_bgr(),
            self.palette.search_field().to_colorref_bgr(),
        ));
        // SAFETY: 同步调用期间窗口和临时字符串均有效。
        unsafe {
            InvalidateRect(self.edit, null(), 1);
            SetWindowTextW(
                self.window.hwnd,
                to_wide(t("快速搜索", "Quick search")).as_ptr(),
            );
            SendMessageW(
                self.edit,
                windows::Win32::UI::Controls::EM_SETCUEBANNER,
                1,
                to_wide(i18n::quick_search_hint()).as_ptr() as isize,
            );
        }
        let previous = self
            .matches
            .get(self.selected)
            .and_then(|&i| self.entries.get(i))
            .map(|row| row.path.clone());
        self.entries.clear();
        if let Some(surface) = self.surface.get_mut() {
            surface.clear_icons();
        }
        let mut seen = HashSet::new();
        for fence in fences {
            let (group, items, accent) = fence.search_items();
            let group_key = Rc::new(SearchKey::new(&group, ""));
            for item in items {
                let path = item.path.to_string_lossy();
                let id = groups::key(&path);
                if !seen.insert(id.clone()) {
                    continue;
                }
                self.entries.push(SearchRow {
                    usage: config
                        .usage
                        .get(&id)
                        .map_or((0, 0), |u| (u.count, u.last_used)),
                    key: SearchKey::new(&item.label, &path).with_group(group_key.clone()),
                    custom_icon: item.custom_icon,
                    original_name: item.label,
                    name: String::new(),
                    is_offline: item.is_offline,
                    path: item.path,
                    group: group.clone(),
                    accent,
                });
            }
        }
        self.input = self.read_input();
        self.filter(previous)
    }
    fn read_input(&self) -> EditState {
        // SAFETY: 为结尾零额外分配一个字符，控件与调用方同线程。
        let query = unsafe {
            let mut buf = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            GetWindowTextW(self.edit, buf.as_mut_ptr(), buf.len() as i32);
            super::from_wide(&buf)
        };
        let (start, end) = self.selection();
        // EM_GETSEL 返回有序端点，通过原生光标位置识别反向选区。
        let mut pos = POINT::default();
        // SAFETY: 同线程读取光标坐标和单行 EDIT 的首个可见 UTF-16 位置。
        unsafe {
            let focused = GetFocus() == self.edit;
            let caret = if focused
                && start != end
                && GetCaretPos(&mut pos) != 0
                && SendMessageW(self.edit, EM_POSFROMCHAR, start, 0) as i16 as i32 == pos.x
            {
                start
            } else {
                end
            };
            EditState {
                query,
                selection: (start, end),
                caret,
                focused,
                first: SendMessageW(self.edit, EM_GETFIRSTVISIBLELINE, 0, 0).max(0) as usize,
            }
        }
    }
    fn update_input(&mut self) -> io::Result<()> {
        let next = self.read_input();
        if self.input == next {
            return Ok(());
        }
        let changed = self.input.query != next.query;
        self.input = next;
        if changed {
            self.filter(None)
        } else {
            self.draw()
        }
    }
    fn filter(&mut self, previous: Option<PathBuf>) -> io::Result<()> {
        let query = &self.input.query;
        self.matches = quick_matches(
            query,
            self.entries.iter().map(|entry| (&entry.key, entry.usage)),
        );
        self.matches.retain(|&i| i < self.entries.len());
        let visible: Vec<_> = self
            .matches
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .map(|row| (row.original_name.as_str(), row.path.to_string_lossy()))
            .collect();
        let pairs: Vec<_> = visible
            .iter()
            .map(|(name, path)| (*name, path.as_ref()))
            .collect();
        let labels = disambiguate_labels(&pairs);
        for (&i, label) in self.matches.iter().zip(labels) {
            if let Some(row) = self.entries.get_mut(i) {
                row.name = label;
            }
        }
        self.wheel_delta = 0;
        let no_matches = !query.trim().is_empty() && self.matches.is_empty();
        self.selected = previous
            .and_then(|path| {
                self.matches
                    .iter()
                    .position(|&i| self.entries.get(i).is_some_and(|row| row.path == path))
            })
            .unwrap_or(0);
        let width = (600. * self.scale).round() as i32;
        let rows = self.matches.len() + usize::from(no_matches);
        let height = ((70. + 48. * rows as f32) * self.scale).round() as i32;
        // SAFETY: 搜索栏位置不动，列表高度随结果数量变化，不抢焦点。
        if unsafe {
            SetWindowPos(
                self.window.hwnd,
                null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        self.size = (width as u32, height as u32);
        self.draw()
    }
    pub fn recreate_surface(&self, shared: Rc<D2dShared>) -> windows::core::Result<()> {
        self.surface.take();
        let (w, h) = self.size;
        let surface = SearchSurface::create(shared, NativeWindow(self.window.hwnd), w, h, true)?;
        self.surface.replace(Some(surface));
        self.render()
    }
    fn render(&self) -> windows::core::Result<()> {
        let mut slot = self.surface.borrow_mut();
        let Some(surface) = slot.as_mut() else {
            return Ok(());
        };
        surface.resize(self.size.0, self.size.1)?;
        let rows: Vec<_> = self
            .matches
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .collect();
        surface.render_search(
            super::d2d::SearchInput {
                query: &self.input.query,
                placeholder: i18n::quick_search_hint(),
                selection: self.input.selection,
                focused: self.input.focused,
                first: self.input.first,
                caret: self.input.caret,
            },
            &rows,
            self.selected,
            self.scale,
            &self.palette,
            &self.loader,
        )
    }
    pub fn rebuild_icons(&mut self) -> io::Result<()> {
        if let Some(surface) = self.surface.get_mut() {
            surface.clear_icons();
        }
        self.draw()
    }
    fn draw(&self) -> io::Result<()> {
        match self.render() {
            Err(e) if is_device_lost(&e) => {
                (self.emit)(FenceEvent::DeviceLost);
                Ok(())
            }
            result => result.map_err(io::Error::other),
        }
    }
    pub fn visible(&self) -> bool {
        // SAFETY: Window 持有有效句柄。
        unsafe { IsWindowVisible(self.window.hwnd) != 0 }
    }
    pub fn owns_edit(&self, msg: &MSG) -> bool {
        msg.hwnd == self.edit
    }
    fn composing(&self) -> bool {
        use windows_sys::Win32::UI::Input::Ime::*;
        // SAFETY: 仅查询组合串长度，同线程成对获取和释放输入法上下文。
        unsafe {
            let context = ImmGetContext(self.edit);
            if context.is_null() {
                return false;
            }
            let active = ImmGetCompositionStringW(context, GCS_COMPSTR, null_mut(), 0) > 0;
            ImmReleaseContext(self.edit, context);
            active
        }
    }
    fn selection(&self) -> (usize, usize) {
        let (mut start, mut end) = (0u32, 0u32);
        // SAFETY: 同线程 EDIT 同步写入两个有效的 DWORD，避免长文本位置被截断。
        unsafe {
            SendMessageW(
                self.edit,
                EM_GETSEL,
                (&raw mut start) as usize,
                (&raw mut end) as isize,
            );
        }
        (start as usize, end as usize)
    }
    fn step_selection(&mut self, steps: i32) -> io::Result<()> {
        if steps != 0 && self.matches.len() > 1 {
            self.selected =
                (self.selected as i32 + steps).rem_euclid(self.matches.len() as i32) as usize;
            self.draw()?;
        }
        Ok(())
    }

    pub fn handle(&mut self, msg: &MSG) -> io::Result<bool> {
        if msg.message == WM_MOUSEWHEEL && (msg.hwnd == self.window.hwnd || self.owns_edit(msg)) {
            // 累积高精度滚轮的不足一格部分，向上滚动选中上一项。
            self.wheel_delta += (msg.wParam >> 16) as i16 as i32;
            let steps = self.wheel_delta / WHEEL_DELTA as i32;
            self.wheel_delta %= WHEEL_DELTA as i32;
            self.step_selection(-steps)?;
        } else if msg.hwnd == self.window.hwnd {
            match msg.message {
                UPDATE => self.update_input()?,
                WM_MOUSEMOVE | WM_LBUTTONUP => {
                    let x = msg.lParam as i16 as f32;
                    let y = (msg.lParam >> 16) as i16 as f32;
                    if let Some(index) = (0..self.matches.len()).find(|&i| {
                        let [left, top, right, bottom] =
                            row_bounds(i, self.size.0 as f32, self.scale);
                        (left..right).contains(&x) && (top..bottom).contains(&y)
                    }) {
                        if msg.message == WM_LBUTTONUP {
                            self.selected = index;
                            let ctrl = msg.wParam
                                & windows::Win32::System::SystemServices::MK_CONTROL.0 as usize
                                != 0;
                            self.accept(if ctrl {
                                FenceEvent::RevealInExplorer
                            } else {
                                FenceEvent::OpenItem
                            });
                        } else if self.selected != index {
                            self.selected = index;
                            self.draw()?;
                        }
                    }
                }
                _ => return Ok(false),
            }
        } else if self.owns_edit(msg) && msg.message == WM_KEYDOWN {
            // 选词期间由原生 EDIT 处理方向键、回车和取消。
            if self.composing() {
                return Ok(false);
            }
            // SAFETY: 读取本线程消息对应的修饰键状态。
            let (ctrl, shift) = unsafe {
                (
                    GetKeyState(VK_CONTROL as i32) < 0,
                    GetKeyState(VK_SHIFT as i32) < 0,
                )
            };
            let n = self.matches.len();
            match msg.wParam as u16 {
                VK_UP | VK_DOWN if n > 0 => {
                    self.step_selection(if msg.wParam == VK_UP as usize { -1 } else { 1 })?;
                }
                VK_RETURN if ctrl && shift => self.accept(FenceEvent::RunAsAdmin),
                VK_RETURN if ctrl => self.accept(FenceEvent::RevealInExplorer),
                VK_RETURN => self.accept(FenceEvent::OpenItem),
                VK_C if ctrl && !shift && n > 0 && matches!(self.selection(), (a,b) if a == b) => {
                    self.accept(|path| FenceEvent::CopyPaths(vec![path]));
                }
                VK_ESCAPE => self.hide(),
                _ => return Ok(false),
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }
    fn hide(&self) {
        // SAFETY: 仅隐藏本实例的窗口。
        unsafe {
            ShowWindow(self.window.hwnd, SW_HIDE);
        }
    }
    fn accept(&self, action: fn(PathBuf) -> FenceEvent) {
        if let Some(row) = self
            .matches
            .get(self.selected)
            .and_then(|&i| self.entries.get(i))
        {
            self.hide();
            (self.emit)(action(row.path.clone()));
        }
    }
}
