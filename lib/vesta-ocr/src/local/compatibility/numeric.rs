use super::*;
fn matmul_2d(a: &[f32], b: &[f32], out: &mut [f32], m: usize, k: usize, n: usize) -> Result<()> {
    anyhow::ensure!(a.len() >= m * k && b.len() >= k * n && out.len() >= m * n);
    out[..m * n].fill(0.0);
    for i in 0..m {
        let out_row = &mut out[i * n..(i + 1) * n];
        let a_row = &a[i * k..(i + 1) * k];
        for (p, &a_val) in a_row.iter().enumerate() {
            if a_val == 0.0 {
                continue;
            }
            let b_row = &b[p * n..(p + 1) * n];
            for (dst, &b_val) in out_row.iter_mut().zip(b_row.iter()) {
                *dst += a_val * b_val;
            }
        }
    }
    Ok(())
}

fn resolve_spatial_pads(
    h_in: usize,
    w_in: usize,
    eff_kh: usize,
    eff_kw: usize,
    strides: [usize; 2],
    node: &ParsedNode,
) -> Result<[usize; 4]> {
    if let Some(auto_pad) = node.attr_s("auto_pad") {
        match auto_pad {
            "VALID" => return Ok([0, 0, 0, 0]),
            "SAME_UPPER" | "SAME_LOWER" => {
                let out_h = h_in.div_ceil(strides[0]);
                let out_w = w_in.div_ceil(strides[1]);
                let pad_h = ((out_h.saturating_sub(1)) * strides[0] + eff_kh).saturating_sub(h_in);
                let pad_w = ((out_w.saturating_sub(1)) * strides[1] + eff_kw).saturating_sub(w_in);
                let (pt, pb) = if auto_pad == "SAME_UPPER" {
                    (pad_h / 2, pad_h - pad_h / 2)
                } else {
                    (pad_h - pad_h / 2, pad_h / 2)
                };
                let (pl, pr) = if auto_pad == "SAME_UPPER" {
                    (pad_w / 2, pad_w - pad_w / 2)
                } else {
                    (pad_w - pad_w / 2, pad_w / 2)
                };
                return Ok([pt, pl, pb, pr]);
            }
            "NOTSET" | "" => {}
            other => bail!("Unsupported auto_pad '{other}'"),
        }
    }

    let raw = node.attr_ints("pads").unwrap_or(&[]);
    if raw.is_empty() {
        return Ok([0, 0, 0, 0]);
    }
    anyhow::ensure!(raw.len() == 4, "Expected 4 pad values, got {}", raw.len());
    Ok([
        usize::try_from(raw[0]).context("Negative pad_top")?,
        usize::try_from(raw[1]).context("Negative pad_left")?,
        usize::try_from(raw[2]).context("Negative pad_bottom")?,
        usize::try_from(raw[3]).context("Negative pad_right")?,
    ])
}

fn read_pair_attr(node: &ParsedNode, name: &str, default: [usize; 2]) -> Result<[usize; 2]> {
    let Some(vals) = node.attr_ints(name) else {
        return Ok(default);
    };
    anyhow::ensure!(
        vals.len() == 2,
        "Expected 2 integers for attribute '{name}', got {}",
        vals.len()
    );
    Ok([
        usize::try_from(vals[0]).with_context(|| format!("Negative value in '{name}'"))?,
        usize::try_from(vals[1]).with_context(|| format!("Negative value in '{name}'"))?,
    ])
}

