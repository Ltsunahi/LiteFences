use crate::model::config::{BackdropStyle, ThemeMode};
use windows::{
    Win32::{
        Foundation::FreeLibrary,
        Graphics::Gdi::{
            COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
            GetSysColor,
        },
        System::{LibraryLoader::*, Registry::*},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    },
    core::{PCSTR, PCWSTR, w},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorRgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}
impl ColorRgba {
    pub(crate) fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: b as f32 / 255.,
            a: 1.,
        }
    }
    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            a: a.clamp(0., 1.),
            ..self
        }
    }
    pub fn to_colorref_bgr(self) -> u32 {
        let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
        byte(self.r) | byte(self.g) << 8 | byte(self.b) << 16
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluentPalette {
    pub is_dark: bool,
    pub high_contrast: bool,
    pub liquid_glass: bool,
    pub glass_sheen_top: ColorRgba,
    pub glass_rim_bright: ColorRgba,
    pub glass_rim_mid: ColorRgba,
    pub glass_rim_bottom: ColorRgba,
    pub glass_pill_border: ColorRgba,
    pub highlight_text: ColorRgba,
    pub accent: ColorRgba,
    pub surface_tint: ColorRgba,
    pub header_tint: ColorRgba,
    pub border: ColorRgba,
    pub text_primary: ColorRgba,
    pub text_secondary: ColorRgba,
    pub tile_hover: ColorRgba,
    pub tile_selected: ColorRgba,
    pub drop_highlight: ColorRgba,
    pub scrollbar: ColorRgba,
    pub fold_chevron: ColorRgba,
}
impl FluentPalette {
    // 原生 EDIT 只接受不透明的 COLORREF，深色主题不能直接使用白色玻璃高光。
    pub(super) fn search_field(&self) -> ColorRgba {
        if self.high_contrast {
            self.surface_tint
        } else if self.is_dark {
            ColorRgba::rgb(44, 44, 50)
        } else {
            ColorRgba::rgb(255, 255, 255)
        }
    }

    pub(super) fn item_text(&self, highlighted: bool, opacity: f32) -> ColorRgba {
        if !self.high_contrast {
            self.text_primary.with_alpha(opacity)
        } else if highlighted {
            self.highlight_text
        } else {
            self.text_primary
        }
    }
}

fn dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    // SAFETY: 调用方传入以零结尾的常量，缓冲区恰好容纳 DWORD。
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    }
    .is_ok()
    .then_some(value)
}
pub fn query_system_dark_mode() -> bool {
    dword(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
    ) != Some(1)
}
pub fn query_system_accent_color() -> ColorRgba {
    let [r, g, b, _] = dword(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor"))
        .unwrap_or(0xffd47800)
        .to_le_bytes();
    ColorRgba::rgb(r, g, b)
}
pub fn query_high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: 两处大小均与栈上结构一致，系统同步写入。
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            Default::default(),
        )
    };
    result.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn high_contrast_palette() -> FluentPalette {
    let channels = |index| {
        // SAFETY: 只查询系统定义的颜色索引，返回值为 COLORREF。
        let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        (r, g, b)
    };
    let color = |index| {
        let (r, g, b) = channels(index);
        ColorRgba::rgb(r, g, b)
    };
    let (r, g, b) = channels(COLOR_WINDOW);
    let window = ColorRgba::rgb(r, g, b);
    let text = color(COLOR_WINDOWTEXT);
    let accent = color(COLOR_HIGHLIGHT);
    FluentPalette {
        high_contrast: true,
        liquid_glass: false,
        glass_sheen_top: window,
        glass_rim_bright: text,
        glass_rim_mid: text,
        glass_rim_bottom: text,
        glass_pill_border: text,
        is_dark: crate::model::color::is_dark_background(r, g, b),
        highlight_text: color(COLOR_HIGHLIGHTTEXT),
        accent,
        surface_tint: window,
        header_tint: window,
        border: text,
        text_primary: text,
        text_secondary: color(COLOR_GRAYTEXT),
        tile_hover: accent,
        tile_selected: accent,
        drop_highlight: accent,
        scrollbar: text,
        fold_chevron: text,
    }
}

pub fn resolve_palette(mode: ThemeMode, fence_opacity: f32) -> FluentPalette {
    resolve_palette_for_backdrop(mode, fence_opacity, BackdropStyle::default())
}

