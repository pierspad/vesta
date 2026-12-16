use super::super::decoding::*;
use super::*;
use crate::bitmap::encode_rgba_png;

// Minimal protobuf writer helper for building valid synthetic ONNX ModelProto fixtures.
fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

fn pb_tag(field: u32, wire: u8, out: &mut Vec<u8>) {
    encode_varint((u64::from(field) << 3) | u64::from(wire), out);
}

fn pb_bytes(field: u32, bytes: &[u8], out: &mut Vec<u8>) {
    pb_tag(field, 2, out);
    encode_varint(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

fn pb_str(field: u32, s: &str, out: &mut Vec<u8>) {
    pb_bytes(field, s.as_bytes(), out);
}

fn pb_i64(field: u32, v: i64, out: &mut Vec<u8>) {
    pb_tag(field, 0, out);
    encode_varint(v as u64, out);
}

fn pb_f32(field: u32, v: f32, out: &mut Vec<u8>) {
    pb_tag(field, 5, out);
    out.extend_from_slice(&v.to_le_bytes());
}

fn pb_tensor_f32(name: &str, dims: &[i64], data: &[f32]) -> Vec<u8> {
    let mut t = Vec::new();
    for &d in dims {
        pb_i64(1, d, &mut t);
    }
    pb_i64(2, 1, &mut t); // FLOAT
    pb_str(8, name, &mut t);
    let mut raw = Vec::with_capacity(data.len() * 4);
    for &f in data {
        raw.extend_from_slice(&f.to_le_bytes());
    }
    pb_bytes(9, &raw, &mut t);
    t
}

fn pb_tensor_i64(name: &str, dims: &[i64], data: &[i64]) -> Vec<u8> {
    let mut t = Vec::new();
    for &d in dims {
        pb_i64(1, d, &mut t);
    }
    pb_i64(2, 7, &mut t); // INT64
    pb_str(8, name, &mut t);
    let mut raw = Vec::with_capacity(data.len() * 8);
    for &v in data {
        raw.extend_from_slice(&v.to_le_bytes());
    }
    pb_bytes(9, &raw, &mut t);
    t
}

fn pb_attr_ints(name: &str, vals: &[i64]) -> Vec<u8> {
    let mut a = Vec::new();
    pb_str(1, name, &mut a);
    for &v in vals {
        pb_i64(8, v, &mut a);
    }
    pb_i64(20, 7, &mut a); // INTS
    a
}

fn pb_attr_int(name: &str, val: i64) -> Vec<u8> {
    let mut a = Vec::new();
    pb_str(1, name, &mut a);
    pb_i64(3, val, &mut a);
    pb_i64(20, 2, &mut a); // INT
    a
}

fn pb_attr_f32(name: &str, val: f32) -> Vec<u8> {
    let mut a = Vec::new();
    pb_str(1, name, &mut a);
    pb_f32(2, val, &mut a);
    pb_i64(20, 1, &mut a); // FLOAT
    a
}

fn pb_node(op: &str, inputs: &[&str], outputs: &[&str], attrs: Vec<Vec<u8>>) -> Vec<u8> {
    let mut n = Vec::new();
    for inp in inputs {
        pb_str(1, inp, &mut n);
    }
    for out in outputs {
        pb_str(2, out, &mut n);
    }
    pb_str(4, op, &mut n);
    for attr in attrs {
        pb_bytes(5, &attr, &mut n);
    }
    n
}

fn pb_value_info(name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    pb_str(1, name, &mut v);
    v
}

fn build_synthetic_ctc_onnx_model() -> Vec<u8> {
    // Graph: x [1, 3, 48, W]
    // -> Conv(W=[2, 3, 3, 3], pads=[1,1,1,1], strides=[1, 8]) -> [1, 2, 48, T]
    // -> BatchNormalization(scale=[1,1], B=[0,0], mean=[0,0], var=[1,1])
    // -> HardSwish
    // -> ReduceMean(axes=[2], keepdims=0) -> [1, 2, T]
    // -> Transpose(perm=[0, 2, 1]) -> [1, T, 2]
    // -> Reshape(shape=[-1, 2]) -> [T, 2]
    // -> MatMul(W_fc=[2, 5]) -> [T, 5]  (5 classes: 0=blank, 1=A, 2=B, 3=C, 4=" ")
    // -> Add(b_fc=[5]) -> [T, 5]
    // -> Reshape(shape=[1, -1, 5]) -> [1, T, 5]
    // -> Softmax(axis=-1) -> y [1, T, 5]
    let mut conv_w = vec![0.0f32; 2 * 3 * 3 * 3];
    // Filter 0 responds positively to input; filter 1 slightly negative.
    conv_w[0..27].fill(0.1);
    conv_w[27..54].fill(-0.05);

    let w_fc = [
        // row 0 (from channel 0): boosts class 1 ('A') strongly
        -2.0f32, 5.0, -1.0, -1.0, -1.0, // row 1 (from channel 1)
        0.0, 0.0, 0.0, 0.0, 0.0,
    ];
    let b_fc = [0.0f32, 0.5, -1.0, -1.0, -1.0];

    let mut graph = Vec::new();
    pb_bytes(
        1,
        &pb_node(
            "Conv",
            &["x", "conv_w"],
            &["c_out"],
            vec![
                pb_attr_ints("pads", &[1, 1, 1, 1]),
                pb_attr_ints("strides", &[1, 8]),
            ],
        ),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node(
            "BatchNormalization",
            &["c_out", "bn_scale", "bn_bias", "bn_mean", "bn_var"],
            &["bn_out"],
            vec![pb_attr_f32("epsilon", 1e-5)],
        ),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node("HardSwish", &["bn_out"], &["hs_out"], vec![]),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node(
            "ReduceMean",
            &["hs_out"],
            &["rm_out"],
            vec![pb_attr_ints("axes", &[2]), pb_attr_int("keepdims", 0)],
        ),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node(
            "Transpose",
            &["rm_out"],
            &["tr_out"],
            vec![pb_attr_ints("perm", &[0, 2, 1])],
        ),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node("Reshape", &["tr_out", "shape_2d"], &["r2_out"], vec![]),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node("MatMul", &["r2_out", "w_fc"], &["mm_out"], vec![]),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node("Add", &["mm_out", "b_fc"], &["add_out"], vec![]),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node("Reshape", &["add_out", "shape_3d"], &["r3_out"], vec![]),
        &mut graph,
    );
    pb_bytes(
        1,
        &pb_node(
            "Softmax",
            &["r3_out"],
            &["y"],
            vec![pb_attr_int("axis", -1)],
        ),
        &mut graph,
    );

    pb_bytes(
        5,
        &pb_tensor_f32("conv_w", &[2, 3, 3, 3], &conv_w),
        &mut graph,
    );
    pb_bytes(5, &pb_tensor_f32("bn_scale", &[2], &[1.0, 1.0]), &mut graph);
    pb_bytes(5, &pb_tensor_f32("bn_bias", &[2], &[0.0, 0.0]), &mut graph);
    pb_bytes(5, &pb_tensor_f32("bn_mean", &[2], &[0.0, 0.0]), &mut graph);
    pb_bytes(5, &pb_tensor_f32("bn_var", &[2], &[1.0, 1.0]), &mut graph);
    pb_bytes(5, &pb_tensor_i64("shape_2d", &[2], &[-1, 2]), &mut graph);
    pb_bytes(5, &pb_tensor_f32("w_fc", &[2, 5], &w_fc), &mut graph);
    pb_bytes(5, &pb_tensor_f32("b_fc", &[5], &b_fc), &mut graph);
    pb_bytes(5, &pb_tensor_i64("shape_3d", &[3], &[1, -1, 5]), &mut graph);

    pb_bytes(11, &pb_value_info("x"), &mut graph);
    pb_bytes(12, &pb_value_info("y"), &mut graph);

    let mut meta = Vec::new();
    pb_str(1, "character", &mut meta);
    pb_str(2, "A\nB\nC", &mut meta);

    let mut model = Vec::new();
    pb_i64(1, 8, &mut model);
    pb_bytes(7, &graph, &mut model);
    pb_bytes(14, &meta, &mut model);
    model
}

#[test]
fn parses_onnx_metadata_vocab_and_weights() {
    let model_bytes = build_synthetic_ctc_onnx_model();
    let backend = LocalOcrBackend::from_bytes(&model_bytes).unwrap();
    assert_eq!(backend.vocab(), &["", "A", "B", "C", " "]);
    let Runtime::Compatible(model) = &*backend.model else {
        panic!("Expected compatibility backend")
    };
    assert_eq!(model.initializers.len(), 9);
    assert_eq!(model.nodes.len(), 10);
}

#[test]
fn ctc_decode_collapses_repeats_and_drops_blanks() {
    let vocab = build_vocab_from_character_dict("A\nB\nC").unwrap();
    let decoded = ctc_greedy_decode_indices(&[0, 1, 1, 0, 2, 4, 3], &vocab);
    assert_eq!(decoded, "AB C");
}

#[test]
fn line_segmentation_splits_two_line_synthetic_png() {
    let w = 160usize;
    let h = 64usize;
    let mut rgba = vec![0u8; w * h * 4];
    for px in rgba.as_chunks_mut::<4>().0 {
        *px = [16, 16, 16, 255];
    }
    // Line 1: y in 8..20 (12px tall)
    for y in 8..20 {
        for x in 20..120 {
            let off = (y * w + x) * 4;
            rgba[off..off + 4].copy_from_slice(&[240, 240, 240, 255]);
        }
    }
    // Gap: y in 20..36 (16px tall > 3px)
    // Line 2: y in 36..48 (12px tall)
    for y in 36..48 {
        for x in 30..110 {
            let off = (y * w + x) * 4;
            rgba[off..off + 4].copy_from_slice(&[240, 240, 240, 255]);
        }
    }

    let bg = estimate_background_rgb(&rgba, w, h);
    assert_eq!(bg, [16, 16, 16]);
    let boxes = segment_text_lines(&rgba, w, h, bg);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0], (18, 6, 121, 21));
    assert_eq!(boxes[1], (28, 34, 111, 49));
}

