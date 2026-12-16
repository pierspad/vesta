use super::*;
pub(super) fn eval_transpose(x_val: &TensorValue, node: &ParsedNode) -> Result<TensorValue> {
    let xs = x_val.shape();
    let rank = xs.len();
    let perm: Vec<usize> = match node.attr_ints("perm") {
        Some(p) => {
            anyhow::ensure!(
                p.len() == rank,
                "Transpose perm len {} != rank {rank}",
                p.len()
            );
            let mut seen = vec![false; rank];
            let mut out = Vec::with_capacity(rank);
            for &ax in p {
                let u = usize::try_from(ax).context("Negative Transpose perm")?;
                anyhow::ensure!(u < rank && !seen[u], "Invalid Transpose perm {p:?}");
                seen[u] = true;
                out.push(u);
            }
            out
        }
        None => (0..rank).rev().collect(),
    };

    let out_shape: Vec<usize> = perm.iter().map(|&p| xs[p]).collect();
    let in_strides = compute_strides(xs);
    let mut perm_in_strides = vec![0usize; rank];
    for (out_ax, &in_ax) in perm.iter().enumerate() {
        perm_in_strides[out_ax] = in_strides[in_ax];
    }

    let total = x_val.len();
    let mut coords = vec![0usize; rank];
    let mut in_off = 0usize;

    match x_val {
        TensorValue::F32(src, _) => {
            let mut dst = Vec::with_capacity(total);
            for _ in 0..total {
                dst.push(*src.get(in_off).context("Transpose index out of bounds")?);
                for axis in (0..rank).rev() {
                    coords[axis] += 1;
                    in_off += perm_in_strides[axis];
                    if coords[axis] < out_shape[axis] {
                        break;
                    }
                    in_off -= coords[axis] * perm_in_strides[axis];
                    coords[axis] = 0;
                }
            }
            Ok(TensorValue::F32(dst, out_shape))
        }
        TensorValue::I64(src, _) => {
            let mut dst = Vec::with_capacity(total);
            for _ in 0..total {
                dst.push(*src.get(in_off).context("Transpose index out of bounds")?);
                for axis in (0..rank).rev() {
                    coords[axis] += 1;
                    in_off += perm_in_strides[axis];
                    if coords[axis] < out_shape[axis] {
                        break;
                    }
                    in_off -= coords[axis] * perm_in_strides[axis];
                    coords[axis] = 0;
                }
            }
            Ok(TensorValue::I64(dst, out_shape))
        }
    }
}

pub(super) fn eval_reshape(
    data: &TensorValue,
    shape_val: &TensorValue,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let (raw_shape, _) = shape_val.as_i64()?;
    let allowzero = node.attr_i("allowzero").unwrap_or(0) != 0;
    let in_shape = data.shape();
    let total = data.len();

    let mut out_dims: Vec<Option<usize>> = Vec::with_capacity(raw_shape.len());
    let mut infer_idx: Option<usize> = None;
    let mut known_prod: usize = 1;

    for (idx, &d) in raw_shape.iter().enumerate() {
        if d == -1 {
            anyhow::ensure!(infer_idx.is_none(), "Reshape allows at most one -1 dim");
            infer_idx = Some(idx);
            out_dims.push(None);
        } else {
            let dim = if d == 0 && !allowzero {
                *in_shape
                    .get(idx)
                    .with_context(|| format!("Reshape 0 dim at index {idx} exceeds rank"))?
            } else {
                usize::try_from(d).with_context(|| format!("Invalid Reshape dim {d}"))?
            };
            known_prod = known_prod
                .checked_mul(dim)
                .context("Reshape dimension overflow")?;
            out_dims.push(Some(dim));
        }
    }

    let final_shape: Vec<usize> = if let Some(neg_idx) = infer_idx {
        anyhow::ensure!(
            known_prod > 0 && total.is_multiple_of(known_prod),
            "Cannot reshape {total} elements into {raw_shape:?}"
        );
        let inferred = total / known_prod;
        out_dims[neg_idx] = Some(inferred);
        out_dims.into_iter().flatten().collect()
    } else {
        anyhow::ensure!(
            known_prod == total,
            "Reshape element count mismatch: {known_prod} != {total}"
        );
        out_dims.into_iter().flatten().collect()
    };

    Ok(data.with_shape(final_shape))
}

