use super::config::FenceBounds;

/// 按新旧 DPI 比例四舍五入。任一读数无效时保留原尺寸。
pub fn scale_for_dpi(value: i32, old_dpi: u32, new_dpi: u32) -> i32 {
    if old_dpi == 0 || new_dpi == 0 {
        return value;
    }
    (f64::from(value) * f64::from(new_dpi) / f64::from(old_dpi)).round() as i32
}

/// 搜索框、输入字体和结果行共用窗口缩放比例，完整列表须能放入工作区。
pub fn quick_search_scale(window_dpi: u32, monitor_dpi: u32, area: RectI) -> f32 {
    let dpi = if window_dpi == 0 {
        monitor_dpi
    } else {
        window_dpi
    };
    (dpi as f32 / 96.)
        .min(area.width as f32 / 600.)
        .min(area.height as f32 / 460.)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
impl RectI {
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }
    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
    pub fn intersects(self, other: Self) -> bool {
        self.x.max(other.x) < self.right().min(other.right())
            && self.y.max(other.y) < self.bottom().min(other.bottom())
    }
}
impl From<FenceBounds> for RectI {
    fn from(b: FenceBounds) -> Self {
        Self {
            x: b.x,
            y: b.y,
            width: b.width,
            height: b.height,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Large,
}
impl Density {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "large" => Self::Large,
            _ => Self::Normal,
        }
    }
    pub fn scale(self) -> f32 {
        match self {
            Self::Compact => 0.85,
            Self::Normal => 1.,
            Self::Large => 1.22,
        }
    }
}

fn pixels(dip: f32, dpi: u32) -> i32 {
    (dip * dpi.max(1) as f32 / 96.).round().max(1.) as i32
}

/// 标题栏左侧的返回按钮，右侧预留菜单和折叠按钮。
pub fn header_back_button_rect(header: RectI, dpi: u32) -> RectI {
    let inset = pixels(6., dpi);
    let size = pixels(28., dpi).min(header.height);
    if size <= 0
        || i64::from(header.width)
            < i64::from(inset) + i64::from(size) + 2 * i64::from(header.height)
    {
        return RectI::default();
    }
    RectI {
        x: header.x.saturating_add(inset),
        y: header.y.saturating_add((header.height - size) / 2),
        width: size,
        height: size,
    }
}

/// 优先按理想宽度排满一行，空间不足时缩小卡片与间距。
pub fn auto_place_fences(count: usize, area: RectI, dpi: u32) -> Vec<FenceBounds> {
    if count == 0 || area.width <= 0 || area.height <= 0 {
        return vec![];
    }
    let count = count.min(area.width as usize * area.height as usize);
    // 大量窗口时按工作区宽高比增加列数，避免卡片被挤成横条。
    let balanced = (count as f64 * area.width as f64 / area.height as f64 * 300. / 352.)
        .sqrt()
        .round() as usize;
    let cols = (area.width / pixels(368., dpi)).max(1) as usize;
    let cols = cols
        .max(balanced)
        .max(count.div_ceil(area.height as usize))
        .min(count)
        .min(area.width as usize);
    let rows = count.div_ceil(cols);
    let gap = pixels(16., dpi);
    let axis = |size: i32, n: usize, ideal: f32| {
        let cell = size / n as i32;
        let pad = gap.min(cell / 3);
        let length = ((size - pad) / n as i32 - pad)
            .min(pixels(ideal, dpi))
            .max(1);
        (length, pad)
    };
    let (width, gx) = axis(area.width, cols, 352.);
    let (height, gy) = axis(area.height, rows, 300.);
    (0..count)
        .map(|i| FenceBounds {
            x: area.x.saturating_add(gx + (i % cols) as i32 * (width + gx)),
            y: area
                .y
                .saturating_add(gy + (i / cols) as i32 * (height + gy)),
            width,
            height,
        })
        .collect()
}

fn tile_metrics(width: i32, dpi: u32, density: Density) -> (i32, i32) {
    (
        pixels(6., dpi).min(width / 5),
        pixels(88. * density.scale(), dpi),
    )
}

fn column_stride(gap: i32, dpi: u32, density: Density) -> i32 {
    pixels(82. * density.scale(), dpi) + gap
}

pub fn frameless_icon_bounds(
    center_x: i32,
    center_y: i32,
    area: RectI,
    dpi: u32,
    density: Density,
) -> FenceBounds {
    let padding = pixels(3., dpi);
    let width = pixels(82. * density.scale(), dpi).saturating_add(2 * padding);
    let height = pixels(88. * density.scale(), dpi).saturating_add(2 * padding);
    clamp_bounds(
        FenceBounds {
            x: center_x.saturating_sub(width / 2),
            y: center_y.saturating_sub(height / 2),
            width,
            height,
        },
        area,
        1,
        1,
    )
}

pub fn compute_frameless_layout(
    width: i32,
    height: i32,
    dpi: u32,
    item_count: usize,
) -> FenceLayout {
    let viewport = RectI {
        x: 0,
        y: 0,
        width: width.max(0),
        height: height.max(0),
    };
    let pad = pixels(3., dpi).min(viewport.width.min(viewport.height) / 4);
    let tiles = (item_count > 0)
        .then_some(RectI {
            x: pad,
            y: pad,
            width: viewport.width - 2 * pad,
            height: viewport.height - 2 * pad,
        })
        .into_iter()
        .collect();
    FenceLayout {
        viewport,
        tiles,
        ..Default::default()
    }
}