#[tokio::test]
async fn local_backend_recognizes_synthetic_cue_and_respects_cancellation() {
    let model_bytes = build_synthetic_ctc_onnx_model();
    let backend = LocalOcrBackend::from_bytes(&model_bytes).unwrap();

    let w = 80u32;
    let h = 32u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        *px = [16, 16, 16, 255];
    }
    for y in 8..24 {
        for x in 10..70 {
            let off = ((y * w + x) as usize) * 4;
            rgba[off..off + 4].copy_from_slice(&[250, 250, 250, 255]);
        }
    }
    let png_bytes = encode_rgba_png(&rgba, w, h).unwrap();
    let cue = BitmapSubtitleCue {
        id: 1,
        start_ms: 0,
        end_ms: 1000,
        png_bytes,
        width: w,
        height: h,
    };

    let cancel = CancellationToken::new();
    let recognized = backend
        .recognize_cue(&cue, Some("en"), &cancel)
        .await
        .unwrap();
    assert_eq!(recognized, "A");

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let err = backend
        .recognize_cue(&cue, None, &cancelled)
        .await
        .unwrap_err();
    assert!(err.to_string().to_lowercase().contains("cancel"));
}

#[test]
fn onnx_tensor_ops_cover_broadcast_slice_concat_gather_split_pool_gemm() {
    let a = TensorValue::F32(vec![1.0, 2.0, 3.0, 4.0], vec![2, 2]);
    let b = TensorValue::F32(vec![10.0, 20.0], vec![1, 2]);
    let added = eval_binary(&a, &b, BinaryOp::Add).unwrap();
    assert_eq!(
        added,
        TensorValue::F32(vec![11.0, 22.0, 13.0, 24.0], vec![2, 2])
    );

    let slice_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Slice".to_string(),
        attrs: HashMap::new(),
    };
    let sliced = eval_slice(
        &added,
        Some(&TensorValue::I64(vec![0, 1], vec![2])),
        Some(&TensorValue::I64(vec![2, 2], vec![2])),
        Some(&TensorValue::I64(vec![0, 1], vec![2])),
        None,
        &slice_node,
    )
    .unwrap();
    assert_eq!(sliced, TensorValue::F32(vec![22.0, 24.0], vec![2, 1]));

    let mut concat_attrs = HashMap::new();
    concat_attrs.insert(
        "axis".to_string(),
        ParsedAttribute {
            name: "axis".to_string(),
            f: None,
            i: Some(1),
            s: None,
            t: None,
            floats: vec![],
            ints: vec![],
        },
    );
    let concat_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Concat".to_string(),
        attrs: concat_attrs,
    };
    let concated = eval_concat(&[&sliced, &sliced], &concat_node).unwrap();
    assert_eq!(
        concated,
        TensorValue::F32(vec![22.0, 22.0, 24.0, 24.0], vec![2, 2])
    );

    let split_node = ParsedNode {
        inputs: vec![],
        outputs: vec!["o0".into(), "o1".into()],
        op_type: "Split".to_string(),
        attrs: concat_node.attrs.clone(),
    };
    let splits = eval_split(&concated, None, &split_node).unwrap();
    assert_eq!(splits.len(), 2);
    assert_eq!(splits[0], sliced);

    let gather_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Gather".to_string(),
        attrs: HashMap::new(),
    };
    let gathered = eval_gather(&a, &TensorValue::I64(vec![-1], vec![1]), &gather_node).unwrap();
    assert_eq!(gathered, TensorValue::F32(vec![3.0, 4.0], vec![1, 2]));

    let gemm_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Gemm".to_string(),
        attrs: HashMap::new(),
    };
    let gemm_out = eval_gemm(&a, &a, Some(&b), &gemm_node).unwrap();
    assert_eq!(
        gemm_out,
        TensorValue::F32(vec![17.0, 30.0, 25.0, 42.0], vec![2, 2])
    );

    let gap_in = TensorValue::F32(vec![1.0, 3.0, 5.0, 7.0], vec![1, 1, 2, 2]);
    let gap_out = eval_global_average_pool(&gap_in).unwrap();
    assert_eq!(gap_out, TensorValue::F32(vec![4.0], vec![1, 1, 1, 1]));
}