pub(super) fn eval_squeeze(
    data: &TensorValue,
    axes_input: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let in_shape = data.shape();
    let rank = in_shape.len();
    let raw_axes: Option<Vec<i64>> = if let Some(ax_t) = axes_input {
        Some(ax_t.as_i64()?.0.to_vec())
    } else {
        node.attr_ints("axes").map(<[i64]>::to_vec)
    };

    let out_shape: Vec<usize> = if let Some(axes) = raw_axes {
        let mut drop = vec![false; rank];
        for ax in axes {
            let norm = normalize_axis(ax, rank)?;
            anyhow::ensure!(
                in_shape[norm] == 1,
                "Cannot squeeze axis {norm} of size {}",
                in_shape[norm]
            );
            drop[norm] = true;
        }
        in_shape
            .iter()
            .enumerate()
            .filter_map(|(i, &d)| (!drop[i]).then_some(d))
            .collect()
    } else {
        in_shape.iter().copied().filter(|&d| d != 1).collect()
    };

    Ok(data.with_shape(out_shape))
}

pub(super) fn eval_unsqueeze(
    data: &TensorValue,
    axes_input: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let raw_axes: Vec<i64> = if let Some(ax_t) = axes_input {
        ax_t.as_i64()?.0.to_vec()
    } else if let Some(vals) = node.attr_ints("axes") {
        vals.to_vec()
    } else {
        bail!("Unsqueeze requires axes input or attribute");
    };

    let in_shape = data.shape();
    let out_rank = in_shape.len() + raw_axes.len();
    let mut insert_at = vec![false; out_rank];
    for ax in raw_axes {
        let norm = normalize_axis(ax, out_rank)?;
        anyhow::ensure!(!insert_at[norm], "Duplicate Unsqueeze axis {norm}");
        insert_at[norm] = true;
    }

    let mut out_shape = Vec::with_capacity(out_rank);
    let mut in_iter = in_shape.iter().copied();
    for is_new in insert_at {
        if is_new {
            out_shape.push(1);
        } else if let Some(d) = in_iter.next() {
            out_shape.push(d);
        }
    }

    Ok(data.with_shape(out_shape))
}