pub(super) fn eval_conv(
    x_val: &TensorValue,
    w_val: &TensorValue,
    bias_val: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    let (w, ws) = w_val.as_f32()?;
    anyhow::ensure!(
        xs.len() == 4 && ws.len() == 4,
        "Conv expects 4D NCHW input and OIHW weight, got {xs:?} and {ws:?}"
    );
    let (n, c_in, h_in, w_in) = (xs[0], xs[1], xs[2], xs[3]);
    let (c_out, c_in_g, kh, kw) = (ws[0], ws[1], ws[2], ws[3]);
    anyhow::ensure!(
        c_in > 0 && c_out > 0 && kh > 0 && kw > 0,
        "Conv dimensions must be > 0, got X={xs:?}, W={ws:?}"
    );
    let group = usize::try_from(node.attr_i("group").unwrap_or(1)).context("Invalid Conv group")?;
    anyhow::ensure!(group >= 1, "Conv group must be >= 1");
    anyhow::ensure!(
        c_in == c_in_g * group && c_out.is_multiple_of(group),
        "Conv channel/group mismatch: c_in={c_in}, c_in_g={c_in_g}, c_out={c_out}, group={group}"
    );

    let strides = read_pair_attr(node, "strides", [1, 1])?;
    let dilations = read_pair_attr(node, "dilations", [1, 1])?;
    anyhow::ensure!(
        strides[0] > 0 && strides[1] > 0 && dilations[0] > 0 && dilations[1] > 0,
        "Conv strides and dilations must be > 0"
    );
    let eff_kh = (kh - 1) * dilations[0] + 1;
    let eff_kw = (kw - 1) * dilations[1] + 1;
    let pads = resolve_spatial_pads(h_in, w_in, eff_kh, eff_kw, strides, node)?;
    let h_pad = h_in + pads[0] + pads[2];
    let w_pad = w_in + pads[1] + pads[3];
    anyhow::ensure!(
        h_pad >= eff_kh && w_pad >= eff_kw,
        "Conv kernel ({eff_kh}x{eff_kw}) exceeds padded input ({h_pad}x{w_pad})"
    );
    let out_h = (h_pad - eff_kh) / strides[0] + 1;
    let out_w = (w_pad - eff_kw) / strides[1] + 1;
    let out_hw = out_h
        .checked_mul(out_w)
        .context("Conv output spatial size overflow")?;
    let in_hw = h_in * w_in;
    let c_out_g = c_out / group;

    let out_numel = checked_tensor_numel(&[n, c_out, out_hw], "Conv")?;
    let mut out = vec![0.0f32; out_numel];

    // Fast path 1: depthwise separable conv (group == c_in == c_out)
    if group == c_in && c_out == c_in && c_in_g == 1 {
        for batch in 0..n {
            for c in 0..c_out {
                let x_ch = &x[(batch * c_in + c) * in_hw..(batch * c_in + c + 1) * in_hw];
                let w_ch = &w[c * kh * kw..(c + 1) * kh * kw];
                let out_ch =
                    &mut out[(batch * c_out + c) * out_hw..(batch * c_out + c + 1) * out_hw];
                for ky in 0..kh {
                    for kx in 0..kw {
                        let weight = w_ch[ky * kw + kx];
                        if weight == 0.0 {
                            continue;
                        }
                        for oy in 0..out_h {
                            let iy_signed =
                                (oy * strides[0] + ky * dilations[0]) as isize - pads[0] as isize;
                            if iy_signed < 0 || iy_signed >= h_in as isize {
                                continue;
                            }
                            let iy = iy_signed as usize;
                            let x_row = &x_ch[iy * w_in..(iy + 1) * w_in];
                            let o_row = &mut out_ch[oy * out_w..(oy + 1) * out_w];
                            for (ox, dst) in o_row.iter_mut().enumerate() {
                                let ix_signed = (ox * strides[1] + kx * dilations[1]) as isize
                                    - pads[1] as isize;
                                if ix_signed >= 0 && ix_signed < w_in as isize {
                                    *dst += weight * x_row[ix_signed as usize];
                                }
                            }
                        }
                    }
                }
            }
        }
    } else if kh == 1 && kw == 1 && pads == [0, 0, 0, 0] && strides == [1, 1] && group == 1 {
        // Fast path 2: 1x1 pointwise convolution directly via matmul
        for batch in 0..n {
            let x_b = &x[batch * c_in * in_hw..(batch + 1) * c_in * in_hw];
            let out_b = &mut out[batch * c_out * out_hw..(batch + 1) * c_out * out_hw];
            matmul_2d(w, x_b, out_b, c_out, c_in, out_hw)?;
        }
    } else {
        // General im2col + matmul per batch & group
        let col_k = c_in_g
            .checked_mul(kh)
            .and_then(|v| v.checked_mul(kw))
            .context("Conv im2col kernel size overflow")?;
        let col_numel = checked_tensor_numel(&[col_k, out_hw], "Conv im2col")?;
        let mut col = vec![0.0f32; col_numel];
        for batch in 0..n {
            for g in 0..group {
                let x_g_base = (batch * c_in + g * c_in_g) * in_hw;
                for ic in 0..c_in_g {
                    let x_ch = &x[x_g_base + ic * in_hw..x_g_base + (ic + 1) * in_hw];
                    for ky in 0..kh {
                        for kx in 0..kw {
                            let row_idx = (ic * kh + ky) * kw + kx;
                            let col_row = &mut col[row_idx * out_hw..(row_idx + 1) * out_hw];
                            for oy in 0..out_h {
                                let iy_signed = (oy * strides[0] + ky * dilations[0]) as isize
                                    - pads[0] as isize;
                                let dst_row = &mut col_row[oy * out_w..(oy + 1) * out_w];
                                if iy_signed < 0 || iy_signed >= h_in as isize {
                                    dst_row.fill(0.0);
                                    continue;
                                }
                                let x_row = &x_ch
                                    [(iy_signed as usize) * w_in..(iy_signed as usize + 1) * w_in];
                                for (ox, dst) in dst_row.iter_mut().enumerate() {
                                    let ix_signed = (ox * strides[1] + kx * dilations[1]) as isize
                                        - pads[1] as isize;
                                    *dst = if ix_signed >= 0 && ix_signed < w_in as isize {
                                        x_row[ix_signed as usize]
                                    } else {
                                        0.0
                                    };
                                }
                            }
                        }
                    }
                }
                let w_g = &w[g * c_out_g * col_k..(g + 1) * c_out_g * col_k];
                let out_g_base = (batch * c_out + g * c_out_g) * out_hw;
                let out_g = &mut out[out_g_base..out_g_base + c_out_g * out_hw];
                matmul_2d(w_g, &col, out_g, c_out_g, col_k, out_hw)?;
            }
        }
    }

    if let Some(bias_t) = bias_val {
        let (bias, _) = bias_t.as_f32()?;
        anyhow::ensure!(
            bias.len() == c_out,
            "Conv bias length {} != c_out {c_out}",
            bias.len()
        );
        for batch in 0..n {
            for (c, &b_val) in bias.iter().enumerate() {
                let start = (batch * c_out + c) * out_hw;
                for dst in &mut out[start..start + out_hw] {
                    *dst += b_val;
                }
            }
        }
    }

    Ok(TensorValue::F32(out, vec![n, c_out, out_h, out_w]))
}

