//! Fast integer YCbCr and RGB conversion directly to downscaled RGBA8 frames.

use crate::Frame;

const MAX_DIM: u32 = 16_384;

pub(super) fn fit_size(src_w: u32, src_h: u32, fit: (u32, u32)) -> Option<(u32, u32)> {
    if src_w == 0 || src_h == 0 || src_w > MAX_DIM || src_h > MAX_DIM {
        return None;
    }
    let fw = fit.0.max(16);
    let fh = fit.1.max(16);
    if src_w <= fw && src_h <= fh {
        return Some((src_w, src_h));
    }
    let scale = (f64::from(fw) / f64::from(src_w)).min(f64::from(fh) / f64::from(src_h));
    let ow = ((f64::from(src_w) * scale).round() as u32).max(1);
    let oh = ((f64::from(src_h) * scale).round() as u32).max(1);
    Some((ow, oh))
}

#[inline]
fn yuv_pixel(y: i32, cb: i32, cr: i32, full_range: bool) -> [u8; 4] {
    let (c, d, e) = if full_range {
        (y * 256, cb - 128, cr - 128)
    } else {
        ((y - 16).max(0) * 298, cb - 128, cr - 128)
    };
    let r = ((c + 409 * e + 128) >> 8).clamp(0, 255) as u8;
    let g = ((c - 100 * d - 208 * e + 128) >> 8).clamp(0, 255) as u8;
    let b = ((c + 516 * d + 128) >> 8).clamp(0, 255) as u8;
    [r, g, b, 255]
}

/// Convert 8-bit planar YUV 4:2:0 (`I420`) to a downscaled RGBA8 [`Frame`].
#[allow(clippy::too_many_arguments)]
pub(super) fn i420_u8(
    y: &[u8],
    y_stride: usize,
    u: &[u8],
    uv_stride: usize,
    v: &[u8],
    src_w: u32,
    src_h: u32,
    fit: (u32, u32),
) -> Option<Frame> {
    let (ow, oh) = fit_size(src_w, src_h, fit)?;
    let (sw, sh) = (src_w as usize, src_h as usize);
    let cw = sw.div_ceil(2);
    let ch = sh.div_ceil(2);
    if y.len() < (sh - 1) * y_stride + sw
        || u.len() < (ch - 1) * uv_stride + cw
        || v.len() < (ch - 1) * uv_stride + cw
    {
        return None;
    }
    let mut rgba = vec![0u8; ow as usize * oh as usize * 4];
    for dy in 0..oh as usize {
        let sy = (dy * sh / oh as usize).min(sh - 1);
        let cy = (sy >> 1).min(ch - 1);
        let y_row = &y[sy * y_stride..sy * y_stride + sw];
        let u_row = &u[cy * uv_stride..cy * uv_stride + cw];
        let v_row = &v[cy * uv_stride..cy * uv_stride + cw];
        let dst_row = &mut rgba[dy * ow as usize * 4..(dy + 1) * ow as usize * 4];
        for (dx, px) in dst_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let sx = (dx * sw / ow as usize).min(sw - 1);
            let cx = (sx >> 1).min(cw - 1);
            *px = yuv_pixel(
                i32::from(y_row[sx]),
                i32::from(u_row[cx]),
                i32::from(v_row[cx]),
                false,
            );
        }
    }
    Some(Frame {
        width: ow,
        height: oh,
        rgba,
    })
}

/// Convert 8..=16-bit planar YUV (4:2:0 / 4:2:2 / 4:4:4 / monochrome) to RGBA8.
#[allow(clippy::too_many_arguments)]
pub(super) fn planar_u16(
    y: &[u16],
    u: &[u16],
    v: &[u16],
    strides: [usize; 3],
    heights: [usize; 3],
    bit_depth: [u8; 2],
    sub_x: usize,
    sub_y: usize,
    monochrome: bool,
    full_range: bool,
    src_w: u32,
    src_h: u32,
    fit: (u32, u32),
) -> Option<Frame> {
    let (ow, oh) = fit_size(src_w, src_h, fit)?;
    let (sw, sh) = (src_w as usize, src_h as usize);
    if strides[0] < sw || heights[0] < sh || y.len() < (sh - 1) * strides[0] + sw {
        return None;
    }
    let y_shift = bit_depth[0].saturating_sub(8);
    let c_shift = bit_depth[1].saturating_sub(8);
    let (cw, ch) = (strides[1].max(1), heights[1].max(1));
    if !monochrome && (u.len() < (ch - 1) * strides[1] + cw || v.len() < (ch - 1) * strides[2] + cw)
    {
        return None;
    }
    let mut rgba = vec![0u8; ow as usize * oh as usize * 4];
    for dy in 0..oh as usize {
        let sy = (dy * sh / oh as usize).min(sh - 1);
        let y_row = &y[sy * strides[0]..sy * strides[0] + sw];
        let cy = (sy >> sub_y).min(ch - 1);
        let dst_row = &mut rgba[dy * ow as usize * 4..(dy + 1) * ow as usize * 4];
        for (dx, px) in dst_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let sx = (dx * sw / ow as usize).min(sw - 1);
            let luma = i32::from(y_row[sx] >> y_shift);
            if monochrome {
                *px = yuv_pixel(luma, 128, 128, full_range);
            } else {
                let cx = (sx >> sub_x).min(cw - 1);
                let cb = i32::from(u[cy * strides[1] + cx] >> c_shift);
                let cr = i32::from(v[cy * strides[2] + cx] >> c_shift);
                *px = yuv_pixel(luma, cb, cr, full_range);
            }
        }
    }
    Some(Frame {
        width: ow,
        height: oh,
        rgba,
    })
}

/// Scale 1-, 3-, or 4-channel 8-bit pixels (from MJPEG) to RGBA8.
pub(super) fn scale_rgb(
    src: &[u8],
    channels: usize,
    src_w: u32,
    src_h: u32,
    fit: (u32, u32),
) -> Option<Frame> {
    if !matches!(channels, 1 | 3 | 4) {
        return None;
    }
    let (ow, oh) = fit_size(src_w, src_h, fit)?;
    let (sw, sh) = (src_w as usize, src_h as usize);
    if src.len() < sw.checked_mul(sh)?.checked_mul(channels)? {
        return None;
    }
    let mut rgba = vec![0u8; ow as usize * oh as usize * 4];
    for dy in 0..oh as usize {
        let sy = (dy * sh / oh as usize).min(sh - 1);
        let dst_row = &mut rgba[dy * ow as usize * 4..(dy + 1) * ow as usize * 4];
        for (dx, px) in dst_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let sx = (dx * sw / ow as usize).min(sw - 1);
            let p = &src[(sy * sw + sx) * channels..];
            *px = match channels {
                1 => [p[0], p[0], p[0], 255],
                3 => [p[0], p[1], p[2], 255],
                _ => [p[0], p[1], p[2], p[3]],
            };
        }
    }
    Some(Frame {
        width: ow,
        height: oh,
        rgba,
    })
}