#[test]
fn eval_binary_f32_preserves_broadcast_rank_for_single_element_tensors() {
    let scalar_hi = TensorValue::F32(vec![2.0], vec![1, 1]);
    let vec_lo = TensorValue::F32(vec![1.0, 2.0, 3.0, 4.0], vec![4]);
    let added = eval_binary(&scalar_hi, &vec_lo, BinaryOp::Add).unwrap();
    assert_eq!(
        added,
        TensorValue::F32(vec![3.0, 4.0, 5.0, 6.0], vec![1, 4])
    );

    let a = TensorValue::F32(vec![10.0, 20.0, 30.0], vec![1, 3]);
    let b = TensorValue::F32(vec![1.0, 2.0], vec![2, 1, 1]);
    let sub = eval_binary(&a, &b, BinaryOp::Sub).unwrap();
    assert_eq!(
        sub,
        TensorValue::F32(vec![9.0, 19.0, 29.0, 8.0, 18.0, 28.0], vec![2, 1, 3])
    );
}

#[test]
fn onnx_eval_layer_norm_and_pad_edge_cover_attributes_and_modes() {
    let ln_input = TensorValue::F32(vec![1.0, 3.0, 10.0, 14.0], vec![2, 2]);
    let scale = TensorValue::F32(vec![2.0, 0.5], vec![2]);
    let bias = TensorValue::F32(vec![1.0, -1.0], vec![2]);
    let mut ln_attrs = HashMap::new();
    ln_attrs.insert(
        "axis".to_string(),
        ParsedAttribute {
            name: "axis".to_string(),
            f: None,
            i: Some(-1),
            s: None,
            t: None,
            floats: vec![],
            ints: vec![],
        },
    );
    ln_attrs.insert(
        "epsilon".to_string(),
        ParsedAttribute {
            name: "epsilon".to_string(),
            f: Some(1e-6),
            i: None,
            s: None,
            t: None,
            floats: vec![],
            ints: vec![],
        },
    );
    let ln_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "LayerNormalization".to_string(),
        attrs: ln_attrs,
    };
    let ln_out = eval_layer_norm(&ln_input, &scale, Some(&bias), &ln_node).unwrap();
    let (ln_vals, ln_shape) = ln_out.as_f32().unwrap();
    assert_eq!(ln_shape, &[2, 2]);
    for (got, want) in ln_vals.iter().zip([-1.0f32, -0.5, -1.0, -0.5]) {
        assert!((got - want).abs() < 1e-4, "got {got}, expected {want}");
    }
    let ln_no_bias = eval_layer_norm(&ln_input, &scale, None, &ln_node).unwrap();
    let (nb_vals, _) = ln_no_bias.as_f32().unwrap();
    for (got, want) in nb_vals.iter().zip([-2.0f32, 0.5, -2.0, 0.5]) {
        assert!((got - want).abs() < 1e-4, "got {got}, expected {want}");
    }

    let pad_input = TensorValue::F32(vec![1.0, 2.0, 3.0, 4.0], vec![2, 2]);
    let pads = TensorValue::I64(vec![1, 1, 1, 1], vec![4]);
    let mut edge_attrs = HashMap::new();
    edge_attrs.insert(
        "mode".to_string(),
        ParsedAttribute {
            name: "mode".to_string(),
            f: None,
            i: None,
            s: Some(b"edge".to_vec()),
            t: None,
            floats: vec![],
            ints: vec![],
        },
    );
    let edge_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Pad".to_string(),
        attrs: edge_attrs,
    };
    let padded_edge = eval_pad(&pad_input, Some(&pads), None, &edge_node).unwrap();
    assert_eq!(
        padded_edge,
        TensorValue::F32(
            vec![
                1.0, 1.0, 2.0, 2.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 3.0, 3.0, 4.0, 4.0
            ],
            vec![4, 4]
        )
    );

    let const_val = TensorValue::F32(vec![9.0], vec![1]);
    let const_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Pad".to_string(),
        attrs: HashMap::new(),
    };
    let padded_const = eval_pad(&pad_input, Some(&pads), Some(&const_val), &const_node).unwrap();
    assert_eq!(
        padded_const,
        TensorValue::F32(
            vec![
                9.0, 9.0, 9.0, 9.0, 9.0, 1.0, 2.0, 9.0, 9.0, 3.0, 4.0, 9.0, 9.0, 9.0, 9.0, 9.0
            ],
            vec![4, 4]
        )
    );
}