pub(super) fn eval_slice(
    data: &TensorValue,
    starts_t: Option<&TensorValue>,
    ends_t: Option<&TensorValue>,
    axes_t: Option<&TensorValue>,
    steps_t: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let in_shape = data.shape();
    let rank = in_shape.len();

    let starts: Vec<i64> = if let Some(t) = starts_t {
        t.as_i64()?.0.to_vec()
    } else if let Some(a) = node.attr_ints("starts") {
        a.to_vec()
    } else {
        bail!("Slice requires starts");
    };
    let ends: Vec<i64> = if let Some(t) = ends_t {
        t.as_i64()?.0.to_vec()
    } else if let Some(a) = node.attr_ints("ends") {
        a.to_vec()
    } else {
        bail!("Slice requires ends");
    };
    anyhow::ensure!(
        starts.len() == ends.len(),
        "Slice starts/ends length mismatch"
    );

    let axes: Vec<i64> = if let Some(t) = axes_t {
        t.as_i64()?.0.to_vec()
    } else if let Some(a) = node.attr_ints("axes") {
        a.to_vec()
    } else {
        (0..starts.len() as i64).collect()
    };
    let steps: Vec<i64> = if let Some(t) = steps_t {
        t.as_i64()?.0.to_vec()
    } else {
        vec![1i64; starts.len()]
    };
    anyhow::ensure!(
        axes.len() == starts.len() && steps.len() == starts.len(),
        "Slice axes/steps length mismatch"
    );

    let mut axis_start: Vec<i64> = vec![0; rank];
    let mut axis_step: Vec<i64> = vec![1; rank];
    let mut out_shape: Vec<usize> = in_shape.to_vec();

    for i in 0..starts.len() {
        let ax = normalize_axis(axes[i], rank)?;
        let dim = i64::try_from(in_shape[ax]).context("Slice dim overflow")?;
        let step = steps[i];
        anyhow::ensure!(step != 0 && step != i64::MIN, "Invalid Slice step {step}");

        let raw_s = starts[i];
        let raw_e = ends[i];
        if step > 0 {
            let s = (if raw_s < 0 { raw_s + dim } else { raw_s }).clamp(0, dim);
            let e = (if raw_e < 0 { raw_e + dim } else { raw_e }).clamp(0, dim);
            let len = if e > s {
                let diff = i128::from(e) - i128::from(s);
                let count = (diff - 1) / i128::from(step) + 1;
                usize::try_from(count).context("Slice output length overflow")?
            } else {
                0
            };
            axis_start[ax] = s;
            axis_step[ax] = step;
            out_shape[ax] = len;
        } else {
            let s = (if raw_s < 0 { raw_s + dim } else { raw_s }).clamp(-1, dim - 1);
            let e = (if raw_e < 0 { raw_e + dim } else { raw_e }).clamp(-1, dim - 1);
            let abs_step = -i128::from(step);
            let len = if s > e {
                let diff = i128::from(s) - i128::from(e);
                let count = (diff - 1) / abs_step + 1;
                usize::try_from(count).context("Slice output length overflow")?
            } else {
                0
            };
            axis_start[ax] = s;
            axis_step[ax] = step;
            out_shape[ax] = len;
        }
    }

    let out_numel: usize = out_shape.iter().product();
    if out_numel == 0 {
        return Ok(match data {
            TensorValue::F32(_, _) => TensorValue::F32(Vec::new(), out_shape),
            TensorValue::I64(_, _) => TensorValue::I64(Vec::new(), out_shape),
        });
    }

    let in_strides = compute_strides(in_shape);
    let mut coords = vec![0usize; rank];
    let in_idx_at = |coords: &[usize]| -> usize {
        let mut off = 0isize;
        for ax in 0..rank {
            let src_c = axis_start[ax] + (coords[ax] as i64) * axis_step[ax];
            off += (src_c as isize) * (in_strides[ax] as isize);
        }
        off as usize
    };

    match data {
        TensorValue::F32(src, _) => {
            let mut dst = Vec::with_capacity(out_numel);
            for _ in 0..out_numel {
                let idx = in_idx_at(&coords);
                dst.push(*src.get(idx).context("Slice source index out of bounds")?);
                for ax in (0..rank).rev() {
                    coords[ax] += 1;
                    if coords[ax] < out_shape[ax] {
                        break;
                    }
                    coords[ax] = 0;
                }
            }
            Ok(TensorValue::F32(dst, out_shape))
        }
        TensorValue::I64(src, _) => {
            let mut dst = Vec::with_capacity(out_numel);
            for _ in 0..out_numel {
                let idx = in_idx_at(&coords);
                dst.push(*src.get(idx).context("Slice source index out of bounds")?);
                for ax in (0..rank).rev() {
                    coords[ax] += 1;
                    if coords[ax] < out_shape[ax] {
                        break;
                    }
                    coords[ax] = 0;
                }
            }
            Ok(TensorValue::I64(dst, out_shape))
        }
    }
}

