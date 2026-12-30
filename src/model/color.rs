/// 用 sRGB 相对亮度判断系统窗口背景的明暗。
pub fn is_dark_background(r: u8, g: u8, b: u8) -> bool {
    let linear = |byte: u8| {
        let c = f32::from(byte) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    // 黑白文字对比度相等时，相对亮度约为 0.179。
    luminance < 0.179
}

#[test]
fn background_darkness_uses_relative_luminance() {
    assert!(is_dark_background(0, 0, 0));
    assert!(!is_dark_background(255, 255, 255));
    assert!(is_dark_background(0, 0, 255));
    assert!(!is_dark_background(0, 255, 0));
    assert!(is_dark_background(117, 117, 117));
    assert!(!is_dark_background(118, 118, 118));
}