#[test]
fn clip_rejects_invalid_bounds_without_panicking() {
    let x = TensorValue::F32(vec![1.0, 2.0], vec![2]);
    let empty_node = ParsedNode {
        inputs: vec!["x".into(), "min".into(), "max".into()],
        outputs: vec!["y".into()],
        op_type: "Clip".into(),
        attrs: HashMap::new(),
    };
    let mut values = HashMap::from([("x".into(), x.clone())]);

    // min > max
    values.insert("min".into(), TensorValue::F32(vec![5.0], vec![1]));
    values.insert("max".into(), TensorValue::F32(vec![1.0], vec![1]));
    assert!(eval_node(&empty_node, &values, &HashMap::new()).is_err());

    // NaN bound
    values.insert("min".into(), TensorValue::F32(vec![f32::NAN], vec![1]));
    values.insert("max".into(), TensorValue::F32(vec![1.0], vec![1]));
    assert!(eval_node(&empty_node, &values, &HashMap::new()).is_err());

    values.insert("min".into(), TensorValue::F32(vec![0.0], vec![1]));
    values.insert("max".into(), TensorValue::F32(vec![f32::NAN], vec![1]));
    assert!(eval_node(&empty_node, &values, &HashMap::new()).is_err());
}

#[test]
fn slice_handles_large_positive_and_negative_steps_without_overflow() {
    let x = TensorValue::F32(vec![10.0, 20.0, 30.0, 40.0], vec![4]);
    let slice_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "Slice".into(),
        attrs: HashMap::new(),
    };
    let pos = eval_slice(
        &x,
        Some(&TensorValue::I64(vec![0], vec![1])),
        Some(&TensorValue::I64(vec![4], vec![1])),
        Some(&TensorValue::I64(vec![0], vec![1])),
        Some(&TensorValue::I64(vec![i64::MAX], vec![1])),
        &slice_node,
    )
    .unwrap();
    assert_eq!(pos, TensorValue::F32(vec![10.0], vec![1]));

    let neg = eval_slice(
        &x,
        Some(&TensorValue::I64(vec![3], vec![1])),
        Some(&TensorValue::I64(vec![i64::MIN], vec![1])),
        Some(&TensorValue::I64(vec![0], vec![1])),
        Some(&TensorValue::I64(vec![-i64::MAX], vec![1])),
        &slice_node,
    )
    .unwrap();
    assert_eq!(neg, TensorValue::F32(vec![40.0], vec![1]));
}