pub(super) fn eval_concat(inputs: &[&TensorValue], node: &ParsedNode) -> Result<TensorValue> {
    anyhow::ensure!(!inputs.is_empty(), "Concat requires at least 1 input");
    let first_shape = inputs[0].shape();
    let rank = first_shape.len();
    anyhow::ensure!(rank > 0, "Concat cannot operate on 0D scalars");
    let axis = normalize_axis(node.attr_i("axis").context("Concat missing axis")?, rank)?;

    let mut out_shape = first_shape.to_vec();
    out_shape[axis] = 0;
    for inp in inputs {
        let s = inp.shape();
        anyhow::ensure!(s.len() == rank, "Concat rank mismatch");
        for (ax, (&d, &fd)) in s.iter().zip(first_shape.iter()).enumerate() {
            if ax == axis {
                out_shape[axis] += d;
            } else {
                anyhow::ensure!(d == fd, "Concat shape mismatch at axis {ax}: {d} vs {fd}");
            }
        }
    }

    let outer: usize = first_shape[..axis].iter().product();
    let inner: usize = first_shape[axis + 1..].iter().product();

    match inputs[0] {
        TensorValue::F32(_, _) => {
            let mut out = Vec::with_capacity(out_shape.iter().product());
            let slices: Vec<(&[f32], usize)> = inputs
                .iter()
                .map(|t| {
                    let (d, s) = t.as_f32()?;
                    Ok((d, s[axis] * inner))
                })
                .collect::<Result<_>>()?;
            for o in 0..outer {
                for &(data, chunk) in &slices {
                    out.extend_from_slice(&data[o * chunk..(o + 1) * chunk]);
                }
            }
            Ok(TensorValue::F32(out, out_shape))
        }
        TensorValue::I64(_, _) => {
            let mut out = Vec::with_capacity(out_shape.iter().product());
            let slices: Vec<(&[i64], usize)> = inputs
                .iter()
                .map(|t| {
                    let (d, s) = t.as_i64()?;
                    Ok((d, s[axis] * inner))
                })
                .collect::<Result<_>>()?;
            for o in 0..outer {
                for &(data, chunk) in &slices {
                    out.extend_from_slice(&data[o * chunk..(o + 1) * chunk]);
                }
            }
            Ok(TensorValue::I64(out, out_shape))
        }
    }
}

pub(super) fn eval_gather(
    data: &TensorValue,
    indices_val: &TensorValue,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let ds = data.shape();
    anyhow::ensure!(!ds.is_empty(), "Gather cannot index into 0D scalar");
    let axis = normalize_axis(node.attr_i("axis").unwrap_or(0), ds.len())?;
    let (indices, idx_shape) = indices_val.as_i64()?;

    let mut out_shape = Vec::with_capacity(ds.len() - 1 + idx_shape.len());
    out_shape.extend_from_slice(&ds[..axis]);
    out_shape.extend_from_slice(idx_shape);
    out_shape.extend_from_slice(&ds[axis + 1..]);

    let outer: usize = ds[..axis].iter().product();
    let axis_dim = ds[axis];
    let axis_dim_i = i64::try_from(axis_dim).context("Gather axis dim overflow")?;
    let inner: usize = ds[axis + 1..].iter().product();

    let mut norm_indices = Vec::with_capacity(indices.len());
    for &raw in indices {
        let idx = if raw < 0 { raw + axis_dim_i } else { raw };
        anyhow::ensure!(
            idx >= 0 && idx < axis_dim_i,
            "Gather index {raw} out of bounds for axis dim {axis_dim}"
        );
        norm_indices.push(idx as usize);
    }

    match data {
        TensorValue::F32(src, _) => {
            let mut dst = Vec::with_capacity(out_shape.iter().product());
            for o in 0..outer {
                for &idx in &norm_indices {
                    let start = (o * axis_dim + idx) * inner;
                    dst.extend_from_slice(&src[start..start + inner]);
                }
            }
            Ok(TensorValue::F32(dst, out_shape))
        }
        TensorValue::I64(src, _) => {
            let mut dst = Vec::with_capacity(out_shape.iter().product());
            for o in 0..outer {
                for &idx in &norm_indices {
                    let start = (o * axis_dim + idx) * inner;
                    dst.extend_from_slice(&src[start..start + inner]);
                }
            }
            Ok(TensorValue::I64(dst, out_shape))
        }
    }
}

