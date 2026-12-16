use super::*;
pub(in crate::local) fn parse_onnx_model(bytes: &[u8]) -> Result<ParsedModel> {
    let mut reader = ProtoReader::new(bytes);
    let mut graph: Option<ParsedGraph> = None;
    let mut character_dict: Option<String> = None;

    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (7, 2) => {
                let g_bytes = reader.read_bytes()?;
                graph = Some(parse_graph_proto(g_bytes)?);
            }
            (14, 2) => {
                let entry_bytes = reader.read_bytes()?;
                let (k, v) = parse_string_string_entry(entry_bytes)?;
                if k == "character" {
                    character_dict = Some(v);
                }
            }
            _ => reader.skip_field(wire)?,
        }
    }

    let graph = graph.context("ONNX ModelProto is missing graph (field 7)")?;
    let dict = character_dict
        .context("ONNX ModelProto is missing 'character' metadata dictionary (field 14)")?;
    let vocab = build_vocab_from_character_dict(&dict)?;

    let input_name = graph
        .inputs
        .iter()
        .find(|name| !graph.initializers.contains_key(*name))
        .or_else(|| graph.inputs.first())
        .cloned()
        .context("ONNX graph has no input tensor")?;
    let output_name = graph
        .outputs
        .first()
        .cloned()
        .context("ONNX graph has no output tensor")?;

    let mut last_use: HashMap<String, usize> = HashMap::new();
    for (idx, node) in graph.nodes.iter().enumerate() {
        for inp in &node.inputs {
            if !inp.is_empty() {
                last_use.insert(inp.clone(), idx);
            }
        }
    }
    for out_name in &graph.outputs {
        last_use.remove(out_name);
    }

    Ok(ParsedModel {
        input_name,
        output_name,
        initializers: graph.initializers,
        nodes: graph.nodes,
        last_use,
        vocab,
    })
}

fn parse_string_string_entry(bytes: &[u8]) -> Result<(String, String)> {
    let mut reader = ProtoReader::new(bytes);
    let mut key = String::new();
    let mut value = String::new();
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 2) => key = reader.read_string()?,
            (2, 2) => value = reader.read_string()?,
            _ => reader.skip_field(wire)?,
        }
    }
    Ok((key, value))
}

fn parse_value_info_name(bytes: &[u8]) -> Result<String> {
    let mut reader = ProtoReader::new(bytes);
    let mut name = String::new();
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 2) => name = reader.read_string()?,
            _ => reader.skip_field(wire)?,
        }
    }
    Ok(name)
}

fn parse_graph_proto(bytes: &[u8]) -> Result<ParsedGraph> {
    let mut reader = ProtoReader::new(bytes);
    let mut nodes = Vec::new();
    let mut initializers = HashMap::new();
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();

    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 2) => nodes.push(parse_node_proto(reader.read_bytes()?)?),
            (5, 2) => {
                let (name, tensor) = parse_tensor_proto(reader.read_bytes()?)?;
                initializers.insert(name, tensor);
            }
            (11, 2) => {
                let name = parse_value_info_name(reader.read_bytes()?)?;
                if !name.is_empty() {
                    inputs.push(name);
                }
            }
            (12, 2) => {
                let name = parse_value_info_name(reader.read_bytes()?)?;
                if !name.is_empty() {
                    outputs.push(name);
                }
            }
            _ => reader.skip_field(wire)?,
        }
    }

    Ok(ParsedGraph {
        nodes,
        initializers,
        inputs,
        outputs,
    })
}

fn parse_node_proto(bytes: &[u8]) -> Result<ParsedNode> {
    let mut reader = ProtoReader::new(bytes);
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut op_type = String::new();
    let mut attrs = HashMap::new();

    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 2) => inputs.push(reader.read_string()?),
            (2, 2) => outputs.push(reader.read_string()?),
            (4, 2) => op_type = reader.read_string()?,
            (5, 2) => {
                let attr = parse_attribute_proto(reader.read_bytes()?)?;
                attrs.insert(attr.name.clone(), attr);
            }
            _ => reader.skip_field(wire)?,
        }
    }

    Ok(ParsedNode {
        inputs,
        outputs,
        op_type,
        attrs,
    })
}