#[test]
fn desktop_icon_is_centered_and_clamped() {
    let area = RectI {
        x: -1000,
        y: 0,
        width: 1000,
        height: 800,
    };
    let b = frameless_icon_bounds(-500, 400, area, 96, Density::Normal);
    assert_eq!((b.x, b.y, b.width, b.height), (-544, 353, 88, 94));
    let l = compute_frameless_layout(b.width, b.height, 96, 1);
    assert_eq!(l.header, RectI::default());
    assert_eq!(
        l.viewport,
        RectI {
            x: 0,
            y: 0,
            width: 88,
            height: 94
        }
    );
    assert_eq!(
        l.tiles,
        [RectI {
            x: 3,
            y: 3,
            width: 82,
            height: 88
        }]
    );
    assert_eq!(l.hit_test(44, 47), HitTarget::Tile(0));
    let b = frameless_icon_bounds(i32::MIN, i32::MAX, area, 192, Density::Normal);
    assert_eq!((b.x, b.y, b.width, b.height), (-1000, 612, 176, 188));
}

fn tile_columns(width: i32, gap: i32, dpi: u32, density: Density) -> usize {
    ((width - gap) / column_stride(gap, dpi, density)).max(1) as usize
}

fn content_height_limit(area: RectI, dpi: u32) -> i32 {
    ((area.height as f64 * 0.62).round() as i32).max(pixels(180., dpi))
}

fn content_height(width: i32, count: usize, dpi: u32, density: Density, limit: i32) -> i32 {
    let (gap, tile_height) = tile_metrics(width, dpi, density);
    let columns = tile_columns(width, gap, dpi, density);
    let stride = tile_height + gap;
    let rows = count.div_ceil(columns).min((limit / stride + 1) as usize) as i32;
    (pixels(36., dpi) + gap + rows * stride)
        .max(pixels(180., dpi))
        .min(limit)
}

/// 保持当前窗口宽度，按无滚动条时的网格计算展开高度。
pub fn fit_bounds_to_items(
    current: FenceBounds,
    item_count: usize,
    work_area: RectI,
    dpi: u32,
    density: Density,
) -> FenceBounds {
    let min_width = pixels(144., dpi);
    let min_height = pixels(180., dpi);
    let width = current.width.max(min_width).min(work_area.width.max(0));
    let cap = content_height_limit(work_area, dpi);
    let height = content_height(width, item_count, dpi, density, cap);
    clamp_bounds(
        FenceBounds {
            width,
            height,
            ..current
        },
        work_area,
        min_width,
        min_height,
    )
}

/// 按实际网格逐列排放。优先保留完整行，列宽不足时再限制每列的窗口高度。
pub fn auto_place_fences_sized(
    item_counts: &[usize],
    work_area: RectI,
    dpi: u32,
    density: Density,
) -> Vec<FenceBounds> {
    let area = work_area;
    if item_counts.is_empty() || area.width <= 0 || area.height <= 0 {
        return vec![];
    }
    let px = |v| pixels(v, dpi);
    let gap = px(16.).min(area.width / 4).min(area.height / 4);
    let available = area.height - 2 * gap;
    let cap = content_height_limit(area, dpi).min(available);
    let max_cols = ((area.width - gap) / (px(144.) + gap)).max(1) as usize;
    let mut width = px(352.).min(area.width - 2 * gap);
    let mut limit = cap;
    loop {
        let mut cards = Vec::with_capacity(item_counts.len());
        let (mut x, mut y) = (gap, gap);
        for &count in item_counts {
            let height = content_height(width, count, dpi, density, limit);
            if height > area.height - gap - y {
                x = x.saturating_add(width + gap);
                y = gap;
            }
            if width > area.width - gap - x {
                break;
            }
            cards.push(FenceBounds {
                x: area.x.saturating_add(x),
                y: area.y.saturating_add(y),
                width,
                height,
            });
            y += height + gap;
        }
        if cards.len() == item_counts.len() {
            return cards;
        }
        let next = (area.width - gap) / (width + gap) + 1;
        if next as usize <= max_cols {
            width = (area.width - gap) / next - gap;
        } else {
            let rows = item_counts.len().div_ceil(max_cols);
            let compact = ((area.height - gap) as usize / rows) as i32 - gap;
            if compact <= 0 || compact >= limit {
                return auto_place_fences(item_counts.len(), area, dpi);
            }
            limit = compact;
        }
    }
}

/// 面积相同时优先枚举顺序。完全离屏时用两倍中心坐标避免舍入。
pub fn clamp_to_nearest_monitor(
    bounds: FenceBounds,
    monitors: &[RectI],
    min_w: i32,
    min_h: i32,
) -> FenceBounds {
    let b = RectI::from(bounds);
    let overlap = |x: i32, w: i32, y: i32, h: i32| {
        ((i64::from(x) + i64::from(w)).min(i64::from(y) + i64::from(h)) - i64::from(x.max(y)))
            .max(0)
    };
    let delta = |x: i32, w: i32, y: i32, h: i32| {
        (2 * (i128::from(x) - i128::from(y)) + i128::from(w) - i128::from(h)).pow(2)
    };
    let nearest = monitors
        .iter()
        .filter(|m| m.width > 0 && m.height > 0)
        .min_by_key(|m| {
            let area = overlap(b.x, b.width, m.x, m.width) * overlap(b.y, b.height, m.y, m.height);
            let distance = if area == 0 {
                delta(b.x, b.width, m.x, m.width) + delta(b.y, b.height, m.y, m.height)
            } else {
                0
            };
            (-area, distance)
        });
    nearest.map_or(bounds, |&area| clamp_bounds(bounds, area, min_w, min_h))
}