pub(super) fn eval_split(
    data: &TensorValue,
    split_input: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<Vec<TensorValue>> {
    let ds = data.shape();
    anyhow::ensure!(!ds.is_empty(), "Split cannot operate on 0D scalar");
    let axis = normalize_axis(node.attr_i("axis").unwrap_or(0), ds.len())?;
    let dim_len = ds[axis];
    let num_outputs = node
        .attr_i("num_outputs")
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(node.outputs.len())
        .max(1);

    let splits: Vec<usize> = if let Some(sp_t) = split_input {
        sp_t.as_i64()?
            .0
            .iter()
            .map(|&v| usize::try_from(v).context("Negative Split size"))
            .collect::<Result<_>>()?
    } else if let Some(sp_attr) = node.attr_ints("split") {
        sp_attr
            .iter()
            .map(|&v| usize::try_from(v).context("Negative Split size"))
            .collect::<Result<_>>()?
    } else {
        let base = dim_len / num_outputs;
        let rem = dim_len % num_outputs;
        (0..num_outputs)
            .map(|i| base + usize::from(i < rem))
            .collect()
    };

    let sum_splits: usize = splits.iter().sum();
    anyhow::ensure!(
        sum_splits == dim_len,
        "Split sizes {splits:?} sum {sum_splits} != axis length {dim_len}"
    );

    let outer: usize = ds[..axis].iter().product();
    let inner: usize = ds[axis + 1..].iter().product();

    let mut outputs = Vec::with_capacity(splits.len());
    let mut axis_offset = 0usize;
    for split_len in splits {
        let mut out_shape = ds.to_vec();
        out_shape[axis] = split_len;
        let chunk_elems = split_len * inner;
        let out_val = match data {
            TensorValue::F32(src, _) => {
                let mut buf = Vec::with_capacity(outer * chunk_elems);
                for o in 0..outer {
                    let start = (o * dim_len + axis_offset) * inner;
                    buf.extend_from_slice(&src[start..start + chunk_elems]);
                }
                TensorValue::F32(buf, out_shape)
            }
            TensorValue::I64(src, _) => {
                let mut buf = Vec::with_capacity(outer * chunk_elems);
                for o in 0..outer {
                    let start = (o * dim_len + axis_offset) * inner;
                    buf.extend_from_slice(&src[start..start + chunk_elems]);
                }
                TensorValue::I64(buf, out_shape)
            }
        };
        outputs.push(out_val);
        axis_offset += split_len;
    }

    Ok(outputs)
}

pub(super) fn eval_expand(data: &TensorValue, shape_t: &TensorValue) -> Result<TensorValue> {
    let (target_raw, _) = shape_t.as_i64()?;
    let target_shape: Vec<usize> = target_raw
        .iter()
        .map(|&d| usize::try_from(d).context("Negative Expand dim"))
        .collect::<Result<_>>()?;
    let (out_shape, a_strides, _) = broadcast_shapes(data.shape(), &target_shape)?;
    let total: usize = out_shape.iter().product();
    let rank = out_shape.len();
    let mut coords = vec![0usize; rank];
    let mut off = 0usize;

    match data {
        TensorValue::F32(src, _) => {
            let mut dst = Vec::with_capacity(total);
            for _ in 0..total {
                dst.push(*src.get(off).context("Expand index out of bounds")?);
                for ax in (0..rank).rev() {
                    coords[ax] += 1;
                    off += a_strides[ax];
                    if coords[ax] < out_shape[ax] {
                        break;
                    }
                    off -= coords[ax] * a_strides[ax];
                    coords[ax] = 0;
                }
            }
            Ok(TensorValue::F32(dst, out_shape))
        }
        TensorValue::I64(src, _) => {
            let mut dst = Vec::with_capacity(total);
            for _ in 0..total {
                dst.push(*src.get(off).context("Expand index out of bounds")?);
                for ax in (0..rank).rev() {
                    coords[ax] += 1;
                    off += a_strides[ax];
                    if coords[ax] < out_shape[ax] {
                        break;
                    }
                    off -= coords[ax] * a_strides[ax];
                    coords[ax] = 0;
                }
            }
            Ok(TensorValue::I64(dst, out_shape))
        }
    }
}

pub(super) fn eval_pad(
    data: &TensorValue,
    pads_t: Option<&TensorValue>,
    const_t: Option<&TensorValue>,
    node: &ParsedNode,
) -> Result<TensorValue> {
    let in_shape = data.shape();
    let rank = in_shape.len();
    let raw_pads: Vec<i64> = if let Some(t) = pads_t {
        t.as_i64()?.0.to_vec()
    } else if let Some(a) = node.attr_ints("pads") {
        a.to_vec()
    } else {
        bail!("Pad missing pads");
    };
    anyhow::ensure!(raw_pads.len() == rank * 2, "Pad length mismatch");
    let mode = node.attr_s("mode").unwrap_or("constant");
    anyhow::ensure!(
        mode == "constant" || mode == "edge",
        "Unsupported Pad mode '{mode}'"
    );

    let mut out_shape = Vec::with_capacity(rank);
    let mut pad_before = Vec::with_capacity(rank);
    for ax in 0..rank {
        let pb = usize::try_from(raw_pads[ax]).context("Negative pad_before")?;
        let pa = usize::try_from(raw_pads[ax + rank]).context("Negative pad_after")?;
        pad_before.push(pb);
        out_shape.push(in_shape[ax] + pb + pa);
    }

    let total: usize = out_shape.iter().product();
    let in_strides = compute_strides(in_shape);
    let mut coords = vec![0usize; rank];

    match data {
        TensorValue::F32(src, _) => {
            let fill = const_t
                .and_then(|t| t.as_f32().ok())
                .and_then(|(v, _)| v.first().copied())
                .or_else(|| node.attr_f("value"))
                .unwrap_or(0.0);
            let mut dst = Vec::with_capacity(total);
            for _ in 0..total {
                let mut in_bounds = true;
                let mut idx = 0usize;
                for ax in 0..rank {
                    let c = coords[ax] as isize - pad_before[ax] as isize;
                    if c < 0 || c >= in_shape[ax] as isize {
                        if mode == "edge" && in_shape[ax] > 0 {
                            let clamped = c.clamp(0, in_shape[ax] as isize - 1) as usize;
                            idx += clamped * in_strides[ax];
                        } else {
                            in_bounds = false;
                            break;
                        }
                    } else {
                        idx += (c as usize) * in_strides[ax];
                    }
                }
                dst.push(if in_bounds { src[idx] } else { fill });
                for ax in (0..rank).rev() {
                    coords[ax] += 1;
                    if coords[ax] < out_shape[ax] {
                        break;
                    }
                    coords[ax] = 0;
                }
            }
            Ok(TensorValue::F32(dst, out_shape))
        }
        TensorValue::I64(src, _) => {
            let fill = const_t
                .and_then(|t| t.as_i64().ok())
                .and_then(|(v, _)| v.first().copied())
                .unwrap_or(0);
            let mut dst = Vec::with_capacity(total);
            for _ in 0..total {
                let mut in_bounds = true;
                let mut idx = 0usize;
                for ax in 0..rank {
                    let c = coords[ax] as isize - pad_before[ax] as isize;
                    if c < 0 || c >= in_shape[ax] as isize {
                        if mode == "edge" && in_shape[ax] > 0 {
                            let clamped = c.clamp(0, in_shape[ax] as isize - 1) as usize;
                            idx += clamped * in_strides[ax];
                        } else {
                            in_bounds = false;
                            break;
                        }
                    } else {
                        idx += (c as usize) * in_strides[ax];
                    }
                }
                dst.push(if in_bounds { src[idx] } else { fill });
                for ax in (0..rank).rev() {
                    coords[ax] += 1;
                    if coords[ax] < out_shape[ax] {
                        break;
                    }
                    coords[ax] = 0;
                }
            }
            Ok(TensorValue::I64(dst, out_shape))
        }
    }
}