pub(super) fn eval_batch_norm(
    x_val: &TensorValue,
    scale_val: &TensorValue,
    bias_val: &TensorValue,
    mean_val: &TensorValue,
    var_val: &TensorValue,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    let (scale, _) = scale_val.as_f32()?;
    let (bias, _) = bias_val.as_f32()?;
    let (mean, _) = mean_val.as_f32()?;
    let (var, _) = var_val.as_f32()?;
    let eps = node.attr_f("epsilon").unwrap_or(1e-5);
    anyhow::ensure!(
        !xs.is_empty(),
        "BatchNormalization does not accept 0D scalar"
    );

    let (outer, channels, inner) = match xs.len() {
        1 => (1usize, xs[0], 1usize),
        _ => (xs[0], xs[1], xs[2..].iter().product()),
    };
    anyhow::ensure!(
        scale.len() == channels
            && bias.len() == channels
            && mean.len() == channels
            && var.len() == channels,
        "BatchNormalization channel count {channels} mismatch"
    );

    let mut inv_std = Vec::with_capacity(channels);
    let mut shift = Vec::with_capacity(channels);
    for c in 0..channels {
        let s = scale[c] / (var[c] + eps).sqrt();
        inv_std.push(s);
        shift.push(bias[c] - mean[c] * s);
    }

    let mut out = vec![0.0f32; x.len()];
    for o in 0..outer {
        for c in 0..channels {
            let s = inv_std[c];
            let sh = shift[c];
            let base = (o * channels + c) * inner;
            for (dst, &src) in out[base..base + inner]
                .iter_mut()
                .zip(&x[base..base + inner])
            {
                *dst = src * s + sh;
            }
        }
    }

    Ok(TensorValue::F32(out, xs.to_vec()))
}

