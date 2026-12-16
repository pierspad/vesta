use super::*;
fn median_u8(mut vals: Vec<u8>) -> u8 {
    if vals.is_empty() {
        return 0;
    }
    let mid = vals.len() / 2;
    let (_, median, _) = vals.select_nth_unstable(mid);
    *median
}

pub(super) fn estimate_background_rgb(rgba: &[u8], width: usize, height: usize) -> [u8; 3] {
    let mut rs = Vec::with_capacity(width * 2 + height * 2);
    let mut gs = Vec::with_capacity(width * 2 + height * 2);
    let mut bs = Vec::with_capacity(width * 2 + height * 2);

    let mut push_px = |x: usize, y: usize| {
        let off = (y * width + x) * 4;
        if let Some(px) = rgba.get(off..off + 4) {
            rs.push(px[0]);
            gs.push(px[1]);
            bs.push(px[2]);
        }
    };

    for x in 0..width {
        push_px(x, 0);
        if height > 1 {
            push_px(x, height - 1);
        }
    }
    for y in 1..height.saturating_sub(1) {
        push_px(0, y);
        if width > 1 {
            push_px(width - 1, y);
        }
    }

    [median_u8(rs), median_u8(gs), median_u8(bs)]
}

fn pixel_luma(rgb: [u8; 3]) -> f32 {
    0.299 * f32::from(rgb[0]) + 0.587 * f32::from(rgb[1]) + 0.114 * f32::from(rgb[2])
}

fn is_foreground_pixel(px: [u8; 4], bg: [u8; 3], bg_luma: f32) -> bool {
    if px[3] < 32 {
        return false;
    }
    let dr = (i32::from(px[0]) - i32::from(bg[0])).abs();
    let dg = (i32::from(px[1]) - i32::from(bg[1])).abs();
    let db = (i32::from(px[2]) - i32::from(bg[2])).abs();
    let max_diff = dr.max(dg).max(db);
    let luma_diff = (pixel_luma([px[0], px[1], px[2]]) - bg_luma).abs();
    max_diff > 28 || luma_diff > 24.0
}

/// Segments a rendered cue RGBA image into `(x0, y0, x1, y1)` inclusive line bounding boxes.
pub(super) fn segment_text_lines(
    rgba: &[u8],
    width: usize,
    height: usize,
    bg: [u8; 3],
) -> Vec<(usize, usize, usize, usize)> {
    let bg_luma = pixel_luma(bg);
    let mut row_bounds: Vec<Option<(usize, usize)>> = Vec::with_capacity(height);
    let mut global_min_x = usize::MAX;
    let mut global_max_x = 0usize;
    let mut global_min_y = usize::MAX;
    let mut global_max_y = 0usize;
    let mut has_fg = false;

    for y in 0..height {
        let mut r_min = usize::MAX;
        let mut r_max = 0usize;
        let mut row_fg = false;
        let row_off = y * width * 4;
        for x in 0..width {
            let off = row_off + x * 4;
            let Some(s) = rgba.get(off..off + 4) else {
                continue;
            };
            if is_foreground_pixel([s[0], s[1], s[2], s[3]], bg, bg_luma) {
                r_min = r_min.min(x);
                r_max = r_max.max(x);
                row_fg = true;
                has_fg = true;
                global_min_x = global_min_x.min(x);
                global_max_x = global_max_x.max(x);
                global_min_y = global_min_y.min(y);
                global_max_y = global_max_y.max(y);
            }
        }
        row_bounds.push(row_fg.then_some((r_min, r_max)));
    }

    if !has_fg {
        return Vec::new();
    }

    let mut raw_bands: Vec<(usize, usize)> = Vec::new();
    let mut in_band_start: Option<usize> = None;
    for (y, bounds) in row_bounds.iter().enumerate() {
        match (bounds.is_some(), in_band_start) {
            (true, None) => in_band_start = Some(y),
            (false, Some(start)) => {
                raw_bands.push((start, y - 1));
                in_band_start = None;
            }
            _ => {}
        }
    }
    if let Some(start) = in_band_start {
        raw_bands.push((start, height - 1));
    }

    // Merge vertical gaps <= MAX_VERTICAL_GAP_PX (3px) between active bands.
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in raw_bands {
        if let Some(prev) = merged.last_mut() {
            let gap = start.saturating_sub(prev.1 + 1);
            if gap <= MAX_VERTICAL_GAP_PX {
                prev.1 = end;
                continue;
            }
        }
        merged.push((start, end));
    }

    let mut out_boxes = Vec::new();
    for (y0, y1) in merged {
        if (y1 - y0 + 1) < MIN_LINE_HEIGHT_PX {
            continue;
        }
        let mut x0 = usize::MAX;
        let mut x1 = 0usize;
        for bounds in row_bounds[y0..=y1].iter().flatten() {
            x0 = x0.min(bounds.0);
            x1 = x1.max(bounds.1);
        }
        if x0 <= x1 {
            out_boxes.push(pad_box(x0, y0, x1, y1, width, height));
        }
    }

    if out_boxes.is_empty() {
        out_boxes.push(pad_box(
            global_min_x,
            global_min_y,
            global_max_x,
            global_max_y,
            width,
            height,
        ));
    }

    out_boxes
}

