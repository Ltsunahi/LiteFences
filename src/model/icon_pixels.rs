//! 图标缩放始终在预乘 BGRA 空间内进行，避免透明边缘产生色晕。

/// 预乘像素的任一颜色通道都不会超过透明度。
pub(crate) fn needs_premultiply(pixels: &[u8]) -> bool {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|[b, g, r, a]| b > a || g > a || r > a)
}

/// 大画布只有左上角有内容时，改用较小的系统图像列表。
pub(crate) fn is_corner_icon(src: &[u8], width: usize, height: usize) -> bool {
    if width < 128 || byte_len(width, height) != Some(src.len()) {
        return false;
    }
    let mut visible = false;
    for (i, [_, _, _, alpha]) in src.as_chunks::<4>().0.iter().enumerate() {
        if *alpha != 0 {
            if i % width >= 64 || i / width >= 64 {
                return false;
            }
            visible = true;
        }
    }
    visible
}

/// Shell 有时会把小图标居中放在大画布上，外沿可能还有一圈灰框。
pub fn is_framed_small_icon(pixels: &[u8], width: usize, height: usize) -> bool {
    if width < 96 || height < 96 || byte_len(width, height) != Some(pixels.len()) {
        return false;
    }
    let outer = (width * 10 / 100).max(8);
    let inner = (width * 24 / 100).max(20);
    if height <= 2 * inner {
        return false;
    }

    let area = |margin| (width - 2 * margin) * (height - 2 * margin);
    // 可见率达到 2% 所需的最少像素数。正常图标一般在前几行就能排除。
    let moat_limit = (area(outer) - area(inner)).div_ceil(50);
    let center_min = area(inner).div_ceil(50);
    // 96 像素画布上的 6 像素边框占外圈约 69%，保留余量并排除近乎实心的外圈。
    let strip_area = area(0) - area(outer);
    let strip_limit = strip_area - strip_area / 5;
    let mut strip = 0;
    let mut moat = 0;
    let mut center = 0;
    for (y, row) in pixels.as_chunks::<4>().0.chunks_exact(width).enumerate() {
        let dy = y.min(height - 1 - y);
        for (x, [_, _, _, alpha]) in row.iter().enumerate() {
            if *alpha < 24 {
                continue;
            }
            let edge = dy.min(x).min(width - 1 - x);
            if edge >= inner {
                center += 1;
            } else if edge >= outer {
                moat += 1;
                if moat >= moat_limit {
                    return false;
                }
            } else {
                strip += 1;
                if strip >= strip_limit {
                    return false;
                }
            }
        }
    }
    center >= center_min
}

fn byte_len(w: usize, h: usize) -> Option<usize> {
    w.checked_mul(h)?.checked_mul(4)
}

// 缩小时以目标边长为单位细分源像素，交叠长度就是权重。
// 放大时用两倍目标边长表示像素中心坐标，边界处复制最外侧像素。
fn weights(src: u64, dst: u64, pos: u64) -> impl Iterator<Item = (usize, u64)> + Clone {
    let (start, end, unit) = if src >= dst {
        (pos * src, (pos + 1) * src, dst)
    } else {
        let unit = 2 * dst;
        let start = ((2 * pos + 1) * src)
            .saturating_sub(dst)
            .min((src - 1) * unit);
        (start, start + unit, unit)
    };
    (start / unit..end.div_ceil(unit)).map(move |i| {
        let overlap = end.min((i + 1) * unit) - start.max(i * unit);
        (i as usize, overlap)
    })
}