/// 按工作区比例映射左上角，尺寸只随 DPI 变化。
pub fn move_bounds_to_monitor(
    bounds: FenceBounds,
    from_area: RectI,
    from_dpi: u32,
    to_area: RectI,
    to_dpi: u32,
) -> FenceBounds {
    let map = |value: i32, origin: i32, span: i32, target: i32, size: i32| {
        let ratio = (f64::from(value) - f64::from(origin)) / f64::from(span.max(1));
        target.saturating_add((ratio * f64::from(size)).round() as i32)
    };
    clamp_bounds(
        FenceBounds {
            x: map(
                bounds.x,
                from_area.x,
                from_area.width,
                to_area.x,
                to_area.width,
            ),
            y: map(
                bounds.y,
                from_area.y,
                from_area.height,
                to_area.y,
                to_area.height,
            ),
            width: scale_for_dpi(bounds.width, from_dpi, to_dpi),
            height: scale_for_dpi(bounds.height, from_dpi, to_dpi),
        },
        to_area,
        pixels(144., to_dpi),
        pixels(72., to_dpi),
    )
}

pub fn clamp_bounds(mut b: FenceBounds, area: RectI, min_w: i32, min_h: i32) -> FenceBounds {
    b.width = b.width.max(min_w).max(0).min(area.width.max(0));
    b.height = b.height.max(min_h).max(0).min(area.height.max(0));
    b.x = b.x.clamp(area.x, (area.right() - b.width).max(area.x));
    b.y = b.y.clamp(area.y, (area.bottom() - b.height).max(area.y));
    b
}