fn parse_attribute_proto(bytes: &[u8]) -> Result<ParsedAttribute> {
    let mut reader = ProtoReader::new(bytes);
    let mut name = String::new();
    let mut f = None;
    let mut i = None;
    let mut s = None;
    let mut t = None;
    let mut floats = Vec::new();
    let mut ints = Vec::new();

    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 2) => name = reader.read_string()?,
            (2, 5) => f = Some(reader.read_fixed32()?),
            (3, 0) => i = Some(reader.read_varint()? as i64),
            (4, 2) => s = Some(reader.read_bytes()?.to_vec()),
            (5, 2) => {
                let (_, tensor) = parse_tensor_proto(reader.read_bytes()?)?;
                t = Some(tensor);
            }
            (7, 5) => floats.push(reader.read_fixed32()?),
            (7, 2) => floats.extend(reader.read_packed_f32()?),
            (8, 0) => ints.push(reader.read_varint()? as i64),
            (8, 2) => ints.extend(reader.read_packed_varints()?.into_iter().map(|v| v as i64)),
            (20, 0) => {
                let _attr_type = reader.read_varint()?;
            }
            _ => reader.skip_field(wire)?,
        }
    }

    Ok(ParsedAttribute {
        name,
        f,
        i,
        s,
        t,
        floats,
        ints,
    })
}

fn parse_tensor_proto<'a>(bytes: &'a [u8]) -> Result<(String, TensorValue)> {
    let mut reader = ProtoReader::new(bytes);
    let mut dims: Vec<i64> = Vec::new();
    let mut data_type: i32 = 1;
    let mut float_data: Vec<f32> = Vec::new();
    let mut int32_data: Vec<i32> = Vec::new();
    let mut int64_data: Vec<i64> = Vec::new();
    let mut double_data: Vec<f64> = Vec::new();
    let mut name = String::new();
    let mut raw_data: &'a [u8] = &[];
    let mut data_location: i64 = 0;

    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 0) => dims.push(reader.read_varint()? as i64),
            (1, 2) => dims.extend(reader.read_packed_varints()?.into_iter().map(|v| v as i64)),
            (2, 0) => data_type = (reader.read_varint()? as i64) as i32,
            (4, 5) => float_data.push(reader.read_fixed32()?),
            (4, 2) => float_data.extend(reader.read_packed_f32()?),
            (5, 0) => int32_data.push((reader.read_varint()? as i64) as i32),
            (5, 2) => int32_data.extend(
                reader
                    .read_packed_varints()?
                    .into_iter()
                    .map(|v| (v as i64) as i32),
            ),
            (7, 0) => int64_data.push(reader.read_varint()? as i64),
            (7, 2) => {
                int64_data.extend(reader.read_packed_varints()?.into_iter().map(|v| v as i64))
            }
            (8, 2) => name = reader.read_string()?,
            (9, 2) => raw_data = reader.read_bytes()?,
            (10, 1) => double_data.push(reader.read_fixed64()?),
            (10, 2) => double_data.extend(reader.read_packed_f64()?),
            (14, 0) => data_location = reader.read_varint()? as i64,
            _ => reader.skip_field(wire)?,
        }
    }

    if data_location == 1 {
        bail!("External ONNX tensor data for '{name}' is not supported");
    }

    let mut shape = Vec::with_capacity(dims.len());
    let mut numel: usize = 1;
    for d in dims {
        let du = usize::try_from(d)
            .with_context(|| format!("Negative tensor dimension {d} in '{name}'"))?;
        numel = numel
            .checked_mul(du)
            .with_context(|| format!("Tensor element count overflow in '{name}'"))?;
        shape.push(du);
    }

    let tensor = match data_type {
        // FLOAT32
        1 => {
            let values = if !raw_data.is_empty() {
                decode_raw_f32(raw_data, numel, &name)?
            } else if !float_data.is_empty() {
                anyhow::ensure!(
                    float_data.len() == numel,
                    "Tensor '{name}' float_data len {} != expected {numel}",
                    float_data.len()
                );
                float_data
            } else if numel == 0 {
                Vec::new()
            } else {
                bail!("Tensor '{name}' missing float32 payload");
            };
            TensorValue::F32(values, shape)
        }
        // INT32
        6 => {
            let values = if !raw_data.is_empty() {
                decode_raw_i32(raw_data, numel, &name)?
            } else if !int32_data.is_empty() {
                anyhow::ensure!(
                    int32_data.len() == numel,
                    "Tensor '{name}' int32_data len {} != expected {numel}",
                    int32_data.len()
                );
                int32_data.into_iter().map(i64::from).collect()
            } else if numel == 0 {
                Vec::new()
            } else {
                bail!("Tensor '{name}' missing int32 payload");
            };
            TensorValue::I64(values, shape)
        }
        // INT64
        7 => {
            let values = if !raw_data.is_empty() {
                decode_raw_i64(raw_data, numel, &name)?
            } else if !int64_data.is_empty() {
                anyhow::ensure!(
                    int64_data.len() == numel,
                    "Tensor '{name}' int64_data len {} != expected {numel}",
                    int64_data.len()
                );
                int64_data
            } else if numel == 0 {
                Vec::new()
            } else {
                bail!("Tensor '{name}' missing int64 payload");
            };
            TensorValue::I64(values, shape)
        }
        // BOOL
        9 => {
            let values = if !raw_data.is_empty() {
                anyhow::ensure!(
                    raw_data.len() == numel,
                    "Tensor '{name}' bool raw_data len {} != expected {numel}",
                    raw_data.len()
                );
                raw_data.iter().map(|&b| i64::from(b != 0)).collect()
            } else if !int32_data.is_empty() {
                anyhow::ensure!(
                    int32_data.len() == numel,
                    "Tensor '{name}' bool int32_data len {} != expected {numel}",
                    int32_data.len()
                );
                int32_data.into_iter().map(|v| i64::from(v != 0)).collect()
            } else if numel == 0 {
                Vec::new()
            } else {
                bail!("Tensor '{name}' missing bool payload");
            };
            TensorValue::I64(values, shape)
        }
        // FLOAT16
        10 => {
            let expected = numel.checked_mul(2).context("Tensor byte size overflow")?;
            anyhow::ensure!(
                raw_data.len() == expected,
                "Tensor '{name}' float16 raw_data len {} != expected {expected}",
                raw_data.len()
            );
            let values = raw_data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| f16_to_f32(u16::from_le_bytes(c)))
                .collect();
            TensorValue::F32(values, shape)
        }
        // DOUBLE
        11 => {
            let values = if !raw_data.is_empty() {
                let expected = numel.checked_mul(8).context("Tensor byte size overflow")?;
                anyhow::ensure!(
                    raw_data.len() == expected,
                    "Tensor '{name}' double raw_data len {} != expected {expected}",
                    raw_data.len()
                );
                raw_data
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|&c| f64::from_le_bytes(c) as f32)
                    .collect()
            } else if !double_data.is_empty() {
                anyhow::ensure!(
                    double_data.len() == numel,
                    "Tensor '{name}' double_data len {} != expected {numel}",
                    double_data.len()
                );
                double_data.into_iter().map(|d| d as f32).collect()
            } else if numel == 0 {
                Vec::new()
            } else {
                bail!("Tensor '{name}' missing float64 payload");
            };
            TensorValue::F32(values, shape)
        }
        other => bail!("Unsupported ONNX TensorProto data_type {other} for '{name}'"),
    };

    Ok((name, tensor))
}

