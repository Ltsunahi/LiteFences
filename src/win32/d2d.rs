use super::{
    shell::IconPixels,
    theme::{ColorRgba, FluentPalette},
};
use crate::model::i18n::t;
use crate::model::icon_cache::{ICON_BYTES, ICON_SIZE};
use crate::model::layout::{FenceLayout, RectI, header_back_button_rect};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result, w},
};

pub type IconLoader = Rc<dyn Fn(&Path, Option<&Path>) -> Option<IconPixels>>;

pub fn is_device_lost(err: &windows::core::Error) -> bool {
    matches!(
        err.code(),
        DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | D2DERR_RECREATE_TARGET
    )
}

pub struct D2dShared {
    d3d: ID3D11Device,
    dxgi: IDXGIDevice,
    _factory: ID2D1Factory1,
    device: ID2D1Device,
    write: IDWriteFactory,
    composition: IDCompositionDevice,
}
impl D2dShared {
    pub fn new() -> Result<Self> {
        // SAFETY: 在 UI 线程建立同一设备上的 BGRA 资源链。
        unsafe {
            let mut device = None;
            // 无硬件适配器的远程桌面和 CI 可以使用系统 WARP。
            let mut create = |driver| {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )
            };
            create(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create(D3D_DRIVER_TYPE_WARP))?;
            let d3d = device.ok_or(E_FAIL)?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            Ok(Self {
                device: factory.CreateDevice(&dxgi)?,
                composition: DCompositionCreateDevice(&dxgi)?,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                dxgi,
                _factory: factory,
                d3d,
            })
        }
    }
}
pub struct FenceRenderItem<'a> {
    pub path: &'a Path,
    pub label: &'a str,
    pub is_dir: bool,
    pub is_offline: bool,
}
pub struct FenceRenderState<'a> {
    pub frameless: bool,
    pub title: &'a str,
    pub accent_override: Option<ColorRgba>,
    pub items: &'a [FenceRenderItem<'a>],
    pub always_on_top: bool,
    pub show_header: bool,
    pub header_hovered: bool,
    pub locked: bool,
    pub back_button_hovered: bool,
    pub menu_button_hovered: bool,
    pub fold_button_hovered: bool,
    pub scrollbar_active: bool,
    pub hovered_tile: Option<usize>,
    pub marquee: Option<RectI>,
    pub selected_tiles: &'a [usize],
    pub rolled_up: bool,
    pub insertion: Option<usize>,
    pub drop_active: bool,
    pub is_portal: bool,
    pub can_go_up: bool,
    pub dpi: u32,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FontStyle {
    Normal,
    Title,
    Tile,
    Hint,
}

struct GlassBrushes {
    dark: bool,
    sheen: ID2D1LinearGradientBrush,
    rim: ID2D1LinearGradientBrush,
}

pub struct FenceSurface {
    glass: Option<GlassBrushes>,
    shared: Rc<D2dShared>,
    chain: IDXGISwapChain1,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    dc: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    fonts: HashMap<(u32, FontStyle), IDWriteTextFormat>,
    icons: HashMap<PathBuf, ID2D1Bitmap>,
    size: (u32, u32),
}
fn offline_dot(icon: D2D_RECT_F, scale: f32) -> D2D1_ELLIPSE {
    let mut dot = D2D1_ELLIPSE::default();
    dot.point.X = icon.right - 3. * scale;
    dot.point.Y = icon.bottom - 3. * scale;
    dot.radiusX = 3.5 * scale;
    dot.radiusY = dot.radiusX;
    dot
}

fn properties() -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.,
        dpiY: 96.,
        ..Default::default()
    }
}
// 搜索窗口与分组共用交换链和合成效果。
pub(super) type SearchSurface = FenceSurface;

pub(super) struct SearchInput<'a> {
    pub query: &'a str,
    pub placeholder: &'a str,
    pub selection: (usize, usize),
    pub focused: bool,
    pub caret: usize,
    pub first: usize,
}

struct InputLayout {
    text: IDWriteTextLayout,
    origin: f32,
    caret: f32,
    highlights: Vec<DWRITE_HIT_TEST_METRICS>,
}

impl SearchInput<'_> {
    fn layout(
        &self,
        factory: &IDWriteFactory,
        font: &IDWriteTextFormat,
        width: f32,
        d: f32,
    ) -> Result<InputLayout> {
        let empty = self.query.is_empty();
        let value = if empty { self.placeholder } else { self.query };
        let wide: Vec<_> = value.encode_utf16().collect();
        // EDIT 和 DirectWrite 均使用 UTF-16 偏移，提示文字不参与选区计算。
        let index = |i: usize| if empty { 0 } else { i.min(wide.len()) as u32 };
        let start = index(self.selection.0);
        let length = index(self.selection.1).saturating_sub(start);
        // SAFETY: 排版同步复制文本，命中测试使用有效输出变量和切片，所有操作在 BeginDraw 前完成。
        unsafe {
            let text = factory.CreateTextLayout(&wide, font, width, 27. * d)?;
            text.SetTrimming(&DWRITE_TRIMMING::default(), None)?;
            let x_at = |i| -> Result<f32> {
                let mut x = 0.;
                let mut y = 0.;
                let mut hit = DWRITE_HIT_TEST_METRICS::default();
                text.HitTestTextPosition(index(i), false, &mut x, &mut y, &mut hit)?;
                Ok(x)
            };
            let caret = x_at(self.caret)?;
            let scroll = x_at(self.first)?.max(caret + 1.5 * d - width).min(caret);
            let origin = 54. * d - scroll;
            let mut highlights = Vec::new();
            if length > 0 {
                let mut count = 0;
                // 双向文字可能产生多个矩形，先查询所需容量。
                let _ = text.HitTestTextRange(start, length, origin, 19. * d, None, &mut count);
                highlights.resize(count as usize, DWRITE_HIT_TEST_METRICS::default());
                text.HitTestTextRange(
                    start,
                    length,
                    origin,
                    19. * d,
                    Some(&mut highlights),
                    &mut count,
                )?;
                highlights.truncate(count as usize);
            }
            Ok(InputLayout {
                text,
                origin,
                caret: origin + caret,
                highlights,
            })
        }
    }
}