#[test]
fn average_pool_applies_and_validates_dilations() {
    // 1x1x3x3 input:
    //  1  2  3
    //  4  5  6
    //  7  8  9
    // 2x2 AveragePool with dilation [2, 2] samples corners (1, 3, 7, 9) -> mean 5.0
    let x = TensorValue::F32(
        vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0],
        vec![1, 1, 3, 3],
    );
    let mut attrs = HashMap::new();
    attrs.insert(
        "kernel_shape".into(),
        ParsedAttribute {
            name: "kernel_shape".into(),
            f: None,
            i: None,
            s: None,
            t: None,
            floats: vec![],
            ints: vec![2, 2],
        },
    );
    attrs.insert(
        "dilations".into(),
        ParsedAttribute {
            name: "dilations".into(),
            f: None,
            i: None,
            s: None,
            t: None,
            floats: vec![],
            ints: vec![2, 2],
        },
    );
    let node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "AveragePool".into(),
        attrs,
    };
    let out = eval_pool2d(&x, &node, PoolKind::Average).unwrap();
    assert_eq!(out, TensorValue::F32(vec![5.0], vec![1, 1, 1, 1]));

    // Zero dilation must be rejected.
    let mut bad_attrs = node.attrs.clone();
    bad_attrs.get_mut("dilations").unwrap().ints = vec![0, 1];
    let bad_node = ParsedNode {
        inputs: vec![],
        outputs: vec![],
        op_type: "AveragePool".into(),
        attrs: bad_attrs,
    };
    assert!(eval_pool2d(&x, &bad_node, PoolKind::Average).is_err());
}

