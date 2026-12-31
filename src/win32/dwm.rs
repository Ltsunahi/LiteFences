use crate::model::config::BackdropStyle;
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::*,
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::Controls::MARGINS,
    },
    core::{s, w},
};

fn set(hwnd: HWND, key: DWMWINDOWATTRIBUTE, value: u32) -> windows::core::Result<()> {
    // SAFETY: 本模块使用的属性均为四字节值，DWM 同步读取。
    unsafe { DwmSetWindowAttribute(hwnd, key, (&raw const value).cast(), 4) }
}

pub fn apply_window_theme(hwnd: HWND, is_dark: bool) {
    let _ = set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, is_dark as u32);
    let _ = set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
}

pub fn apply_border(
    hwnd: HWND,
    palette: &super::theme::FluentPalette,
    focus_color: Option<super::theme::ColorRgba>,
) {
    let border = if palette.high_contrast {
        palette.border.to_colorref_bgr()
    } else if let Some(color) = focus_color {
        color.to_colorref_bgr()
    } else if palette.liquid_glass {
        DWMWA_COLOR_NONE
    } else {
        DWMWA_COLOR_DEFAULT
    };
    let _ = set(hwnd, DWMWA_BORDER_COLOR, border);
}

pub fn apply_window_material(
    hwnd: HWND,
    backdrop: BackdropStyle,
    palette: &super::theme::FluentPalette,
    focus_color: Option<super::theme::ColorRgba>,
) {
    let is_dark = palette.is_dark;
    apply_window_theme(hwnd, is_dark);
    apply_border(hwnd, palette, focus_color);
    let glass = !palette.high_contrast && backdrop == BackdropStyle::LiquidGlass;
    if !glass {
        apply_accent(hwnd, None);
    }
    if palette.high_contrast || glass {
        let _ = set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE.0 as u32);
    }
    if palette.high_contrast {
        // SAFETY: 零边距结构在同步调用期间有效。
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        }
        return;
    }
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    // SAFETY: 边距结构在同步调用期间有效。
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
    let material = match backdrop {
        BackdropStyle::LiquidGlass => {
            apply_glass_opacity(hwnd, palette);
            return;
        }
        BackdropStyle::Acrylic => DWMSBT_TRANSIENTWINDOW,
        BackdropStyle::Mica => DWMSBT_MAINWINDOW,
        BackdropStyle::MicaAlt => DWMSBT_TABBEDWINDOW,
    };
    if set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, material.0 as u32).is_err() {
        apply_accent(hwnd, Some(if is_dark { 0xcc202020 } else { 0xccf3f3f3 }));
    }
}

pub(super) fn apply_glass_opacity(hwnd: HWND, palette: &super::theme::FluentPalette) {
    if palette.liquid_glass && !palette.high_contrast {
        apply_accent(hwnd, glass_gradient(palette.is_dark, palette.opacity));
    }
}

fn glass_gradient(dark: bool, opacity: f32) -> Option<u32> {
    if opacity <= 0.15 {
        return None;
    }
    // WCA_ACCENT_POLICY 使用 AABBGGRR，低于模糊阈值时仅保留合成层。
    let alpha = (4. + 84. * (opacity - 0.15) / 0.85).round() as u32;
    let bgr = if dark { 0x1a1614 } else { 0xfaf6f4 };
    Some((alpha << 24) | bgr)
}

fn apply_accent(hwnd: HWND, gradient: Option<u32>) {
    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        gradient: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Attribute {
        kind: u32,
        data: *mut AccentPolicy,
        size: usize,
    }
    type Apply = unsafe extern "system" fn(HWND, *mut Attribute) -> i32;
    let mut policy = AccentPolicy {
        state: if gradient.is_some() { 4 } else { 0 },
        flags: if gradient.is_some() { 2 } else { 0 },
        gradient: gradient.unwrap_or_default(),
        animation: 0,
    };
    let mut attr = Attribute {
        kind: 19,
        data: &mut policy,
        size: size_of::<AccentPolicy>(),
    };
    // SAFETY: user32 是静态依赖，按 WCA_ACCENT_POLICY 的 C 布局同步传入栈上数据。
    unsafe {
        let Ok(lib) = GetModuleHandleW(w!("user32.dll")) else {
            return;
        };
        if let Some(proc) = GetProcAddress(lib, s!("SetWindowCompositionAttribute")) {
            let apply: Apply = std::mem::transmute(proc);
            apply(hwnd, &mut attr);
        }
    }
}

#[test]
fn glass_blur_threshold_and_tint() {
    assert_eq!(glass_gradient(true, 0.05), None);
    assert_eq!(glass_gradient(false, 0.15), None);
    assert_eq!(glass_gradient(true, 0.151), Some(0x041a1614));
    assert_eq!(glass_gradient(false, 1.), Some(0x58faf6f4));
}