#[derive(Clone, Copy)]
pub(super) enum PoolKind {
    Average,
    Max,
}

pub(super) fn eval_pool2d(
    x_val: &TensorValue,
    node: &ParsedNode,
    kind: PoolKind,
) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    anyhow::ensure!(xs.len() == 4, "Pool2d expects 4D NCHW input, got {xs:?}");
    let (n, c, h_in, w_in) = (xs[0], xs[1], xs[2], xs[3]);

    let kernel = read_pair_attr(node, "kernel_shape", [1, 1])?;
    let strides = read_pair_attr(node, "strides", [1, 1])?;
    let dilations = read_pair_attr(node, "dilations", [1, 1])?;
    anyhow::ensure!(
        kernel[0] > 0
            && kernel[1] > 0
            && strides[0] > 0
            && strides[1] > 0
            && dilations[0] > 0
            && dilations[1] > 0,
        "Pool2d kernel, strides, and dilations must be > 0"
    );
    let eff_kh = (kernel[0] - 1) * dilations[0] + 1;
    let eff_kw = (kernel[1] - 1) * dilations[1] + 1;
    let pads = resolve_spatial_pads(h_in, w_in, eff_kh, eff_kw, strides, node)?;
    let ceil_mode = node.attr_i("ceil_mode").unwrap_or(0) != 0;
    let count_include_pad = node.attr_i("count_include_pad").unwrap_or(0) != 0;

    let h_pad = h_in + pads[0] + pads[2];
    let w_pad = w_in + pads[1] + pads[3];
    anyhow::ensure!(h_pad >= eff_kh && w_pad >= eff_kw);

    let out_h = if ceil_mode {
        (h_pad - eff_kh).div_ceil(strides[0]) + 1
    } else {
        (h_pad - eff_kh) / strides[0] + 1
    };
    let out_w = if ceil_mode {
        (w_pad - eff_kw).div_ceil(strides[1]) + 1
    } else {
        (w_pad - eff_kw) / strides[1] + 1
    };

    let in_hw = h_in * w_in;
    let out_hw = out_h * out_w;
    let mut out = vec![0.0f32; n * c * out_hw];

    for batch in 0..n {
        for ch in 0..c {
            let x_ch = &x[(batch * c + ch) * in_hw..(batch * c + ch + 1) * in_hw];
            let o_ch = &mut out[(batch * c + ch) * out_hw..(batch * c + ch + 1) * out_hw];
            for oy in 0..out_h {
                for ox in 0..out_w {
                    match kind {
                        PoolKind::Average => {
                            let mut sum = 0.0f32;
                            let mut count = 0usize;
                            for ky in 0..kernel[0] {
                                let iy = (oy * strides[0] + ky * dilations[0]) as isize
                                    - pads[0] as isize;
                                if iy < 0 || iy >= h_in as isize {
                                    continue;
                                }
                                let row = &x_ch[(iy as usize) * w_in..(iy as usize + 1) * w_in];
                                for kx in 0..kernel[1] {
                                    let ix = (ox * strides[1] + kx * dilations[1]) as isize
                                        - pads[1] as isize;
                                    if ix >= 0 && ix < w_in as isize {
                                        sum += row[ix as usize];
                                        count += 1;
                                    }
                                }
                            }
                            let denom = if count_include_pad {
                                kernel[0] * kernel[1]
                            } else {
                                count.max(1)
                            };
                            o_ch[oy * out_w + ox] = sum / denom as f32;
                        }
                        PoolKind::Max => {
                            let mut best = f32::NEG_INFINITY;
                            for ky in 0..kernel[0] {
                                let iy = (oy * strides[0] + ky * dilations[0]) as isize
                                    - pads[0] as isize;
                                if iy < 0 || iy >= h_in as isize {
                                    continue;
                                }
                                let row = &x_ch[(iy as usize) * w_in..(iy as usize + 1) * w_in];
                                for kx in 0..kernel[1] {
                                    let ix = (ox * strides[1] + kx * dilations[1]) as isize
                                        - pads[1] as isize;
                                    if ix >= 0 && ix < w_in as isize {
                                        best = best.max(row[ix as usize]);
                                    }
                                }
                            }
                            o_ch[oy * out_w + ox] = best;
                        }
                    }
                }
            }
        }
    }

    Ok(TensorValue::F32(out, vec![n, c, out_h, out_w]))
}