fn decode_raw_f32(raw: &[u8], numel: usize, name: &str) -> Result<Vec<f32>> {
    let expected = numel.checked_mul(4).context("Tensor byte size overflow")?;
    anyhow::ensure!(
        raw.len() == expected,
        "Tensor '{name}' float32 raw_data len {} != expected {expected}",
        raw.len()
    );
    Ok(raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect())
}

fn decode_raw_i32(raw: &[u8], numel: usize, name: &str) -> Result<Vec<i64>> {
    let expected = numel.checked_mul(4).context("Tensor byte size overflow")?;
    anyhow::ensure!(
        raw.len() == expected,
        "Tensor '{name}' int32 raw_data len {} != expected {expected}",
        raw.len()
    );
    Ok(raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| i64::from(i32::from_le_bytes(c)))
        .collect())
}

fn decode_raw_i64(raw: &[u8], numel: usize, name: &str) -> Result<Vec<i64>> {
    let expected = numel.checked_mul(8).context("Tensor byte size overflow")?;
    anyhow::ensure!(
        raw.len() == expected,
        "Tensor '{name}' int64 raw_data len {} != expected {expected}",
        raw.len()
    );
    Ok(raw
        .as_chunks::<8>()
        .0
        .iter()
        .map(|&c| i64::from_le_bytes(c))
        .collect())
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let mant = u32::from(bits & 0x03FF);
    let out_bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = 127 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | (e << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(out_bits)
}
