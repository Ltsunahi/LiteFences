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