pub(super) fn eval_global_average_pool(x_val: &TensorValue) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    anyhow::ensure!(
        xs.len() >= 2,
        "GlobalAveragePool expects rank >= 2, got {xs:?}"
    );
    let n = xs[0];
    let c = xs[1];
    let spatial: usize = xs[2..].iter().product();
    anyhow::ensure!(spatial > 0, "GlobalAveragePool empty spatial dimensions");

    let mut out = Vec::with_capacity(n * c);
    for chunk in x.chunks_exact(spatial) {
        let sum: f32 = chunk.iter().sum();
        out.push(sum / spatial as f32);
    }
    let mut out_shape = vec![n, c];
    out_shape.resize(xs.len(), 1);
    Ok(TensorValue::F32(out, out_shape))
}

pub(super) fn eval_matmul(a_val: &TensorValue, b_val: &TensorValue) -> Result<TensorValue> {
    let (a, ashape) = a_val.as_f32()?;
    let (b, bshape) = b_val.as_f32()?;

    match (ashape.len(), bshape.len()) {
        (0, _) | (_, 0) => bail!("MatMul does not accept scalar tensors"),
        (1, 1) => {
            anyhow::ensure!(
                ashape[0] == bshape[0],
                "1D MatMul length mismatch: {} vs {}",
                ashape[0],
                bshape[0]
            );
            let dot: f32 = a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum();
            Ok(TensorValue::F32(vec![dot], Vec::new()))
        }
        (1, 2) => {
            let (k, n) = (bshape[0], bshape[1]);
            anyhow::ensure!(
                ashape[0] == k,
                "MatMul shape mismatch: {ashape:?} x {bshape:?}"
            );
            let mut out = vec![0.0f32; n];
            matmul_2d(a, b, &mut out, 1, k, n)?;
            Ok(TensorValue::F32(out, vec![n]))
        }
        (2, 1) => {
            let (m, k) = (ashape[0], ashape[1]);
            anyhow::ensure!(
                bshape[0] == k,
                "MatMul shape mismatch: {ashape:?} x {bshape:?}"
            );
            let mut out = vec![0.0f32; m];
            matmul_2d(a, b, &mut out, m, k, 1)?;
            Ok(TensorValue::F32(out, vec![m]))
        }
        _ => {
            // If one side is 1D and the other is >= 3D, promote via prepend/append 1 and squeeze.
            let prepended = ashape.len() == 1;
            let appended = bshape.len() == 1;
            let a_eff: Vec<usize> = if prepended {
                vec![1, ashape[0]]
            } else {
                ashape.to_vec()
            };
            let b_eff: Vec<usize> = if appended {
                vec![bshape[0], 1]
            } else {
                bshape.to_vec()
            };

            let m = a_eff[a_eff.len() - 2];
            let k_a = a_eff[a_eff.len() - 1];
            let k_b = b_eff[b_eff.len() - 2];
            let n = b_eff[b_eff.len() - 1];
            anyhow::ensure!(
                k_a == k_b,
                "MatMul inner dim mismatch: {ashape:?} x {bshape:?}"
            );

            let a_batch = &a_eff[..a_eff.len() - 2];
            let b_batch = &b_eff[..b_eff.len() - 2];
            let (out_batch, a_bcast, b_bcast) = broadcast_shapes(a_batch, b_batch)?;
            let batch_numel = checked_tensor_numel(&out_batch, "MatMul batch")?;
            let a_mat = m
                .checked_mul(k_a)
                .context("MatMul LHS matrix size overflow")?;
            let b_mat = k_a
                .checked_mul(n)
                .context("MatMul RHS matrix size overflow")?;
            let o_mat = m
                .checked_mul(n)
                .context("MatMul output matrix size overflow")?;
            let out_numel = checked_tensor_numel(&[batch_numel, o_mat], "MatMul")?;

            let mut out = vec![0.0f32; out_numel];
            let rank = out_batch.len();
            let mut coords = vec![0usize; rank];
            let mut a_b_idx = 0usize;
            let mut b_b_idx = 0usize;

            for batch_i in 0..batch_numel {
                let a_slice = &a[a_b_idx * a_mat..(a_b_idx + 1) * a_mat];
                let b_slice = &b[b_b_idx * b_mat..(b_b_idx + 1) * b_mat];
                let o_slice = &mut out[batch_i * o_mat..(batch_i + 1) * o_mat];
                matmul_2d(a_slice, b_slice, o_slice, m, k_a, n)?;

                for axis in (0..rank).rev() {
                    coords[axis] += 1;
                    a_b_idx += a_bcast[axis];
                    b_b_idx += b_bcast[axis];
                    if coords[axis] < out_batch[axis] {
                        break;
                    }
                    a_b_idx -= coords[axis] * a_bcast[axis];
                    b_b_idx -= coords[axis] * b_bcast[axis];
                    coords[axis] = 0;
                }
            }

            let mut out_shape = out_batch;
            if !prepended {
                out_shape.push(m);
            }
            if !appended {
                out_shape.push(n);
            }
            Ok(TensorValue::F32(out, out_shape))
        }
    }
}