fn pad_box(
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    width: usize,
    height: usize,
) -> (usize, usize, usize, usize) {
    (
        x0.saturating_sub(LINE_PAD_PX),
        y0.saturating_sub(LINE_PAD_PX),
        (x1 + LINE_PAD_PX).min(width - 1),
        (y1 + LINE_PAD_PX).min(height - 1),
    )
}

fn sample_rgb_over_bg(rgba: &[u8], img_w: usize, x: usize, y: usize, bg: [u8; 3]) -> [f32; 3] {
    let off = (y * img_w + x) * 4;
    let Some(px) = rgba.get(off..off + 4) else {
        return [f32::from(bg[0]), f32::from(bg[1]), f32::from(bg[2])];
    };
    if px[3] == 255 {
        return [f32::from(px[0]), f32::from(px[1]), f32::from(px[2])];
    }
    let alpha = f32::from(px[3]) / 255.0;
    let inv = 1.0 - alpha;
    [
        f32::from(px[0]) * alpha + f32::from(bg[0]) * inv,
        f32::from(px[1]) * alpha + f32::from(bg[1]) * inv,
        f32::from(px[2]) * alpha + f32::from(bg[2]) * inv,
    ]
}

pub(super) fn preprocess_line_strip(
    rgba: &[u8],
    img_w: usize,
    bg: [u8; 3],
    box_coords: (usize, usize, usize, usize),
) -> TensorValue {
    let (x0, y0, x1, y1) = box_coords;
    let crop_w = x1 - x0 + 1;
    let crop_h = y1 - y0 + 1;

    let proportional_w = ((crop_w as f32 / crop_h as f32) * TARGET_LINE_HEIGHT as f32)
        .round()
        .clamp(1.0, MAX_LINE_WIDTH) as usize;
    let target_w = proportional_w.max(MIN_LINE_WIDTH as usize).div_ceil(8) * 8;
    let target_h = TARGET_LINE_HEIGHT;

    let plane = target_h * target_w;
    let mut tensor = vec![0.0f32; 3 * plane];
    for ch in 0..3 {
        let bg_norm = ((f32::from(bg[ch]) / 255.0) - 0.5) / 0.5;
        tensor[ch * plane..(ch + 1) * plane].fill(bg_norm);
    }

    for dy in 0..target_h {
        let sy_f = if target_h > 1 && crop_h > 1 {
            ((dy as f32 + 0.5) * (crop_h as f32 / target_h as f32) - 0.5)
                .clamp(0.0, (crop_h - 1) as f32)
        } else {
            0.0
        };
        let sy0 = sy_f.floor() as usize;
        let sy1 = (sy0 + 1).min(crop_h - 1);
        let wy = sy_f - sy0 as f32;

        for dx in 0..proportional_w {
            let sx_f = if proportional_w > 1 && crop_w > 1 {
                ((dx as f32 + 0.5) * (crop_w as f32 / proportional_w as f32) - 0.5)
                    .clamp(0.0, (crop_w - 1) as f32)
            } else {
                0.0
            };
            let sx0 = sx_f.floor() as usize;
            let sx1 = (sx0 + 1).min(crop_w - 1);
            let wx = sx_f - sx0 as f32;

            let p00 = sample_rgb_over_bg(rgba, img_w, x0 + sx0, y0 + sy0, bg);
            let p10 = sample_rgb_over_bg(rgba, img_w, x0 + sx1, y0 + sy0, bg);
            let p01 = sample_rgb_over_bg(rgba, img_w, x0 + sx0, y0 + sy1, bg);
            let p11 = sample_rgb_over_bg(rgba, img_w, x0 + sx1, y0 + sy1, bg);

            let dst_idx = dy * target_w + dx;
            for ch in 0..3 {
                let top = p00[ch] * (1.0 - wx) + p10[ch] * wx;
                let bot = p01[ch] * (1.0 - wx) + p11[ch] * wx;
                let val = top * (1.0 - wy) + bot * wy;
                tensor[ch * plane + dst_idx] = ((val / 255.0) - 0.5) / 0.5;
            }
        }
    }

    TensorValue::F32(tensor, vec![1, 3, target_h, target_w])
}