pub(crate) fn resample_bgra_premultiplied(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    // Win32 位图尺寸为正 i32，限制后双倍坐标乘积可放入 u64。
    if [src_w, src_h, dst_w, dst_h]
        .into_iter()
        .any(|n| n == 0 || n > i32::MAX as usize)
        || byte_len(src_w, src_h) != Some(src.len())
    {
        return Vec::new();
    }
    if (src_w, src_h) == (dst_w, dst_h) {
        return src.to_vec();
    }
    let Some(len) = byte_len(dst_w, dst_h) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if out.try_reserve_exact(len).is_err() {
        return out;
    }
    let pixels = src.as_chunks::<4>().0;
    for y in 0..dst_h {
        let rows = weights(src_h as u64, dst_h as u64, y as u64);
        for x in 0..dst_w {
            let cols = weights(src_w as u64, dst_w as u64, x as u64);
            let mut sum = [0.0; 4];
            let mut total = 0.0;
            for (row, wy) in rows.clone() {
                for (col, wx) in cols.clone() {
                    let Some(pixel) = pixels.get(row * src_w + col) else {
                        return Vec::new();
                    };
                    let area = (wx * wy) as f64;
                    total += area;
                    for (acc, channel) in sum.iter_mut().zip(pixel) {
                        *acc += f64::from(*channel) * area;
                    }
                }
            }
            out.extend(sum.map(|v| (v / total).round() as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::icon_cache::{ICON_BYTES, ICON_SIZE};

    const SIZE: usize = ICON_SIZE as usize;

    fn sample_icon(size: usize, border: usize, body: impl Fn(usize, usize) -> bool) -> Vec<u8> {
        let mut pixels = vec![0; size * size * 4];
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = i % size;
            let y = i / size;
            if x.min(y).min(size - 1 - x.max(y)) < border {
                *pixel = [128, 128, 128, 255];
            } else if body(x, y) {
                *pixel = [255, 80, 0, 255];
            }
        }
        pixels
    }

    #[test]
    fn detects_centered_legacy_icons_with_or_without_frame() {
        for (border, side) in [(0, 32), (1, 48), (2, 48), (6, 32)] {
            let core = (256 - side) / 2..(256 + side) / 2;
            let pixels = sample_icon(256, border, |x, y| core.contains(&x) && core.contains(&y));
            assert!(is_framed_small_icon(&pixels, 256, 256));
        }
        let empty_frame = sample_icon(256, 2, |_, _| false);
        assert!(!is_framed_small_icon(&empty_frame, 256, 256));
        let thick_frame = sample_icon(256, 25, |x, y| {
            (104..152).contains(&x) && (104..152).contains(&y)
        });
        assert!(!is_framed_small_icon(&thick_frame, 256, 256));
    }

    #[test]
    fn keeps_rounded_square_circle_and_document_icons() {
        let rounded = sample_icon(256, 0, |x, y| {
            let dx = x.abs_diff(x.clamp(60, 195));
            let dy = y.abs_diff(y.clamp(60, 195));
            dx * dx + dy * dy <= 32 * 32
        });
        let circle = sample_icon(256, 0, |x, y| {
            x.abs_diff(128).pow(2) + y.abs_diff(128).pow(2) <= 110 * 110
        });
        let document = sample_icon(256, 0, |x, y| {
            (48..208).contains(&x) && (18..238).contains(&y)
        });
        for pixels in [rounded, circle, document] {
            assert!(!is_framed_small_icon(&pixels, 256, 256));
        }
    }

    #[test]
    fn respects_alpha_and_two_percent_thresholds() {
        // 100 × 100 的中心区有 2704 个像素，环带有 3696 个像素。
        let mut pixels = vec![0; 100 * 100 * 4];
        let mut set_alpha = |x: usize, y: usize, alpha| {
            pixels[(y * 100 + x) * 4 + 3] = alpha;
        };
        for i in 0..54 {
            set_alpha(24 + i % 52, 24 + i / 52, 24);
        }
        assert!(!is_framed_small_icon(&pixels, 100, 100));
        pixels[(26 * 100 + 26) * 4 + 3] = 24;
        for x in 10..83 {
            pixels[(10 * 100 + x) * 4 + 3] = 24;
        }
        pixels[(10 * 100 + 83) * 4 + 3] = 23;
        assert!(is_framed_small_icon(&pixels, 100, 100));
        pixels[(10 * 100 + 83) * 4 + 3] = 24;
        assert!(!is_framed_small_icon(&pixels, 100, 100));
    }

    #[test]
    fn skips_small_and_invalid_icon_buffers() {
        for size in [48, 95, 96] {
            let pixels = sample_icon(size, 6, |x, y| {
                x.abs_diff(size / 2) < 10 && y.abs_diff(size / 2) < 10
            });
            assert_eq!(is_framed_small_icon(&pixels, size, size), size == 96);
        }
        assert!(!is_framed_small_icon(&[], usize::MAX, 256));
        assert!(!is_framed_small_icon(&[0; 4], 256, 256));
        assert!(!is_framed_small_icon(&vec![0; 256 * 96 * 4], 256, 96));
    }

    #[test]
    fn detects_straight_alpha_without_darkening_premultiplied_edges() {
        assert!(!needs_premultiply(&[
            0, 0, 0, 0, 128, 64, 32, 128, 255, 255, 255, 255
        ]));
        for pixel in [[129, 0, 0, 128], [0, 129, 0, 128], [0, 0, 1, 0]] {
            assert!(needs_premultiply(&pixel));
        }
    }

    #[test]
    fn downscale_factory_icon_averages_two_by_two() {
        let mut src = vec![0; 256 * 256 * 4];
        src.as_chunks_mut::<4>().0[257] = [64, 128, 192, 255];
        let out = resample_bgra_premultiplied(&src, 256, 256, SIZE, SIZE);
        assert_eq!(out.len(), ICON_BYTES);
        assert_eq!(&out[..4], &[16, 32, 48, 64]);
    }

    #[test]
    fn downscale_weights_fractional_area() {
        let mut src = vec![0; 256 * 256 * 4];
        // 首个目标像素覆盖 8/3 × 8/3，第三行第三列的权重为 1/16。
        src.as_chunks_mut::<4>().0[2 * 256 + 2] = [64, 128, 192, 255];
        let out = resample_bgra_premultiplied(&src, 256, 256, 96, 96);
        assert_eq!(out.len(), 96 * 96 * 4);
        assert_eq!(&out[..4], &[4, 8, 12, 16]);
    }

    #[test]
    fn upscale_interpolates_pixel_centers() {
        let mut src = vec![0; 64 * 64 * 4];
        src[..4].copy_from_slice(&[64, 128, 192, 240]);
        let out = resample_bgra_premultiplied(&src, 64, 64, SIZE, SIZE);
        assert_eq!(out.len(), ICON_BYTES);
        assert_eq!(&out[..8], &[64, 128, 192, 240, 48, 96, 144, 180]);
        assert_eq!(out.as_chunks::<4>().0[SIZE + 1], [36, 72, 108, 135]);
    }

    #[test]
    fn solid_alpha_and_edges_are_preserved() {
        for n in [48, SIZE, 256] {
            let pixel = [1, 42, 100, 127];
            let out = resample_bgra_premultiplied(&pixel.repeat(n * n), n, n, SIZE, SIZE);
            assert_eq!(out, pixel.repeat(SIZE * SIZE));
        }
    }

    #[test]
    fn invalid_dimensions_are_rejected() {
        for n in [0, 2, usize::MAX] {
            assert!(resample_bgra_premultiplied(&[0; 4], n, 1, SIZE, SIZE).is_empty());
        }
    }

    #[test]
    fn jumbo_requires_visible_pixels_only_in_first_64_square() {
        let mut src = vec![0; 256 * 256 * 4];
        assert!(!is_corner_icon(&src, 256, 256));
        for (x, y, expected) in [
            (47, 47, true),
            (63, 63, true),
            (64, 0, false),
            (0, 64, false),
            (255, 255, false),
        ] {
            let i = (y * 256 + x) * 4 + 3;
            src[i] = 1;
            assert_eq!(is_corner_icon(&src, 256, 256), expected);
            src[i] = 0;
        }
        assert!(!is_corner_icon(&[255; 48 * 48 * 4], 48, 48));
    }
}