fn transpose_2d(data: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; rows * cols];
    for r in 0..rows {
        for c in 0..cols {
            out[c * rows + r] = data[r * cols + c];
        }
    }
    out
}

pub(super) fn eval_gemm(
    a_val: &TensorValue,
    b_val: &TensorValue,
    c_val: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let (a_raw, ashape) = a_val.as_f32()?;
    let (b_raw, bshape) = b_val.as_f32()?;
    anyhow::ensure!(
        ashape.len() == 2 && bshape.len() == 2,
        "Gemm requires 2D A and B, got {ashape:?} and {bshape:?}"
    );
    let trans_a = node.attr_i("transA").unwrap_or(0) != 0;
    let trans_b = node.attr_i("transB").unwrap_or(0) != 0;
    let alpha = node.attr_f("alpha").unwrap_or(1.0);
    let beta = node.attr_f("beta").unwrap_or(1.0);

    let (m, k_a, a_buf): (usize, usize, Cow<'_, [f32]>) = if trans_a {
        (
            ashape[1],
            ashape[0],
            Cow::Owned(transpose_2d(a_raw, ashape[0], ashape[1])),
        )
    } else {
        (ashape[0], ashape[1], Cow::Borrowed(a_raw))
    };
    let (k_b, n, b_buf): (usize, usize, Cow<'_, [f32]>) = if trans_b {
        (
            bshape[1],
            bshape[0],
            Cow::Owned(transpose_2d(b_raw, bshape[0], bshape[1])),
        )
    } else {
        (bshape[0], bshape[1], Cow::Borrowed(b_raw))
    };
    anyhow::ensure!(k_a == k_b, "Gemm inner dimension mismatch: {k_a} vs {k_b}");

    let out_numel = checked_tensor_numel(&[m, n], "Gemm")?;
    let mut out = vec![0.0f32; out_numel];
    matmul_2d(&a_buf, &b_buf, &mut out, m, k_a, n)?;
    if (alpha - 1.0).abs() > f32::EPSILON {
        for val in &mut out {
            *val *= alpha;
        }
    }

    if let Some(c_t) = c_val {
        let (c_data, c_shape) = c_t.as_f32()?;
        let beta_is_one = (beta - 1.0).abs() <= f32::EPSILON;
        if c_shape == [m, n] {
            if beta_is_one {
                for (o, &c) in out.iter_mut().zip(c_data.iter()) {
                    *o += c;
                }
            } else {
                for (o, &c) in out.iter_mut().zip(c_data.iter()) {
                    *o += c * beta;
                }
            }
            return Ok(TensorValue::F32(out, vec![m, n]));
        }
        if c_shape == [n] || c_shape == [1, n] {
            if beta_is_one {
                for row in out.chunks_exact_mut(n) {
                    for (o, &c) in row.iter_mut().zip(c_data.iter()) {
                        *o += c;
                    }
                }
            } else {
                for row in out.chunks_exact_mut(n) {
                    for (o, &c) in row.iter_mut().zip(c_data.iter()) {
                        *o += c * beta;
                    }
                }
            }
            return Ok(TensorValue::F32(out, vec![m, n]));
        }
        if c_data.len() == 1 && (c_shape.is_empty() || c_shape == [1] || c_shape == [1, 1]) {
            let c_scaled = if beta_is_one {
                c_data[0]
            } else {
                c_data[0] * beta
            };
            for o in &mut out {
                *o += c_scaled;
            }
            return Ok(TensorValue::F32(out, vec![m, n]));
        }
        let scaled_c: Cow<'_, [f32]> = if beta_is_one {
            Cow::Borrowed(c_data)
        } else {
            Cow::Owned(c_data.iter().map(|&v| v * beta).collect())
        };
        return eval_binary_f32(&out, &[m, n], &scaled_c, c_shape, BinaryOp::Add);
    }

    Ok(TensorValue::F32(out, vec![m, n]))
}

