//! 设置窗口的坐标均使用逻辑像素，绘制与输入共用同一套边界。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Appearance,
    Desktop,
    Groups,
    Hotkeys,
    Layout,
    About,
}
pub const TABS: [Tab; 6] = [
    Tab::Appearance,
    Tab::Desktop,
    Tab::Groups,
    Tab::Hotkeys,
    Tab::Layout,
    Tab::About,
];
impl Tab {
    pub fn label(self, english: bool) -> &'static str {
        let (zh, en) = match self {
            Self::Appearance => ("外观与玻璃", "Appearance & Glass"),
            Self::Desktop => ("桌面接管", "Desktop Takeover"),
            Self::Groups => ("分组与规则", "Groups & Rules"),
            Self::Hotkeys => ("快捷键", "Hotkeys"),
            Self::Layout => ("布局与备份", "Layout & Data"),
            Self::About => ("语言与关于", "Language & About"),
        };
        if english { en } else { zh }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Bounds {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
pub fn tab_bounds(index: usize) -> Bounds {
    Bounds::new(12., 78. + index as f32 * 48., 186., 42.)
}
pub fn tab_at(x: f32, y: f32) -> Option<Tab> {
    TABS.into_iter()
        .enumerate()
        .find(|(i, _)| tab_bounds(*i).contains(x, y))
        .map(|(_, tab)| tab)
}
pub const MIN_OPACITY: f32 = 0.05;
pub fn opacity_at(x: f32, left: f32, width: f32) -> f32 {
    (MIN_OPACITY * 100. + (1. - MIN_OPACITY) * 100. * ((x - left) / width.max(1.)).clamp(0., 1.))
        .round()
        / 100.
}
pub const ROW_STEP: f32 = 76.;
pub const CONTENT_TOP: f32 = 78.;
pub fn scroll_limit(rows: usize, height: f32) -> f32 {
    (CONTENT_TOP + rows as f32 * ROW_STEP + 6. - height).max(0.)
}
pub fn scroll_by_wheel(offset: f32, delta: i16, limit: f32) -> f32 {
    (offset - delta as f32 * ROW_STEP / 120.).clamp(0., limit)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slider_limits_and_steps() {
        assert_eq!(opacity_at(-5., 10., 130.), 0.05);
        assert_eq!(opacity_at(20., 10., 95.), 0.15);
        assert_eq!(opacity_at(74., 10., 130.), 0.52);
        assert_eq!(opacity_at(180., 10., 130.), 1.);
    }
    #[test]
    fn scroll_stops_at_last_card() {
        assert_eq!(scroll_limit(2, 540.), 0.);
        let limit = scroll_limit(7, 540.);
        assert_eq!(limit, 76.);
        assert_eq!(scroll_by_wheel(0., -60, limit), 38.);
        assert_eq!(scroll_by_wheel(38., -120, limit), limit);
        assert_eq!(scroll_by_wheel(limit, 240, limit), 0.);
    }
    #[test]
    fn tabs_and_gaps() {
        for (i, tab) in TABS.into_iter().enumerate() {
            let r = tab_bounds(i);
            assert_eq!(tab_at(32., r.y + 20.), Some(tab));
            assert_eq!(tab_at(32., r.y + r.h), None);
            assert_eq!(tab_at(212., r.y), None);
        }
        assert_eq!(tab_at(40., 78.), Some(Tab::Appearance));
        assert_eq!(tab_at(40., 318.), Some(Tab::About));
        assert_eq!(Tab::Layout.label(true), "Layout & Data");
        assert_eq!(Tab::Layout.label(false), "布局与备份");
    }
}