#[test]
fn constant_of_shape_enforces_element_cap_and_checked_mul() {
    let node = ParsedNode {
        inputs: vec!["shape".into()],
        outputs: vec!["out".into()],
        op_type: "ConstantOfShape".into(),
        attrs: HashMap::new(),
    };
    let too_large = HashMap::from([(
        "shape".into(),
        TensorValue::I64(vec![10_000, 10_000], vec![2]),
    )]);
    assert!(eval_node(&node, &too_large, &HashMap::new()).is_err());

    let overflow = HashMap::from([("shape".into(), TensorValue::I64(vec![i64::MAX, 2], vec![2]))]);
    assert!(eval_node(&node, &overflow, &HashMap::new()).is_err());
}

#[test]
fn preprocess_line_strip_preserves_aspect_ratio_and_right_pads() {
    // 8x16 crop -> proportional width at height=48 is 24, right-padded to MIN_LINE_WIDTH (48).
    let img_w = 8usize;
    let img_h = 16usize;
    let mut rgba = vec![0u8; img_w * img_h * 4];
    for px in rgba.as_chunks_mut::<4>().0 {
        *px = [255, 255, 255, 255];
    }
    let bg = [0u8, 0u8, 0u8];
    let tensor = preprocess_line_strip(&rgba, img_w, bg, (0, 0, img_w - 1, img_h - 1));
    let (data, shape) = tensor.as_f32().unwrap();
    assert_eq!(shape, &[1, 3, 48, 48]);
    // Left half (dx < 24) has foreground (~1.0), right padding (dx >= 24) has bg (-1.0).
    assert!((data[12] - 1.0).abs() < 1e-4);
    assert!((data[36] - (-1.0)).abs() < 1e-4);
}