pub fn snap_bounds(
    b: FenceBounds,
    others: &[FenceBounds],
    area: RectI,
    threshold: i32,
) -> FenceBounds {
    // 每个轴独立选最近的边，始终以原始候选位置计算距离。
    let snap = |pos: i32, size: i32, start: i32, end: i32, axis: fn(&FenceBounds) -> (i32, i32)| {
        let targets = others.iter().flat_map(|other| {
            let (a, len) = axis(other);
            let edge = a.saturating_add(len);
            [a, edge, a.saturating_sub(size), edge.saturating_sub(size)]
        });
        let limit = end.saturating_sub(size);
        [start, limit]
            .into_iter()
            .chain(targets)
            .filter(|&v| v >= start && v <= limit && pos.abs_diff(v) <= threshold.max(0) as u32)
            .min_by_key(|&v| pos.abs_diff(v))
            .unwrap_or(pos)
    };
    FenceBounds {
        x: snap(b.x, b.width, area.x, area.right(), |o| (o.x, o.width)),
        y: snap(b.y, b.height, area.y, area.bottom(), |o| (o.y, o.height)),
        ..b
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeEdge {
    None,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
pub fn hit_test_resize_edge(x: i32, y: i32, w: i32, h: i32, border: i32) -> ResizeEdge {
    use ResizeEdge::*;
    if !(0..w).contains(&x) || !(0..h).contains(&y) || border <= 0 {
        return None;
    }
    match (x < border, x >= w - border, y < border, y >= h - border) {
        (true, _, true, _) => TopLeft,
        (_, true, true, _) => TopRight,
        (true, _, _, true) => BottomLeft,
        (_, true, _, true) => BottomRight,
        (true, _, _, _) => Left,
        (_, true, _, _) => Right,
        (_, _, true, _) => Top,
        (_, _, _, true) => Bottom,
        _ => None,
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    Header,
    MenuButton,
    FoldButton,
    Tile(usize),
    ContentEmpty,
    Scrollbar,
    None,
}

#[derive(Debug, Default)]
pub struct FenceLayout {
    pub header: RectI,
    pub menu_button_rect: RectI,
    pub fold_button: RectI,
    pub viewport: RectI,
    /// 客户区坐标，索引与项目一一对应。绘制时按 viewport 裁剪。
    pub tiles: Vec<RectI>,
    pub scrollbar: Option<RectI>,
    pub thumb_height: i32,
    pub max_scroll: i32,
    pub scroll_y: i32,
}
/// 以滑块中心对齐指针，拖出轨道时停在端点。
pub fn scroll_from_track_y(layout: &FenceLayout, pointer_y: i32) -> i32 {
    let v = layout.viewport;
    let travel = i64::from(v.height - layout.thumb_height);
    if layout.max_scroll <= 0 || travel <= 0 {
        return 0;
    }
    // 使用两倍坐标保留奇数高度的半像素中心。
    let offset = 2 * (i64::from(pointer_y) - i64::from(v.y)) - i64::from(layout.thumb_height);
    ((offset.clamp(0, 2 * travel) * i64::from(layout.max_scroll) + travel) / (2 * travel)) as i32
}

impl FenceLayout {
    pub fn edge_scroll_delta(&self, x: i32, y: i32, zone: i32, speed: i32) -> i32 {
        let v = self.viewport;
        let zone = zone.min(v.height / 2);
        if self.max_scroll == 0 || zone <= 0 || !v.contains(x, y) {
            return 0;
        }
        let depth = (zone - (v.bottom() - 1 - y)).max(0) - (zone - (y - v.y)).max(0);
        let step = depth.signum() * ((depth.abs() * speed + zone - 1) / zone);
        (self.scroll_y + step).clamp(0, self.max_scroll) - self.scroll_y
    }

    pub fn hit_test(&self, x: i32, y: i32) -> HitTarget {
        if self.menu_button_rect.contains(x, y) {
            return HitTarget::MenuButton;
        }
        if self.fold_button.contains(x, y) {
            return HitTarget::FoldButton;
        }
        if self.header.contains(x, y) {
            return HitTarget::Header;
        }
        if self.scrollbar.is_some_and(|r| r.contains(x, y)) {
            return HitTarget::Scrollbar;
        }
        if !self.viewport.contains(x, y) {
            return HitTarget::None;
        }
        self.tiles
            .iter()
            .position(|r| r.contains(x, y))
            .map_or(HitTarget::ContentEmpty, HitTarget::Tile)
    }
}
pub fn compute_fence_layout(
    client_w: i32,
    client_h: i32,
    dpi: u32,
    density: Density,
    item_count: usize,
    scroll_y: i32,
    rolled_up: bool,
) -> FenceLayout {
    let px = |v| pixels(v, dpi);
    let w = client_w.max(0);
    let h = client_h.max(0);
    let top = px(36.).min(h);
    let fold = top.min(w);
    let mut layout = FenceLayout {
        header: RectI {
            x: 0,
            y: 0,
            width: w,
            height: top,
        },
        menu_button_rect: RectI {
            x: (w - 2 * fold).max(0),
            y: 0,
            width: fold.min(w - fold),
            height: top,
        },
        fold_button: RectI {
            x: w - fold,
            y: 0,
            width: fold,
            height: top,
        },
        ..Default::default()
    };
    if rolled_up || h == top || w == 0 {
        return layout;
    }
    let height = h - top;
    let (gap, tile_h) = tile_metrics(w, dpi, density);
    let stride = tile_h + gap;
    let grid = |width: i32| {
        let cols = tile_columns(width, gap, dpi, density);
        let rows = item_count.div_ceil(cols) as i32;
        (
            cols,
            if rows == 0 {
                0
            } else {
                (rows * stride + gap - height).max(0)
            },
        )
    };
    let mut width = w;
    if grid(w).1 > 0 {
        width -= px(10.).min(w / 4);
        layout.scrollbar = Some(RectI {
            x: width,
            y: top,
            width: w - width,
            height,
        });
    }
    let (cols, max_scroll) = grid(width);
    layout.viewport = RectI {
        x: 0,
        y: top,
        width,
        height,
    };
    layout.max_scroll = max_scroll;
    if max_scroll > 0 {
        let len = height as f64;
        layout.thumb_height = ((len * len / (len + max_scroll as f64)).round() as i32)
            .max(px(18.))
            .min(height);
    }
    layout.scroll_y = scroll_y.clamp(0, max_scroll);
    let tile_w = (width - gap) / cols as i32 - gap;
    layout.tiles = (0..item_count)
        .map(|i| RectI {
            x: gap + (i % cols) as i32 * (tile_w + gap),
            y: top + gap + (i / cols) as i32 * stride - layout.scroll_y,
            width: tile_w,
            height: tile_h,
        })
        .collect();
    layout
}

/// 框选绘制和命中共用同一个内容区，排除标题和滚动条。
pub fn marquee_rect(layout: &FenceLayout, (ax, ay): (i32, i32), (bx, by): (i32, i32)) -> RectI {
    let v = layout.viewport;
    let x = ax.min(bx).max(v.x);
    let y = ay.min(by).max(v.y);
    RectI {
        x,
        y,
        width: ax.max(bx).min(v.right()).saturating_sub(x).max(0),
        height: ay.max(by).min(v.bottom()).saturating_sub(y).max(0),
    }
}

pub fn tiles_in_marquee(layout: &FenceLayout, start: (i32, i32), end: (i32, i32)) -> Vec<usize> {
    tiles_in_rect(layout, marquee_rect(layout, start, end))
}

/// 起点随内容滚动，可移出视口；仅限制当前鼠标位置，保留滚出视口的选项。
pub fn tiles_in_scrolled_marquee(
    layout: &FenceLayout,
    (ax, ay): (i32, i32),
    (x, y): (i32, i32),
) -> Vec<usize> {
    let v = layout.viewport;
    if v.width <= 0 || v.height <= 0 {
        return vec![];
    }
    let bx = x.clamp(v.x, v.right());
    let by = y.clamp(v.y, v.bottom());
    tiles_in_rect(
        layout,
        RectI {
            x: ax.min(bx),
            y: ay.min(by),
            width: ax.max(bx).saturating_sub(ax.min(bx)),
            height: ay.max(by).saturating_sub(ay.min(by)),
        },
    )
}

fn tiles_in_rect(layout: &FenceLayout, rect: RectI) -> Vec<usize> {
    layout
        .tiles
        .iter()
        .enumerate()
        .filter_map(|(i, t)| t.intersects(rect).then_some(i))
        .collect()
}

/// 取两个端点之间落在列表内的闭区间。
pub fn select_range(anchor: usize, target: usize, len: usize) -> Vec<usize> {
    let end = anchor.max(target).saturating_add(1).min(len);
    (anchor.min(target)..end).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionJump {
    First,
    Last,
    PageUp,
    PageDown,
}

pub fn jump_selection(
    layout: &FenceLayout,
    current: Option<usize>,
    kind: SelectionJump,
) -> Option<usize> {
    let first = layout.tiles.first()?;
    let last = layout.tiles.len() - 1;
    match kind {
        SelectionJump::First => Some(0),
        SelectionJump::Last => Some(last),
        SelectionJump::PageUp | SelectionJump::PageDown => {
            let index = current.unwrap_or(0).min(last);
            let columns = layout.tiles.iter().take_while(|r| r.y == first.y).count();
            // 用行距计算整页容量，避免滚动到半行时步长变化。
            let stride = layout
                .tiles
                .get(columns)
                .map_or(first.height, |r| r.y - first.y);
            let rows = (layout.viewport.height / stride.max(1)).max(1) as usize;
            let step = rows.saturating_mul(columns);
            Some(if kind == SelectionJump::PageUp {
                index.saturating_sub(step)
            } else {
                index.saturating_add(step).min(last)
            })
        }
    }
}

pub fn move_selection(
    layout: &FenceLayout,
    current: Option<usize>,
    dx: i32,
    dy: i32,
) -> Option<usize> {
    let tiles = &layout.tiles;
    let first = tiles.first()?;
    let Some(index) = current else { return Some(0) };
    let last = tiles.len() - 1;
    let index = index.min(last);
    let cols = tiles.iter().take_while(|r| r.y == first.y).count();
    let row = (index / cols)
        .saturating_add_signed(dy as isize)
        .min(last / cols);
    let col = (index % cols)
        .saturating_add_signed(dx as isize)
        .min(cols - 1);
    Some((row * cols + col).min(last))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jump_selection_tracks_page_size_and_clamps() {
        use SelectionJump::*;
        let grid = compute_fence_layout(300, 230, 96, Density::Normal, 17, 37, false);
        assert_eq!(jump_selection(&grid, Some(8), First), Some(0));
        assert_eq!(jump_selection(&grid, None, Last), Some(16));
        assert_eq!(jump_selection(&grid, Some(1), PageDown), Some(7));
        assert_eq!(jump_selection(&grid, Some(7), PageUp), Some(1));
        assert_eq!(jump_selection(&grid, Some(3), PageUp), Some(0));
        assert_eq!(jump_selection(&grid, Some(13), PageDown), Some(16));
        let short = compute_fence_layout(300, 60, 96, Density::Normal, 17, 0, false);
        assert_eq!(jump_selection(&short, None, PageDown), Some(3));
        for kind in [First, Last, PageUp, PageDown] {
            assert_eq!(jump_selection(&FenceLayout::default(), None, kind), None);
        }
    }

    #[test]
    fn fit_bounds_to_items_matches_grid_at_different_scales() {
        let area = RectI {
            x: -1600,
            y: 0,
            width: 1600,
            height: 1200,
        };
        let current = FenceBounds {
            x: -900,
            y: 50,
            width: 450,
            height: 100,
        };
        for (dpi, density) in [
            (96, Density::Normal),
            (144, Density::Large),
            (120, Density::Compact),
        ] {
            let b = fit_bounds_to_items(current, 7, area, dpi, density);
            assert_eq!(
                b,
                FenceBounds {
                    height: b.height,
                    ..current
                }
            );
            let grid = compute_fence_layout(b.width, b.height, dpi, density, 7, 0, false);
            assert_eq!(grid.max_scroll, 0);
            assert_eq!(
                grid.tiles
                    .last()
                    .map(|tile| tile.bottom() + pixels(6., dpi)),
                Some(b.height)
            );
        }
    }

    #[test]
    fn fit_bounds_to_items_limits_size_and_position() {
        let area = RectI {
            x: -800,
            y: 10,
            width: 800,
            height: 1000,
        };
        let current = FenceBounds {
            x: 0,
            y: 999,
            width: 1,
            height: 500,
        };
        assert_eq!(
            fit_bounds_to_items(current, 0, area, 96, Density::Normal),
            FenceBounds {
                x: -144,
                y: 830,
                width: 144,
                height: 180
            }
        );
        let large = FenceBounds {
            width: 900,
            ..current
        };
        assert_eq!(
            fit_bounds_to_items(large, usize::MAX, area, 96, Density::Normal),
            FenceBounds {
                x: -800,
                y: 390,
                width: 800,
                height: 620
            }
        );
        let tiny = RectI {
            width: 80,
            height: 90,
            ..area
        };
        assert_eq!(
            RectI::from(fit_bounds_to_items(current, 1, tiny, 144, Density::Large)),
            tiny
        );
    }

    #[test]
    fn dpi_scaling_rounds_and_preserves_expanded_height() {
        let height = scale_for_dpi(320, 96, 144);
        assert_eq!(height, 480);
        assert_eq!(scale_for_dpi(height, 144, 96), 320);
        assert_eq!(scale_for_dpi(101, 96, 144), 152);
        assert_eq!(scale_for_dpi(-101, 96, 144), -152);
        assert_eq!(scale_for_dpi(320, 0, 144), 320);
        assert_eq!(scale_for_dpi(320, 96, 0), 320);
        assert_eq!(scale_for_dpi(i32::MAX, 96, 192), i32::MAX);
    }
    #[test]
    fn search_prefers_window_dpi_and_fits_small_work_areas() {
        let area = RectI {
            width: 1920,
            height: 1080,
            ..Default::default()
        };
        assert_eq!(quick_search_scale(144, 96, area), 1.5);
        assert_eq!(quick_search_scale(96, 144, area), 1.);
        assert_eq!(quick_search_scale(0, 144, area), 1.5);
        assert_eq!(
            quick_search_scale(192, 96, RectI { width: 750, ..area }),
            1.25
        );
        assert_eq!(
            quick_search_scale(
                192,
                96,
                RectI {
                    height: 690,
                    ..area
                }
            ),
            1.5
        );
    }
    #[test]
    fn range_selection() {
        assert_eq!(select_range(1, 3, 5), [1, 2, 3]);
        assert_eq!(select_range(3, 1, 5), [1, 2, 3]);
        assert_eq!(select_range(2, 2, 5), [2]);
        assert_eq!(select_range(usize::MAX, 2, 4), [2, 3]);
        assert!(select_range(4, 7, 4).is_empty());
        assert!(select_range(0, 0, 0).is_empty());
    }

    #[test]
    fn back_button_scales_and_excludes_edges() {
        for dpi in [96, 120, 144, 192] {
            let layout = compute_fence_layout(480, 300, dpi, Density::Normal, 0, 0, false);
            let b = header_back_button_rect(layout.header, dpi);
            assert_eq!(b.width, 28 * dpi as i32 / 96);
            assert_eq!(b.height, b.width);
            assert!(b.contains(b.x, b.y));
            assert!(!b.contains(b.right(), b.y));
            assert!(!b.contains(b.x, b.bottom()));
            assert!(!b.intersects(layout.menu_button_rect));
            assert_eq!(
                header_back_button_rect(
                    RectI {
                        width: 50,
                        ..layout.header
                    },
                    dpi
                )
                .width,
                0
            );
        }
    }

    const AREA: RectI = RectI {
        x: -1280,
        y: 30,
        width: 1280,
        height: 720,
    };
    #[test]
    fn sized_placement_fits_rows_and_caps_large_groups() {
        let cards = auto_place_fences_sized(&[0, 1, 6, usize::MAX], AREA, 96, Density::Normal);
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0].height, 180);
        assert_eq!(cards[1].height, 180);
        assert!(cards[2].height > cards[1].height);
        assert!(cards[3].height > cards[2].height);
        assert_eq!(cards[3].height, 446);
        let b = cards[2];
        assert_eq!(
            compute_fence_layout(b.width, b.height, 96, Density::Normal, 6, 0, false).max_scroll,
            0
        );
    }

    #[test]
    fn sized_columns_stay_inside_and_disjoint() {
        for dpi in [96, 144, 192] {
            for n in [1, 5, 12, 35] {
                let counts: Vec<_> = (0..n).map(|i| i * 3).collect();
                let cards = auto_place_fences_sized(&counts, AREA, dpi, Density::Large);
                assert_eq!(cards.len(), n);
                for (i, &b) in cards.iter().enumerate() {
                    assert_eq!(clamp_bounds(b, AREA, 1, 1), b);
                    assert!(
                        cards[..i]
                            .iter()
                            .all(|&other| !RectI::from(other).intersects(b.into()))
                    );
                }
            }
        }
    }

    #[test]
    fn placement() {
        assert!(auto_place_fences(0, AREA, 96).is_empty());
        for count in [1, 4, 15, 100] {
            let cards = auto_place_fences(count, AREA, 144);
            assert_eq!(cards.len(), count);
            for (i, &b) in cards.iter().enumerate() {
                assert_eq!(clamp_bounds(b, AREA, 1, 1), b);
                assert!(b.x > AREA.x && b.y > AREA.y);
                assert!(
                    cards[..i]
                        .iter()
                        .all(|&other| !RectI::from(other).intersects(b.into()))
                );
            }
        }
    }
    #[test]
    fn move_bounds_to_monitor_scales_size_and_maps_offsets() {
        let target = RectI {
            x: 100,
            y: -900,
            width: 2560,
            height: 900,
        };
        let b = FenceBounds {
            x: -960,
            y: 210,
            width: 301,
            height: 180,
        };
        assert_eq!(
            move_bounds_to_monitor(b, AREA, 96, target, 144),
            FenceBounds {
                x: 740,
                y: -675,
                width: 452,
                height: 270
            }
        );
        let tiny = FenceBounds {
            width: 50,
            height: 20,
            ..b
        };
        let moved = move_bounds_to_monitor(tiny, AREA, 96, target, 144);
        assert_eq!((moved.width, moved.height), (216, 108));
    }

    #[test]
    fn move_bounds_to_monitor_left_to_primary() {
        let primary = RectI { x: 0, y: 0, ..AREA };
        let b = FenceBounds {
            x: -1080,
            y: 110,
            width: 320,
            height: 200,
        };
        assert_eq!(
            move_bounds_to_monitor(b, AREA, 96, primary, 96),
            FenceBounds { x: 200, y: 80, ..b }
        );
    }

    #[test]
    fn move_bounds_to_monitor_clamps_oversized_fence() {
        let target = RectI {
            x: 20,
            y: 40,
            width: 800,
            height: 600,
        };
        let b = FenceBounds {
            x: -1200,
            y: 50,
            width: 900,
            height: 640,
        };
        assert_eq!(
            RectI::from(move_bounds_to_monitor(b, AREA, 96, target, 96)),
            target
        );
    }

    #[test]
    fn negative_monitor() {
        let primary = RectI {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let left = RectI {
            x: -1920,
            ..primary
        };
        let b = FenceBounds {
            x: -1800,
            y: 25,
            width: 400,
            height: 300,
        };
        assert_eq!(clamp_to_nearest_monitor(b, &[primary, left], 144, 72), b);
        assert_eq!(
            clamp_to_nearest_monitor(FenceBounds { x: -250, ..b }, &[primary, left], 144, 72).x,
            -400
        );
    }
    #[test]
    fn disconnected_monitor() {
        let primary = RectI {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let b = FenceBounds {
            x: -1800,
            y: 25,
            width: 400,
            height: 300,
        };
        assert_eq!(
            clamp_to_nearest_monitor(b, &[RectI { x: 1920, ..primary }, primary], 144, 72),
            FenceBounds { x: 0, ..b }
        );
        assert_eq!(clamp_to_nearest_monitor(b, &[], 144, 72), b);
    }
    #[test]
    fn oversized_monitor_fit() {
        let area = RectI {
            x: -800,
            y: -600,
            width: 800,
            height: 560,
        };
        let b = FenceBounds {
            x: -1000,
            y: -800,
            width: 3200,
            height: 2000,
        };
        assert_eq!(
            RectI::from(clamp_to_nearest_monitor(b, &[area], 144, 72)),
            area
        );
    }
    #[test]
    fn snap_and_clamp_on_left_monitor() {
        let area = RectI {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let bounds = FenceBounds {
            x: -1916,
            y: 100,
            width: 320,
            height: 200,
        };
        let snapped = snap_bounds(bounds, &[], area, 8);
        assert_eq!(snapped.x, -1920);
        assert_eq!(clamp_bounds(snapped, area, 1, 1), snapped);

        let crossing = FenceBounds { x: -10, ..bounds };
        let snapped = snap_bounds(crossing, &[], area, 8);
        assert_eq!(
            clamp_bounds(snapped, area, 1, 1),
            FenceBounds { x: -320, ..bounds }
        );
    }

    #[test]
    fn clamp_and_snap() {
        let b = FenceBounds {
            x: -105,
            y: 35,
            width: 100,
            height: 200,
        };
        let clamped = clamp_bounds(b, AREA, 200, 900);
        assert_eq!(
            clamped,
            FenceBounds {
                x: -200,
                y: 30,
                width: 200,
                height: 720
            }
        );
        assert_eq!(
            snap_bounds(b, &[], AREA, 5),
            FenceBounds {
                x: -100,
                y: 30,
                ..b
            }
        );
        let other = FenceBounds {
            x: -212,
            y: 34,
            ..b
        };
        assert_eq!(
            snap_bounds(b, &[other], AREA, 8),
            FenceBounds {
                x: -100,
                y: 34,
                ..b
            }
        );
        let candidate = FenceBounds {
            x: -115,
            y: 236,
            ..b
        };
        assert_eq!(
            snap_bounds(candidate, &[other], AREA, 5),
            FenceBounds {
                x: -112,
                y: 234,
                ..b
            }
        );
        assert_eq!(snap_bounds(candidate, &[other], AREA, 1), candidate);
    }
    #[test]
    fn resize() {
        use ResizeEdge::*;
        let expected = [
            TopLeft,
            Top,
            TopRight,
            Left,
            None,
            Right,
            BottomLeft,
            Bottom,
            BottomRight,
        ];
        for (i, edge) in expected.into_iter().enumerate() {
            assert_eq!(
                hit_test_resize_edge((i % 3 * 49) as i32, (i / 3 * 49) as i32, 100, 100, 4),
                edge
            );
        }
        assert_eq!(hit_test_resize_edge(100, 0, 100, 100, 4), None);
    }
    #[test]
    fn normal_and_folded() {
        let layout = compute_fence_layout(400, 300, 96, Density::Normal, 2, 50, false);
        assert_eq!(layout.hit_test(2, 2), HitTarget::Header);
        assert_eq!(layout.hit_test(327, 18), HitTarget::Header);
        assert_eq!(layout.hit_test(328, 18), HitTarget::MenuButton);
        assert_eq!(layout.hit_test(363, 18), HitTarget::MenuButton);
        assert_eq!(layout.hit_test(364, 18), HitTarget::FoldButton);
        assert_eq!(layout.hit_test(399, 2), HitTarget::FoldButton);
        assert_eq!(layout.hit_test(10, 50), HitTarget::Tile(0));
        assert_eq!(layout.hit_test(10, 250), HitTarget::ContentEmpty);
        assert_eq!(layout.hit_test(400, 20), HitTarget::None);
        assert_eq!(layout.scroll_y, 0);
        let rolled = compute_fence_layout(400, 300, 96, Density::Large, 100, 60, true);
        assert!(rolled.tiles.is_empty() && rolled.scrollbar.is_none());
        assert_eq!(rolled.hit_test(10, 50), HitTarget::None);
        assert_eq!(rolled.hit_test(10, 5), HitTarget::Header);
    }
    #[test]
    fn scroll_track_positions() {
        let l = compute_fence_layout(320, 270, 144, Density::Compact, 100, 0, false);
        let v = l.viewport;
        assert_eq!(l.thumb_height, 27);
        assert_eq!(scroll_from_track_y(&l, v.y + 13), 0);
        assert_eq!(
            scroll_from_track_y(&l, v.y + v.height / 2),
            (l.max_scroll + 1) / 2
        );
        assert_eq!(scroll_from_track_y(&l, v.bottom() - 13), l.max_scroll);
        assert_eq!(scroll_from_track_y(&l, i32::MIN), 0);
        assert_eq!(scroll_from_track_y(&l, i32::MAX), l.max_scroll);
    }

    #[test]
    fn scroll_track_without_travel() {
        for count in [0, 100] {
            let l = compute_fence_layout(320, 46, 96, Density::Compact, count, 0, false);
            assert_eq!(scroll_from_track_y(&l, 45), 0);
        }
    }

    #[test]
    fn scroll() {
        let l = compute_fence_layout(320, 270, 144, Density::Compact, 100, i32::MAX, false);
        assert_eq!(l.max_scroll, l.scroll_y);
        assert!(l.tiles[0].bottom() < 0);
        let last = l.tiles[99];
        assert!(last.bottom() <= 270);
        assert_eq!(l.hit_test(last.x, last.y), HitTarget::Tile(99));
        assert_eq!(l.hit_test(319, 200), HitTarget::Scrollbar);
        assert_eq!(l.hit_test(20, 25), HitTarget::Header);
    }

    #[test]
    fn edge_scroll_scales_and_stops_at_limits() {
        let mut l = compute_fence_layout(300, 180, 96, Density::Normal, 40, 50, false);
        let v = l.viewport;
        let step = |l: &FenceLayout, x, y| l.edge_scroll_delta(x, y, 28, 10);
        assert_eq!(step(&l, 10, v.y), -10);
        assert_eq!(step(&l, 10, v.y + 27), -1);
        assert_eq!(step(&l, 10, v.y + 28), 0);
        assert_eq!(step(&l, 10, v.bottom() - 1), 10);
        assert_eq!(step(&l, v.right(), v.y), 0);
        l.scroll_y = 0;
        assert_eq!(step(&l, 10, v.y), 0);
        l.scroll_y = l.max_scroll - 2;
        assert_eq!(step(&l, 10, v.bottom() - 1), 2);
    }
    #[test]
    fn scrolled_marquee_keeps_anchor_and_shrinks_on_return() {
        let l = compute_fence_layout(300, 180, 96, Density::Normal, 40, 200, false);
        let first = l.tiles[0];
        let v = l.viewport;
        assert!(first.bottom() < v.y);
        let start = (first.x, first.y);
        let full = tiles_in_scrolled_marquee(&l, start, (first.right(), v.bottom()));
        let smaller = tiles_in_scrolled_marquee(&l, start, (first.right(), v.y));
        assert!(smaller.contains(&0));
        assert!(full.starts_with(&smaller));
        assert!(full.len() > smaller.len());
    }

    #[test]
    fn marquee_intersection() {
        let l = compute_fence_layout(300, 180, 96, Density::Normal, 8, 50, false);
        let a = l.tiles[0];
        assert_eq!(
            tiles_in_marquee(&l, (a.right(), l.viewport.y + 1), (0, 0)),
            vec![0]
        );
        assert!(tiles_in_marquee(&l, (0, 0), (300, l.viewport.y)).is_empty());
        assert!(tiles_in_marquee(&l, (a.right(), 40), (a.right() + 2, 70)).is_empty());
        assert!(tiles_in_marquee(&l, (12, 50), (12, 80)).is_empty());
        assert_eq!(
            tiles_in_marquee(&l, (-10, -10), (500, 500)),
            vec![0, 1, 2, 3, 4, 5]
        );
    }
    #[test]
    fn grid_navigation() {
        let l = compute_fence_layout(300, 180, 96, Density::Normal, 8, 0, false);
        assert_eq!(move_selection(&l, None, 0, 1), Some(0));
        for (from, dx, dy, to) in [
            (0, -1, 0, 0),
            (2, 1, 0, 2),
            (1, 0, -1, 1),
            (1, 1, 0, 2),
            (4, -1, 0, 3),
            (5, 0, 1, 7),
            (7, 0, -1, 4),
            (6, 0, 1, 6),
        ] {
            assert_eq!(move_selection(&l, Some(from), dx, dy), Some(to));
        }
        assert_eq!(move_selection(&FenceLayout::default(), None, 1, 0), None);
    }
}