pub fn resolve_palette_for_backdrop(
    mode: ThemeMode,
    fence_opacity: f32,
    backdrop: BackdropStyle,
) -> FluentPalette {
    if query_high_contrast() {
        return high_contrast_palette();
    }
    let is_dark = match mode {
        ThemeMode::System => query_system_dark_mode(),
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
    };
    let accent = query_system_accent_color();
    let rgb = ColorRgba::rgb;
    let (surface, header, ink, edge) = if is_dark {
        (
            rgb(32, 32, 34),
            rgb(44, 44, 47),
            rgb(255, 255, 255),
            rgb(255, 255, 255),
        )
    } else {
        (
            rgb(243, 243, 245),
            rgb(252, 252, 253),
            rgb(26, 26, 26),
            rgb(0, 0, 0),
        )
    };
    let opacity = if fence_opacity.is_finite() {
        fence_opacity.clamp(0.05, 1.)
    } else {
        0.85
    };
    let liquid_glass = backdrop == BackdropStyle::LiquidGlass;
    let white = rgb(255, 255, 255);
    let glass = |dark, light| white.with_alpha(if is_dark { dark } else { light });
    let (surface_tint, header_tint) = if liquid_glass {
        let tint = if is_dark {
            rgb(18, 20, 26).with_alpha((opacity * 0.28).clamp(0.02, 0.42))
        } else {
            rgb(248, 250, 255).with_alpha((opacity * 0.30).clamp(0.03, 0.46))
        };
        (tint, glass(0.04 + opacity * 0.06, 0.10 + opacity * 0.14))
    } else {
        let surface_alpha = (opacity * if is_dark { 0.42 } else { 0.52 }).clamp(0.08, 0.72);
        let header_alpha = (opacity * if is_dark { 0.54 } else { 0.64 }).clamp(0.12, 0.82);
        (
            surface.with_alpha(surface_alpha),
            header.with_alpha(header_alpha),
        )
    };
    FluentPalette {
        is_dark,
        high_contrast: false,
        liquid_glass,
        glass_sheen_top: glass(0.05, 0.14),
        glass_rim_bright: glass(0.16, 0.32),
        glass_rim_mid: glass(0.03, 0.08),
        glass_rim_bottom: glass(0.07, 0.16),
        glass_pill_border: glass(0.18, 0.36),
        highlight_text: ink,
        accent,
        surface_tint,
        header_tint,
        border: if liquid_glass {
            edge.with_alpha(if is_dark { 0.05 } else { 0.06 })
        } else {
            edge.with_alpha(if is_dark { 0.14 } else { 0.10 })
        },
        text_primary: ink,
        text_secondary: ink.with_alpha(0.72),
        tile_hover: if liquid_glass {
            glass(0.12, 0.30)
        } else {
            accent.with_alpha(if is_dark { 0.20 } else { 0.10 })
        },
        tile_selected: accent.with_alpha(if liquid_glass {
            if is_dark { 0.28 } else { 0.18 }
        } else if is_dark {
            0.36
        } else {
            0.22
        }),
        drop_highlight: accent.with_alpha(0.82),
        scrollbar: ink.with_alpha(0.45),
        fold_chevron: ink.with_alpha(0.80),
    }
}

pub fn enable_native_dark_menus(is_dark: bool) {
    const FORCE_DARK: i32 = 2;
    const FORCE_LIGHT: i32 = 3;
    type SetMode = unsafe extern "system" fn(i32) -> i32;
    type Flush = unsafe extern "system" fn();
    // SAFETY: 仅从系统目录加载，序号按 Windows 10 1903+ 的 ABI 调用，调用期间保持模块有效。
    unsafe {
        let Ok(lib) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return;
        };
        if let Some(set) = GetProcAddress(lib, PCSTR(135usize as _)) {
            let set: SetMode = std::mem::transmute(set);
            set(if is_dark { FORCE_DARK } else { FORCE_LIGHT });
            if let Some(flush) = GetProcAddress(lib, PCSTR(136usize as _)) {
                let flush: Flush = std::mem::transmute(flush);
                flush();
            }
        }
        let _ = FreeLibrary(lib);
    }
}

#[test]
fn colorref_ignores_alpha_and_packs_red_first() {
    let blue = ColorRgba::rgb(0, 0x78, 0xd4);
    assert_eq!(blue.with_alpha(0.5).to_colorref_bgr(), 0x00d47800);
    assert_eq!(blue.with_alpha(-1.).a, 0.);
    assert_eq!(blue.with_alpha(2.).a, 1.);
}