pub(super) fn eval_softmax(x_val: &TensorValue, node: &ParsedNode) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    anyhow::ensure!(!xs.is_empty(), "Softmax does not support 0D scalar");
    let axis = normalize_axis(node.attr_i("axis").unwrap_or(-1), xs.len())?;
    let outer: usize = xs[..axis].iter().product();
    let axis_dim = xs[axis];
    let inner: usize = xs[axis + 1..].iter().product();
    anyhow::ensure!(axis_dim > 0, "Softmax axis dimension is 0");

    let mut out = vec![0.0f32; x.len()];
    if inner == 1 {
        for (src, dst) in x.chunks_exact(axis_dim).zip(out.chunks_exact_mut(axis_dim)) {
            let max_val = src.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let mut sum = 0.0f32;
            for (d, &s) in dst.iter_mut().zip(src.iter()) {
                let e = (s - max_val).exp();
                *d = e;
                sum += e;
            }
            let inv = 1.0 / sum;
            for d in dst {
                *d *= inv;
            }
        }
    } else {
        for o in 0..outer {
            for i in 0..inner {
                let mut max_val = f32::NEG_INFINITY;
                for a in 0..axis_dim {
                    let idx = (o * axis_dim + a) * inner + i;
                    max_val = max_val.max(x[idx]);
                }
                let mut sum = 0.0f32;
                for a in 0..axis_dim {
                    let idx = (o * axis_dim + a) * inner + i;
                    let e = (x[idx] - max_val).exp();
                    out[idx] = e;
                    sum += e;
                }
                let inv = 1.0 / sum;
                for a in 0..axis_dim {
                    let idx = (o * axis_dim + a) * inner + i;
                    out[idx] *= inv;
                }
            }
        }
    }

    Ok(TensorValue::F32(out, xs.to_vec()))
}