enum LabelShadow {
    Glass(f32, ColorRgba),
    Desktop(f32),
}

impl FenceSurface {
    pub(super) fn fade_in(&self) -> Result<()> {
        self.fade(true)
    }

    pub(super) fn clear_fade(&self) -> Result<()> {
        // SAFETY: 解除本设备视觉对象的效果，恢复默认不透明度。
        unsafe {
            self.visual.SetEffect(None)?;
            self.shared.composition.Commit()
        }
    }

    pub fn new(shared: Rc<D2dShared>, hwnd: HWND, width: u32, height: u32) -> Result<Self> {
        Self::create(shared, hwnd, width, height, true)
    }
    pub(super) fn create(
        shared: Rc<D2dShared>,
        hwnd: HWND,
        width: u32,
        height: u32,
        above_children: bool,
    ) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width.max(1),
            Height: height.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        // SAFETY: 同一 DXGI 设备创建交换链与合成树，窗口持有整个表面。
        let mut surface = unsafe {
            let factory: IDXGIFactory2 = shared.dxgi.GetAdapter()?.GetParent()?;
            let chain = factory.CreateSwapChainForComposition(&shared.d3d, &desc, None)?;
            let target = shared
                .composition
                .CreateTargetForHwnd(hwnd, above_children)?;
            let visual = shared.composition.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            shared.composition.Commit()?;
            let dc = shared
                .device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetDpi(96., 96.);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Self {
                shared,
                chain,
                _target: target,
                visual,
                glass: None,
                brush: dc.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
                dc,
                icons: HashMap::new(),
                fonts: HashMap::new(),
                size: (0, 0),
            }
        };
        surface.bind(desc.Width, desc.Height)?;
        Ok(surface)
    }
    pub fn fade(&self, visible: bool) -> Result<()> {
        let (from, to) = if visible { (0., 1.) } else { (1., 0.) };
        // SAFETY: 动画和效果与目标视觉对象来自同一设备，合成线程负责插值。
        unsafe {
            let device = &self.shared.composition;
            let animation = device.CreateAnimation()?;
            animation.AddCubic(0., from, (to - from) * 10., 0., 0.)?;
            animation.End(0.1, to)?;
            let effect = device.CreateEffectGroup()?;
            effect.SetOpacity(&animation)?;
            self.visual.SetEffect(&effect)?;
            device.Commit()
        }
    }
    fn bind(&mut self, w: u32, h: u32) -> Result<()> {
        let mut props = properties();
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        // SAFETY: 位图仅由上下文持有，调整大小前可完整解绑。
        unsafe {
            let buffer: IDXGISurface = self.chain.GetBuffer(0)?;
            let bitmap = self.dc.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            self.dc.SetTarget(&bitmap);
        }
        self.size = (w, h);
        Ok(())
    }
    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 || self.size == (width, height) {
            return Ok(());
        }
        self.size = (0, 0);
        // SAFETY: 已结束上一帧，解除最后一个后缓冲引用。
        unsafe {
            self.dc.SetTarget(None);
            self.chain.ResizeBuffers(
                2,
                width,
                height,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
        }
        self.bind(width, height)
    }
    pub fn invalidate_icon(&mut self, path: &Path) {
        self.icons.remove(path);
    }
    pub fn clear_icons(&mut self) {
        self.icons.clear();
    }
    pub(super) fn has_icon(&self, path: &Path) -> bool {
        self.icons.contains_key(path)
    }
    fn font(&mut self, size: f32, style: FontStyle) -> Result<IDWriteTextFormat> {
        let key = (size.to_bits(), style);
        if let Some(f) = self.fonts.get(&key) {
            return Ok(f.clone());
        }
        // SAFETY: 字体名及区域名为静态宽字符串，格式持有省略号对象。
        unsafe {
            let f = self.shared.write.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                if style == FontStyle::Title {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            f.SetWordWrapping(if style == FontStyle::Tile {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            if style == FontStyle::Tile {
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * 1.3, size)?;
            } else {
                if style == FontStyle::Hint {
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            let sign = self.shared.write.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &sign,
            )?;
            self.fonts.insert(key, f.clone());
            Ok(f)
        }
    }
    fn cache_icon(
        &mut self,
        path: &Path,
        icon_loader: &mut dyn FnMut(&Path) -> Option<IconPixels>,
    ) -> Result<()> {
        if !self.icons.contains_key(path)
            && let Some(icon) = icon_loader(path)
            && (icon.width, icon.height) == (ICON_SIZE, ICON_SIZE)
            && icon.bgra_premultiplied.len() == ICON_BYTES
        {
            // SAFETY: 已检查 BGRA 长度与行距，创建时同步复制。
            let bmp = unsafe {
                self.dc.CreateBitmap(
                    D2D_SIZE_U {
                        width: ICON_SIZE,
                        height: ICON_SIZE,
                    },
                    Some(icon.bgra_premultiplied.as_ptr().cast()),
                    ICON_SIZE * 4,
                    &properties(),
                )?
            };
            self.icons.insert(path.into(), bmp.cast()?);
        }

        Ok(())
    }

    // 渐变色只依赖明暗主题。尺寸变化时只更新终点，折叠动画也能复用画刷。
    fn prepare_glass(&mut self, p: &FluentPalette) -> Result<()> {
        if !p.liquid_glass || p.high_contrast {
            self.glass = None;
            return Ok(());
        }
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let mut end = D2D1_ELLIPSE::default().point;
        end.X = w;
        end.Y = h;
        let mut fade = end;
        fade.X = 0.;
        fade.Y *= 0.36;
        // SAFETY: 渐变和画刷均在当前设备创建，色标数组在同步调用期间有效。
        unsafe {
            if let Some(g) = &self.glass
                && g.dark == p.is_dark
            {
                g.sheen.SetEndPoint(fade);
                g.rim.SetEndPoint(end);
                return Ok(());
            }
            let target: &ID2D1RenderTarget = &self.dc;
            let gradient = |end_point, stops: &[D2D1_GRADIENT_STOP]| {
                let collection = target.CreateGradientStopCollection(
                    stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )?;
                target.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Default::default(),
                        endPoint: end_point,
                    },
                    None,
                    &collection,
                )
            };
            let stop = |position, c| D2D1_GRADIENT_STOP {
                position,
                color: color(c),
            };
            self.glass = Some(GlassBrushes {
                dark: p.is_dark,
                sheen: gradient(
                    fade,
                    &[
                        stop(0., p.glass_sheen_top),
                        stop(1., p.glass_sheen_top.with_alpha(0.)),
                    ],
                )?,
                rim: gradient(
                    end,
                    &[
                        stop(0., p.glass_rim_bright),
                        stop(0.5, p.glass_rim_mid),
                        stop(1., p.glass_rim_bottom),
                    ],
                )?,
            });
        }
        Ok(())
    }

    fn pill(&self, mut shape: D2D1_ROUNDED_RECT, fill: ColorRgba, p: &FluentPalette, d: f32) {
        if self.glass.is_some() {
            let r = ((shape.rect.bottom - shape.rect.top) * 0.5).min(16. * d);
            shape.radiusX = r;
            shape.radiusY = r;
        }
        // SAFETY: 绘制在当前帧内完成，画刷与上下文属于同一设备。
        unsafe {
            self.brush.SetColor(&color(fill));
            self.dc.FillRoundedRectangle(&shape, &self.brush);
            if self.glass.is_some() {
                self.brush.SetColor(&color(p.glass_pill_border));
                self.dc.DrawRoundedRectangle(&shape, &self.brush, d, None);
            }
        }
    }

    fn glass_rim(&self, w: f32, h: f32, d: f32) {
        let Some(g) = &self.glass else { return };
        let width = 0.85 * d;
        let inset = width / 2.;
        let edge = round(rect(inset, inset, w - inset, h - inset), 8. * d);
        // SAFETY: 画刷属于当前上下文，圆角矩形坐标在调用期间有效。
        unsafe {
            self.dc.DrawRoundedRectangle(&edge, &g.rim, width, None);
        }
    }

    fn draw_label(
        &self,
        s: &str,
        font: &IDWriteTextFormat,
        r: D2D_RECT_F,
        c: ColorRgba,
        shadow: Option<LabelShadow>,
    ) {
        let utf16 = s.encode_utf16().collect::<Vec<_>>();
        // SAFETY: 字符缓冲区和矩形在同步绘制期间有效，画刷属于当前设备。
        let draw = |bounds: D2D_RECT_F, tint| unsafe {
            self.brush.SetColor(&color(tint));
            self.dc.DrawText(
                &utf16,
                font,
                &bounds,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        };
        match shadow {
            Some(LabelShadow::Glass(d, shade)) => {
                draw(rect(r.left, r.top + d, r.right, r.bottom + d), shade)
            }
            Some(LabelShadow::Desktop(d)) => {
                // 用半透明的偏移字形柔化投影，最后一遍白字保持像素对齐。
                let dark = ColorRgba::rgb(0, 0, 0);
                for (x, y, alpha) in [
                    (-d, 0., 0.32),
                    (d, 0., 0.32),
                    (0., -d, 0.24),
                    (0., 2. * d, 0.36),
                    (0., d, 0.72),
                ] {
                    draw(
                        rect(r.left + x, r.top + y, r.right + x, r.bottom + y),
                        dark.with_alpha(alpha * c.a),
                    );
                }
            }
            None => {}
        }
        draw(r, c);
    }

    pub(super) fn render_search(
        &mut self,
        input: SearchInput<'_>,
        rows: &[&super::quick_search::SearchRow],
        selected: usize,
        d: f32,
        p: &FluentPalette,
        loader: &IconLoader,
    ) -> Result<()> {
        let no_matches = rows.is_empty() && !input.query.trim().is_empty();
        let input_font = self.font(19. * d, FontStyle::Normal)?;
        let layout = input.layout(
            &self.shared.write,
            &input_font,
            self.size.0 as f32 - 80. * d,
            d,
        )?;
        let label = self.font(
            15. * d,
            if no_matches {
                FontStyle::Hint
            } else {
                FontStyle::Normal
            },
        )?;
        let badge = self.font(12. * d, FontStyle::Title)?;
        for row in rows {
            self.cache_icon(&row.path, &mut |path| {
                loader(path, row.custom_icon.as_deref())
            })?;
        }
        self.prepare_glass(p)?;
        let glass = self.glass.is_some();
        let surface = if glass {
            p.surface_tint.with_alpha(p.surface_tint.a.max(0.32))
        } else {
            p.surface_tint
        };
        let dc = &self.dc;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        // SAFETY: 所有画刷及位图属于同一设备，绘制期间不退出。
        unsafe {
            let ink = |c| {
                self.brush.SetColor(&color(c));
                &self.brush
            };
            let text = |s: &str, font: &IDWriteTextFormat, r: D2D_RECT_F, c| {
                self.draw_label(
                    s,
                    font,
                    r,
                    c,
                    glass.then(|| LabelShadow::Glass(d, glass_shadow(p, c))),
                );
            };
            let pill = |bounds: D2D_RECT_F, radius, fill| {
                let shape = round(
                    bounds,
                    if glass {
                        (bounds.bottom - bounds.top) * 0.5
                    } else {
                        radius * d
                    },
                );
                dc.FillRoundedRectangle(&shape, ink(fill));
                if glass {
                    dc.DrawRoundedRectangle(&shape, ink(p.glass_pill_border), 0.85 * d, None);
                }
                shape
            };
            dc.BeginDraw();
            dc.Clear(Some(&D2D1_COLOR_F::default()));

            dc.FillRectangle(&rect(0., 0., w, h), ink(surface));
            if let Some(g) = &self.glass {
                dc.FillRectangle(&rect(0., 0., w, h * 0.36), &g.sheen);
            }
            let field = pill(
                rect(10. * d, 10. * d, w - 10. * d, 54. * d),
                7.,
                p.header_tint,
            );
            if !glass {
                dc.DrawRoundedRectangle(&field, ink(p.border), d, None);
            }
            let inset = field.rect.left + field.radiusX;
            dc.FillRoundedRectangle(
                &round(rect(inset, 52. * d, w - inset, 54. * d), d),
                ink(p.accent),
            );
            let point = |x, y| {
                let mut v = D2D1_ELLIPSE::default().point;
                v.X = x;
                v.Y = y;
                v
            };
            dc.PushAxisAlignedClip(
                &rect(54. * d, 15. * d, w - 26. * d, 49. * d),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            for hit in layout.highlights {
                dc.FillRectangle(
                    &rect(
                        hit.left,
                        hit.top,
                        hit.left + hit.width,
                        hit.top + hit.height,
                    ),
                    ink(p.accent.with_alpha(0.35)),
                );
            }
            if glass && !input.query.is_empty() {
                dc.DrawTextLayout(
                    point(layout.origin, 20. * d),
                    &layout.text,
                    ink(glass_shadow(p, p.text_primary)),
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            dc.DrawTextLayout(
                point(layout.origin, 19. * d),
                &layout.text,
                ink(if input.query.is_empty() {
                    p.text_secondary
                } else {
                    p.text_primary
                }),
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            if input.focused {
                dc.FillRectangle(
                    &rect(layout.caret, 22. * d, layout.caret + 1.5 * d, 42. * d),
                    ink(p.accent),
                );
            }
            dc.PopAxisAlignedClip();
            let center = point(30. * d, 30. * d);
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: 7. * d,
                    radiusY: 7. * d,
                },
                ink(p.text_secondary),
                1.6 * d,
                None,
            );
            dc.DrawLine(
                point(35. * d, 35. * d),
                point(41. * d, 41. * d),
                ink(p.text_secondary),
                1.6 * d,
                None,
            );
            if no_matches {
                let [left, top, right, bottom] = super::quick_search::row_bounds(0, w, d);
                text(
                    crate::model::i18n::no_matching_items(),
                    &label,
                    rect(left, top, right, bottom),
                    p.text_secondary,
                );
            }
            for (i, row) in rows.iter().enumerate() {
                let [left, y, right, bottom] = super::quick_search::row_bounds(i, w, d);
                if i == selected {
                    pill(rect(left, y, right, bottom), 6., p.tile_selected);
                    let bar = if glass { 15. } else { 10. } * d;
                    dc.FillRoundedRectangle(
                        &round(
                            rect(bar, y + 12. * d, bar + 3. * d, bottom - 12. * d),
                            1.5 * d,
                        ),
                        ink(p.accent),
                    );
                }
                let icon = icon_rect(23. * d, y + 7. * d, 32. * d);
                let opacity = if row.is_offline && !p.high_contrast {
                    0.48
                } else {
                    1.
                };
                if let Some(bmp) = self.icons.get(&row.path) {
                    dc.DrawBitmap(
                        bmp,
                        Some(&icon),
                        opacity,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
                if row.is_offline {
                    let dot = offline_dot(icon, d);
                    dc.FillEllipse(&dot, ink(p.text_secondary));
                    dc.DrawEllipse(&dot, ink(p.surface_tint), d, None);
                }
                let badge_x = w - (38. + 13. * row.group.chars().count().min(8) as f32) * d;
                let x = badge_x - if row.accent.is_some() { 11. * d } else { 0. };
                text(
                    &row.name,
                    &label,
                    rect(68. * d, y, x - 12. * d, bottom),
                    p.item_text(i == selected, opacity),
                );
                pill(
                    rect(x, y + 11. * d, w - 21. * d, bottom - 11. * d),
                    6.,
                    p.tile_hover,
                );
                if let Some(accent) = row.accent {
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(x + 11. * d, (y + bottom) * 0.5),
                            radiusX: 3. * d,
                            radiusY: 3. * d,
                        },
                        ink(accent),
                    );
                }
                text(
                    &row.group,
                    &badge,
                    rect(badge_x + 8. * d, y, w - 26. * d, bottom),
                    if p.high_contrast {
                        p.highlight_text
                    } else {
                        p.text_secondary
                    },
                );
            }
            if glass {
                self.glass_rim(w, h, d);
            } else {
                let inset = 0.5 * d;
                dc.DrawRoundedRectangle(
                    &round(rect(inset, inset, w - inset, h - inset), 8. * d),
                    ink(p.border),
                    d,
                    None,
                );
            }
            dc.EndDraw(None, None)?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
    pub fn render(
        &mut self,
        state: &FenceRenderState<'_>,
        layout: &FenceLayout,
        p: &FluentPalette,
        icon_loader: &mut dyn FnMut(&Path) -> Option<IconPixels>,
    ) -> Result<()> {
        let d = state.dpi as f32 / 96.;
        let title = self.font(13.5 * d, FontStyle::Title)?;
        let count = self.font(11.5 * d, FontStyle::Normal)?;
        let scale = layout.tiles.first().map_or(d, |r| r.height as f32 / 88.);
        let label = self.font(11.5 * scale, FontStyle::Tile)?;
        let hint = if !state.frameless
            && !state.rolled_up
            && state.items.is_empty()
            && layout.viewport.height > 24
        {
            Some(self.font(13. * d, FontStyle::Hint)?)
        } else {
            None
        };
        let visible = || {
            layout
                .tiles
                .iter()
                .zip(state.items)
                .enumerate()
                .filter(|(_, (r, _))| !state.rolled_up && r.intersects(layout.viewport))
        };
        for (_, (_, item)) in visible() {
            self.cache_icon(item.path, icon_loader)?;
        }
        if !state.frameless {
            self.prepare_glass(p)?;
        }
        let dc = &self.dc;
        let accent = state.accent_override.unwrap_or(p.accent);
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let top = layout.header.height as f32;
        let fold = layout.fold_button.x as f32;
        // SAFETY: 所有资源均属于当前设备，帧内无提前返回，裁剪成对使用。
        unsafe {
            let ink = |c| {
                self.brush.SetColor(&color(c));
                &self.brush
            };
            let text =
                |s: &str, font: &IDWriteTextFormat, r: D2D_RECT_F, c: ColorRgba, shadow: bool| {
                    let shade = (shadow && self.glass.is_some())
                        .then(|| LabelShadow::Glass(d, glass_shadow(p, c)));
                    self.draw_label(s, font, r, c, shade);
                };
            dc.BeginDraw();
            dc.Clear(Some(&D2D1_COLOR_F::default()));
            if !state.frameless {
                dc.FillRectangle(&rect(0., 0., w, h), ink(p.surface_tint));
                if let Some(g) = &self.glass {
                    dc.FillRectangle(&rect(0., 0., w, h * 0.36), &g.sheen);
                }
            }
            if !state.frameless && state.show_header {
                dc.FillRectangle(&bounds(layout.header), ink(p.header_tint));
                let highlight =
                    ColorRgba::rgb(255, 255, 255).with_alpha(if p.is_dark { 0.14 } else { 0.65 });
                if !p.liquid_glass && !p.high_contrast {
                    dc.FillRectangle(&rect(8. * d, 0., w - 8. * d, 1.), ink(highlight));
                }
                if !state.rolled_up && (!p.liquid_glass || p.high_contrast) {
                    dc.FillRectangle(&rect(0., top, w, top + 1.), ink(p.border));
                }
                let point = |x, y| {
                    let mut v = D2D1_ELLIPSE::default().point;
                    v.X = x;
                    v.Y = y;
                    v
                };
                let mut x = 12. * d;
                if state.is_portal && state.can_go_up {
                    let button = header_back_button_rect(layout.header, state.dpi);
                    if button.width > 0 {
                        if state.back_button_hovered {
                            self.pill(round(bounds(button), 8. * d), p.tile_hover, p, d);
                        }
                        let cx = button.x as f32 + button.width as f32 / 2.;
                        let cy = button.y as f32 + button.height as f32 / 2.;
                        let tip = point(cx - 6. * d, cy);
                        for (dx, dy) in [(7., 0.), (0., -6.), (0., 6.)] {
                            dc.DrawLine(
                                tip,
                                point(cx + dx * d, cy + dy * d),
                                ink(if p.high_contrast && state.back_button_hovered {
                                    p.highlight_text
                                } else {
                                    p.text_primary
                                }),
                                1.7 * d,
                                None,
                            );
                        }
                        x = button.right() as f32 + 6. * d;
                    }
                }
                if state.accent_override.is_some() {
                    dc.FillRoundedRectangle(
                        &round(
                            rect(x, top / 2. - 7. * d, x + 3. * d, top / 2. + 7. * d),
                            1.5 * d,
                        ),
                        ink(accent),
                    );
                    x += 10. * d;
                }
                if state.is_portal {
                    let y = top / 2.;
                    let body = round(rect(x, y - 4. * d, x + 16. * d, y + 6. * d), 1.8 * d);
                    dc.FillRoundedRectangle(
                        &round(rect(x, y - 6. * d, x + 7. * d, y - 2. * d), 1.5 * d),
                        ink(accent),
                    );
                    dc.FillRoundedRectangle(&body, ink(accent));
                    dc.FillRectangle(
                        &rect(x + 2. * d, y - 2. * d, x + 14. * d, y - d),
                        ink(if p.high_contrast {
                            p.highlight_text
                        } else {
                            highlight
                        }),
                    );
                    x += 22. * d;
                }
                let menu = layout.menu_button_rect;
                let show_lock = state.locked && state.header_hovered && menu.width > 0;
                let mut count_right = menu.x as f32 - if show_lock { 18. * d } else { 0. };
                if state.always_on_top {
                    let radius = (3. * d).round();
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point((count_right - 7. * d).round(), (top / 2.).round()),
                            radiusX: radius,
                            radiusY: radius,
                        },
                        ink(accent),
                    );
                    count_right -= 14. * d;
                }
                let split = count_right - 38. * d;
                if split > x {
                    text(
                        state.title,
                        &title,
                        rect(x, 0., split, top),
                        p.text_primary,
                        true,
                    );
                }
                if split >= x {
                    text(
                        &state.items.len().to_string(),
                        &count,
                        rect(split + 4. * d, 0., count_right, top),
                        p.text_secondary,
                        false,
                    );
                }
                if state.header_hovered && menu.width > 0 {
                    let cx = menu.x as f32 + menu.width as f32 / 2.;
                    let cy = top / 2.;
                    if show_lock {
                        let x = (menu.x as f32 - 9. * d).round();
                        let y = cy.round();
                        let brush = ink(p.fold_chevron);
                        dc.DrawRoundedRectangle(
                            &round(rect(x - 3. * d, y - 6. * d, x + 3. * d, y + 3. * d), 3. * d),
                            brush,
                            1.5 * d,
                            None,
                        );
                        dc.FillRoundedRectangle(
                            &round(rect(x - 5. * d, y - d, x + 5. * d, y + 6. * d), 1.5 * d),
                            brush,
                        );
                    }
                    if state.menu_button_hovered {
                        let r = 13. * d;
                        self.pill(
                            round(rect(cx - r, cy - r, cx + r, cy + r), 6. * d),
                            p.tile_hover,
                            p,
                            d,
                        );
                    }
                    for dx in [-5., 0., 5.] {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: point(cx + dx * d, cy),
                                radiusX: 1.5 * d,
                                radiusY: 1.5 * d,
                            },
                            ink(if p.high_contrast && state.menu_button_hovered {
                                p.highlight_text
                            } else {
                                p.fold_chevron
                            }),
                        );
                    }
                }
                let cx = (fold + w) / 2.;
                if state.fold_button_hovered && self.glass.is_some() {
                    let r = 13. * d;
                    let cy = top / 2.;
                    self.pill(
                        round(rect(cx - r, cy - r, cx + r, cy + r), r),
                        p.tile_hover,
                        p,
                        d,
                    );
                }
                let dy = if state.rolled_up { 2. * d } else { -2. * d };
                for dx in [-4.5, 4.5] {
                    dc.DrawLine(
                        point(cx + dx * d, top / 2. - dy),
                        point(cx, top / 2. + dy),
                        ink(p.fold_chevron),
                        1.5 * d,
                        None,
                    );
                }
            }
            if !state.rolled_up {
                dc.PushAxisAlignedClip(&bounds(layout.viewport), D2D1_ANTIALIAS_MODE_ALIASED);
                if let Some(format) = &hint {
                    let message = if state.is_portal {
                        t("文件夹为空", "Folder is empty")
                    } else {
                        t("拖入文件到此分组", "Drop files here")
                    };
                    text(
                        message,
                        format,
                        bounds(layout.viewport),
                        if p.high_contrast {
                            p.text_secondary
                        } else {
                            p.text_secondary.with_alpha(0.65)
                        },
                        false,
                    );
                }
                for (i, (tile, item)) in visible() {
                    let r = bounds(*tile);
                    if !state.frameless && state.insertion == Some(i) {
                        let left = r.left.round();
                        dc.FillRoundedRectangle(
                            &round(
                                rect(
                                    left,
                                    r.top + 4. * d,
                                    left + (3. * d).round(),
                                    r.bottom - 4. * d,
                                ),
                                1.5 * d,
                            ),
                            ink(accent),
                        );
                    }
                    let selected = state.selected_tiles.contains(&i);
                    if selected || state.hovered_tile == Some(i) {
                        let pill = round(r, 6. * d);
                        if state.frameless && !p.high_contrast {
                            let fill = ColorRgba::rgb(220, 237, 255).with_alpha(if selected {
                                0.32
                            } else {
                                0.16
                            });
                            dc.FillRoundedRectangle(&pill, ink(fill));
                        } else {
                            self.pill(
                                pill,
                                if selected {
                                    p.tile_selected
                                } else {
                                    p.tile_hover
                                },
                                p,
                                d,
                            );
                        }
                        if !state.frameless && selected && self.glass.is_none() && !p.high_contrast
                        {
                            dc.DrawRoundedRectangle(&pill, ink(accent.with_alpha(0.55)), d, None);
                        }
                    }
                    let cx = (r.left + r.right) / 2.;
                    let icon = icon_rect(cx - 24. * scale, r.top + 4. * scale, 48. * scale);
                    let opacity = if item.is_offline && !p.high_contrast {
                        0.48
                    } else {
                        1.
                    };
                    if let Some(bmp) = self.icons.get(item.path) {
                        dc.DrawBitmap(
                            bmp,
                            Some(&icon),
                            opacity,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        );
                    } else {
                        let fill = if item.is_dir && !p.high_contrast {
                            accent.with_alpha(0.3)
                        } else {
                            p.border
                        };
                        dc.FillRoundedRectangle(
                            &round(icon, 8. * d),
                            ink(fill.with_alpha(fill.a * opacity)),
                        );
                    }
                    if !state.frameless && item.is_offline {
                        let dot = offline_dot(icon, scale);
                        dc.FillEllipse(&dot, ink(p.text_secondary));
                        dc.DrawEllipse(&dot, ink(p.surface_tint), d, None);
                    }
                    let label_rect =
                        rect(r.left, r.top + 55. * scale, r.right, r.top + 85. * scale);
                    if state.frameless && !p.high_contrast {
                        self.draw_label(
                            item.label,
                            &label,
                            label_rect,
                            ColorRgba::rgb(255, 255, 255).with_alpha(opacity),
                            Some(LabelShadow::Desktop(d)),
                        );
                    } else {
                        text(
                            item.label,
                            &label,
                            label_rect,
                            p.item_text(selected || state.hovered_tile == Some(i), opacity),
                            true,
                        );
                    }
                }
                if !state.frameless
                    && let Some(r) = state.marquee
                    && r.width > 0
                    && r.height > 0
                {
                    if !p.high_contrast {
                        dc.FillRectangle(&bounds(r), ink(p.accent.with_alpha(0.18)));
                    }
                    // 描边居中，向内偏移半个线宽以对齐像素边界。
                    let stroke = d.min(r.width.min(r.height) as f32);
                    let half = stroke * 0.5;
                    dc.DrawRectangle(
                        &rect(
                            r.x as f32 + half,
                            r.y as f32 + half,
                            r.right() as f32 - half,
                            r.bottom() as f32 - half,
                        ),
                        ink(if p.high_contrast {
                            p.accent
                        } else {
                            p.accent.with_alpha(0.85)
                        }),
                        stroke,
                        None,
                    );
                }
                dc.PopAxisAlignedClip();
                if !state.frameless && layout.max_scroll > 0 && layout.scrollbar.is_some() {
                    let len = layout.viewport.height as f32;
                    let thumb = layout.thumb_height as f32;
                    let y = top + (len - thumb) * layout.scroll_y as f32 / layout.max_scroll as f32;
                    let (width, tint) = if state.scrollbar_active {
                        (6. * d, p.scrollbar.with_alpha(p.scrollbar.a.max(0.75)))
                    } else {
                        (3. * d, p.scrollbar)
                    };
                    let right = w - 4. * d;
                    dc.FillRoundedRectangle(
                        &round(rect(right - width, y, right, y + thumb), width / 2.),
                        ink(tint),
                    );
                }
            }
            if !state.frameless && state.drop_active {
                dc.DrawRoundedRectangle(
                    &round(rect(d, d, w - d, h - d), 8. * d),
                    ink(state.accent_override.unwrap_or(p.drop_highlight)),
                    2. * d,
                    None,
                );
            }
            if !state.frameless {
                self.glass_rim(w, h, d);
            }
            // 无边框窗口可能不绘制 DWM 非客户区边框。
            if !state.frameless && p.high_contrast {
                dc.DrawRectangle(&rect(0.5, 0.5, w - 0.5, h - 0.5), ink(p.border), 1., None);
            }
            dc.EndDraw(None, None)?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}
fn icon_rect(left: f32, top: f32, size: f32) -> D2D_RECT_F {
    let (x, y, size) = (left.round(), top.round(), size.round());
    rect(x, y, x + size, y + size)
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
fn bounds(r: RectI) -> D2D_RECT_F {
    rect(r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32)
}
fn glass_shadow(p: &FluentPalette, c: ColorRgba) -> ColorRgba {
    if p.is_dark {
        ColorRgba::rgb(0, 0, 0).with_alpha(0.42 * c.a)
    } else {
        ColorRgba::rgb(255, 255, 255).with_alpha(0.55 * c.a)
    }
}

fn round(rect: D2D_RECT_F, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    }
}
fn color(ColorRgba { r, g, b, a }: ColorRgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

// 设置页沿用分区的交换链、字体缓存和玻璃画刷。进入绘制前完成所有可失败的资源创建。
use crate::model::settings::Bounds;
pub(super) enum Face {
    Heading,
    Label,
    Body,
    Caption,
    Center,
}
pub(super) struct Canvas<'a> {
    surface: &'a FenceSurface,
    scale: f32,
    palette: &'a FluentPalette,
    heading: IDWriteTextFormat,
    label: IDWriteTextFormat,
    body: IDWriteTextFormat,
    caption: IDWriteTextFormat,
    center: IDWriteTextFormat,
}
impl Canvas<'_> {
    fn pixels(&self, r: Bounds) -> D2D_RECT_F {
        let d = self.scale;
        rect(r.x * d, r.y * d, (r.x + r.w) * d, (r.y + r.h) * d)
    }
    pub fn text(&self, r: Bounds, value: &str, face: Face, ink: ColorRgba) {
        let font = match face {
            Face::Heading => &self.heading,
            Face::Label => &self.label,
            Face::Body => &self.body,
            Face::Caption => &self.caption,
            Face::Center => &self.center,
        };
        let s = self.surface;
        // SAFETY: 字符缓冲区与布局矩形在同步绘制期间有效。
        unsafe {
            s.brush.SetColor(&color(ink));
            s.dc.DrawText(
                &value.encode_utf16().collect::<Vec<_>>(),
                font,
                &self.pixels(r),
                &s.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    pub fn fill(&self, r: Bounds, radius: f32, ink: ColorRgba) {
        let s = self.surface;
        // SAFETY: 画刷和上下文由当前表面持有，调用位于同一绘制帧。
        unsafe {
            s.brush.SetColor(&color(ink));
            s.dc.FillRoundedRectangle(&round(self.pixels(r), radius * self.scale), &s.brush);
        }
    }
    pub fn outline(&self, r: Bounds, radius: f32, ink: ColorRgba) {
        let s = self.surface;
        // SAFETY: 画刷和圆角矩形在同步描边期间有效。
        unsafe {
            s.brush.SetColor(&color(ink));
            s.dc.DrawRoundedRectangle(
                &round(self.pixels(r), radius * self.scale),
                &s.brush,
                self.scale,
                None,
            );
        }
    }
    pub fn pill(&self, r: Bounds, ink: ColorRgba) {
        self.surface.pill(
            round(self.pixels(r), 9. * self.scale),
            ink,
            self.palette,
            self.scale,
        );
    }
}
impl FenceSurface {
    pub(super) fn render_settings(
        &mut self,
        d: f32,
        p: &FluentPalette,
        draw: impl FnOnce(&Canvas<'_>),
    ) -> Result<()> {
        self.prepare_glass(p)?;
        let canvas = Canvas {
            heading: self.font(25. * d, FontStyle::Title)?,
            label: self.font(15. * d, FontStyle::Title)?,
            body: self.font(14. * d, FontStyle::Normal)?,
            caption: self.font(12.5 * d, FontStyle::Normal)?,
            center: self.font(13. * d, FontStyle::Hint)?,
            surface: self,
            scale: d,
            palette: p,
        };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        // SAFETY: 绘制闭包只使用本表面的同步绘图方法，开始和结束一一对应。
        unsafe {
            self.dc.BeginDraw();
            self.dc.Clear(Some(&color(if p.high_contrast {
                p.surface_tint
            } else {
                p.surface_tint
                    .with_alpha(if p.liquid_glass { 0.60 } else { 0.78 })
            })));
            if let Some(g) = &self.glass {
                self.dc.FillRectangle(&rect(0., 0., w, h * 0.36), &g.sheen);
            }
            draw(&canvas);
            self.glass_rim(w, h, d);
            self.dc.EndDraw(None, None)?;
            self.chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_layout_tracks_utf16_selection_and_scroll() -> Result<()> {
        // SAFETY: 共享工厂创建独立文本格式，字体名和区域名均为静态宽字符串。
        let (factory, font) = unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = factory.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                19.,
                w!("zh-CN"),
            )?;
            font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            (factory, font)
        };
        let mut input = SearchInput {
            query: "",
            placeholder: "搜索",
            selection: (0, 0),
            focused: true,
            first: 0,
            caret: 0,
        };
        let empty = input.layout(&factory, &font, 520., 1.)?;
        assert_eq!(empty.caret, 54.);
        assert!(empty.highlights.is_empty());

        input.query = "中😀文";
        input.selection = (1, 3);
        input.caret = 3;
        let selected = input.layout(&factory, &font, 520., 1.)?;
        assert_eq!(
            selected
                .highlights
                .iter()
                .map(|hit| hit.length)
                .sum::<u32>(),
            2
        );
        input.caret = 1;
        assert!(input.layout(&factory, &font, 520., 1.)?.caret < selected.caret);

        input.query = "abcdefghijklmnopqrst";
        input.selection = (20, 20);
        input.caret = 20;
        let scrolled = input.layout(&factory, &font, 80., 1.)?;
        assert!(scrolled.origin < 54.);
        assert!((54.0..134.0).contains(&scrolled.caret));
        Ok(())
    }
}