pub(super) fn eval_reduce_mean(
    x_val: &TensorValue,
    axes_input: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    let rank = xs.len();
    let keepdims = node.attr_i("keepdims").unwrap_or(1) != 0;
    let noop_empty = node.attr_i("noop_with_empty_axes").unwrap_or(0) != 0;

    let raw_axes: Vec<i64> = if let Some(ax_t) = axes_input {
        let (vals, _) = ax_t.as_i64()?;
        vals.to_vec()
    } else if let Some(vals) = node.attr_ints("axes") {
        vals.to_vec()
    } else {
        Vec::new()
    };

    if raw_axes.is_empty() && noop_empty {
        return Ok(x_val.clone());
    }

    let mut reduce_mask = vec![false; rank];
    if raw_axes.is_empty() {
        reduce_mask.fill(true);
    } else {
        for ax in raw_axes {
            let norm = normalize_axis(ax, rank)?;
            reduce_mask[norm] = true;
        }
    }

    let mut out_shape = Vec::new();
    let mut reduce_shape = Vec::new();
    let mut reduce_count: usize = 1;
    for (axis, &dim) in xs.iter().enumerate() {
        if reduce_mask[axis] {
            reduce_count *= dim;
            reduce_shape.push(1);
            if keepdims {
                out_shape.push(1);
            }
        } else {
            reduce_shape.push(dim);
            out_shape.push(dim);
        }
    }
    anyhow::ensure!(reduce_count > 0, "ReduceMean over zero-sized axis");

    let out_numel: usize = out_shape.iter().product();
    let out_strides = compute_strides(&reduce_shape);
    let mut accum = vec![0.0f64; out_numel];
    let mut coords = vec![0usize; rank];

    for &val in x {
        let mut out_idx = 0usize;
        for axis in 0..rank {
            if !reduce_mask[axis] {
                out_idx += coords[axis] * out_strides[axis];
            }
        }
        accum[out_idx] += f64::from(val);

        for axis in (0..rank).rev() {
            coords[axis] += 1;
            if coords[axis] < xs[axis] {
                break;
            }
            coords[axis] = 0;
        }
    }

    let denom = reduce_count as f64;
    let out: Vec<f32> = accum.into_iter().map(|s| (s / denom) as f32).collect();
    Ok(TensorValue::F32(out, out_shape))
}

pub(super) fn eval_layer_norm(
    x_val: &TensorValue,
    scale_val: &TensorValue,
    bias_val: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let (x, xs) = x_val.as_f32()?;
    let (scale, _) = scale_val.as_f32()?;
    let bias = match bias_val {
        Some(b) => Some(b.as_f32()?.0),
        None => None,
    };
    let axis = normalize_axis(node.attr_i("axis").unwrap_or(-1), xs.len())?;
    let eps = node.attr_f("epsilon").unwrap_or(1e-5);
    let norm_size: usize = xs[axis..].iter().product();
    anyhow::ensure!(
        norm_size > 0 && scale.len() == norm_size,
        "LayerNormalization scale mismatch"
    );
    if let Some(b) = bias {
        anyhow::ensure!(b.len() == norm_size, "LayerNormalization bias mismatch");
    }

    let mut out = vec![0.0f32; x.len()];
    for (src, dst) in x
        .chunks_exact(norm_size)
        .zip(out.chunks_exact_mut(norm_size))
    {
        let mean = src.iter().map(|&v| f64::from(v)).sum::<f64>() / norm_size as f64;
        let var = src
            .iter()
            .map(|&v| {
                let d = f64::from(v) - mean;
                d * d
            })
            .sum::<f64>()
            / norm_size as f64;
        let inv_std = 1.0 / (var + f64::from(eps)).sqrt();
        for (i, d) in dst.iter_mut().enumerate() {
            let norm = ((f64::from(src[i]) - mean) * inv_std) as f32;
            let b_val = bias.map_or(0.0, |b| b[i]);
            *d = norm * scale[i] + b_val;
        }
    }

    Ok(TensorValue::F32(out, xs.to_vec()))
}
