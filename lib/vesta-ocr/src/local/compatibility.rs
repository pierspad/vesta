use super::*;
// ============================================================================
// Minimal ONNX Protobuf Wire Reader
// ============================================================================

struct ProtoReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn read_varint(&mut self) -> Result<u64> {
        let mut result: u64 = 0;
        let mut shift: u32 = 0;
        for _ in 0..10 {
            let byte = *self
                .data
                .get(self.pos)
                .context("Unexpected EOF while reading protobuf varint")?;
            self.pos += 1;
            result |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
        }
        bail!("Malformed protobuf varint exceeding 10 bytes")
    }

    fn read_tag(&mut self) -> Result<Option<(u32, u8)>> {
        if self.is_eof() {
            return Ok(None);
        }
        let raw = self.read_varint()?;
        let field_num = u32::try_from(raw >> 3).context("Protobuf field number overflow")?;
        let wire_type = (raw & 0x07) as u8;
        if field_num == 0 {
            bail!("Invalid protobuf field number 0");
        }
        Ok(Some((field_num, wire_type)))
    }

    fn read_bytes(&mut self) -> Result<&'a [u8]> {
        let len_u64 = self.read_varint()?;
        let len = usize::try_from(len_u64).context("Protobuf length exceeds address space")?;
        let end = self
            .pos
            .checked_add(len)
            .context("Protobuf slice offset overflow")?;
        let slice = self
            .data
            .get(self.pos..end)
            .context("Truncated protobuf length-delimited field")?;
        self.pos = end;
        Ok(slice)
    }

    fn read_string(&mut self) -> Result<String> {
        let bytes = self.read_bytes()?;
        let text = std::str::from_utf8(bytes).context("Invalid UTF-8 in protobuf string")?;
        Ok(text.to_string())
    }

    fn read_fixed32(&mut self) -> Result<f32> {
        let end = self
            .pos
            .checked_add(4)
            .context("Protobuf offset overflow")?;
        let bytes = self
            .data
            .get(self.pos..end)
            .context("Truncated protobuf fixed32 field")?;
        self.pos = end;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_fixed64(&mut self) -> Result<f64> {
        let end = self
            .pos
            .checked_add(8)
            .context("Protobuf offset overflow")?;
        let bytes = self
            .data
            .get(self.pos..end)
            .context("Truncated protobuf fixed64 field")?;
        self.pos = end;
        Ok(f64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn read_packed_varints(&mut self) -> Result<Vec<u64>> {
        let bytes = self.read_bytes()?;
        let mut sub = ProtoReader::new(bytes);
        let mut out = Vec::new();
        while !sub.is_eof() {
            out.push(sub.read_varint()?);
        }
        Ok(out)
    }

    fn read_packed_f32(&mut self) -> Result<Vec<f32>> {
        let bytes = self.read_bytes()?;
        if !bytes.len().is_multiple_of(4) {
            bail!(
                "Packed float32 field has invalid byte length {}",
                bytes.len()
            );
        }
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| f32::from_le_bytes(c))
            .collect())
    }

    fn read_packed_f64(&mut self) -> Result<Vec<f64>> {
        let bytes = self.read_bytes()?;
        if !bytes.len().is_multiple_of(8) {
            bail!(
                "Packed float64 field has invalid byte length {}",
                bytes.len()
            );
        }
        Ok(bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|&c| f64::from_le_bytes(c))
            .collect())
    }

    fn skip_field(&mut self, wire_type: u8) -> Result<()> {
        match wire_type {
            0 => {
                let _ = self.read_varint()?;
                Ok(())
            }
            1 => {
                let end = self
                    .pos
                    .checked_add(8)
                    .context("Protobuf offset overflow")?;
                if end > self.data.len() {
                    bail!("Truncated protobuf 64-bit field");
                }
                self.pos = end;
                Ok(())
            }
            2 => {
                let _ = self.read_bytes()?;
                Ok(())
            }
            5 => {
                let end = self
                    .pos
                    .checked_add(4)
                    .context("Protobuf offset overflow")?;
                if end > self.data.len() {
                    bail!("Truncated protobuf 32-bit field");
                }
                self.pos = end;
                Ok(())
            }
            other => bail!("Unsupported protobuf wire type {other}"),
        }
    }
}

#[derive(Debug, Clone)]
struct ParsedAttribute {
    name: String,
    f: Option<f32>,
    i: Option<i64>,
    s: Option<Vec<u8>>,
    t: Option<TensorValue>,
    floats: Vec<f32>,
    ints: Vec<i64>,
}

#[derive(Debug, Clone)]
struct ParsedNode {
    inputs: Vec<String>,
    outputs: Vec<String>,
    op_type: String,
    attrs: HashMap<String, ParsedAttribute>,
}

impl ParsedNode {
    fn attr(&self, name: &str) -> Option<&ParsedAttribute> {
        self.attrs.get(name)
    }

    fn attr_i(&self, name: &str) -> Option<i64> {
        self.attr(name).and_then(|a| a.i)
    }

    fn attr_f(&self, name: &str) -> Option<f32> {
        self.attr(name).and_then(|a| a.f)
    }

    fn attr_s(&self, name: &str) -> Option<&str> {
        self.attr(name)
            .and_then(|a| a.s.as_deref())
            .and_then(|b| std::str::from_utf8(b).ok())
    }

    fn attr_ints(&self, name: &str) -> Option<&[i64]> {
        self.attr(name)
            .filter(|a| !a.ints.is_empty())
            .map(|a| a.ints.as_slice())
    }

    fn attr_floats(&self, name: &str) -> Option<&[f32]> {
        self.attr(name)
            .filter(|a| !a.floats.is_empty())
            .map(|a| a.floats.as_slice())
    }
}

#[derive(Debug, Clone)]
struct ParsedGraph {
    nodes: Vec<ParsedNode>,
    initializers: HashMap<String, TensorValue>,
    inputs: Vec<String>,
    outputs: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct ParsedModel {
    input_name: String,
    output_name: String,
    initializers: HashMap<String, TensorValue>,
    nodes: Vec<ParsedNode>,
    last_use: HashMap<String, usize>,
    pub(super) vocab: Vec<String>,
}

pub(super) fn build_vocab_from_character_dict(dict: &str) -> Result<Vec<String>> {
    let chars: Vec<String> = dict.lines().map(ToString::to_string).collect();
    if chars.is_empty() {
        bail!("ONNX model 'character' metadata dictionary is empty");
    }
    let mut vocab = Vec::with_capacity(chars.len() + 2);
    // CTC index 0 is reserved for blank, 1..=N map dictionary lines, N+1 is space.
    vocab.push(String::new());
    vocab.extend(chars);
    vocab.push(" ".to_string());
    Ok(vocab)
}

mod parser;
pub(super) use parser::parse_onnx_model;
// ============================================================================
// Tensor Runtime & Operator Implementations
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub(super) enum TensorValue {
    F32(Vec<f32>, Vec<usize>),
    I64(Vec<i64>, Vec<usize>),
}

impl TensorValue {
    fn shape(&self) -> &[usize] {
        match self {
            Self::F32(_, s) | Self::I64(_, s) => s,
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::F32(v, _) => v.len(),
            Self::I64(v, _) => v.len(),
        }
    }

    pub(super) fn as_f32(&self) -> Result<(&[f32], &[usize])> {
        match self {
            Self::F32(v, s) => Ok((v, s)),
            Self::I64(_, _) => bail!("Expected float32 tensor, found int64 tensor"),
        }
    }

    fn as_i64(&self) -> Result<(&[i64], &[usize])> {
        match self {
            Self::I64(v, s) => Ok((v, s)),
            Self::F32(_, _) => bail!("Expected int64 tensor, found float32 tensor"),
        }
    }

    fn to_f32_vec(&self) -> Vec<f32> {
        match self {
            Self::F32(v, _) => v.clone(),
            Self::I64(v, _) => v.iter().map(|&x| x as f32).collect(),
        }
    }

    fn as_f32_cow(&self) -> Cow<'_, [f32]> {
        match self {
            Self::F32(v, _) => Cow::Borrowed(v.as_slice()),
            Self::I64(v, _) => Cow::Owned(v.iter().map(|&x| x as f32).collect()),
        }
    }

    fn first_as_f32(&self) -> Option<f32> {
        match self {
            Self::F32(v, _) => v.first().copied(),
            Self::I64(v, _) => v.first().map(|&x| x as f32),
        }
    }

    fn with_shape(&self, new_shape: Vec<usize>) -> Self {
        match self {
            Self::F32(v, _) => Self::F32(v.clone(), new_shape),
            Self::I64(v, _) => Self::I64(v.clone(), new_shape),
        }
    }
}

fn compute_strides(shape: &[usize]) -> Vec<usize> {
    let mut strides = vec![1usize; shape.len()];
    for i in (0..shape.len()).rev().skip(1) {
        strides[i] = strides[i + 1] * shape[i + 1];
    }
    strides
}

fn normalize_axis(axis: i64, rank: usize) -> Result<usize> {
    let rank_i = i64::try_from(rank).context("Tensor rank overflow")?;
    let norm = if axis < 0 { axis + rank_i } else { axis };
    if norm < 0 || norm >= rank_i {
        bail!("Axis {axis} is out of bounds for rank {rank}");
    }
    Ok(norm as usize)
}

fn broadcast_shapes(a: &[usize], b: &[usize]) -> Result<(Vec<usize>, Vec<usize>, Vec<usize>)> {
    let out_rank = a.len().max(b.len());
    let a_strides = compute_strides(a);
    let b_strides = compute_strides(b);
    let mut out_shape = vec![0usize; out_rank];
    let mut a_bcast = vec![0usize; out_rank];
    let mut b_bcast = vec![0usize; out_rank];

    for k in 0..out_rank {
        let a_idx = k.checked_sub(out_rank - a.len());
        let b_idx = k.checked_sub(out_rank - b.len());
        let da = a_idx.map_or(1, |i| a[i]);
        let db = b_idx.map_or(1, |i| b[i]);

        let out_d = if da == db {
            da
        } else if da == 1 {
            db
        } else if db == 1 {
            da
        } else {
            bail!("Incompatible broadcast shapes {a:?} and {b:?} at axis {k}");
        };
        out_shape[k] = out_d;
        a_bcast[k] = match a_idx {
            Some(i) if da == out_d && da != 1 => a_strides[i],
            _ => 0,
        };
        b_bcast[k] = match b_idx {
            Some(i) if db == out_d && db != 1 => b_strides[i],
            _ => 0,
        };
    }

    Ok((out_shape, a_bcast, b_bcast))
}

#[derive(Clone, Copy)]
enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

fn checked_tensor_numel(dims: &[usize], op_name: &str) -> Result<usize> {
    let mut numel: usize = 1;
    for &d in dims {
        numel = numel
            .checked_mul(d)
            .with_context(|| format!("{op_name} tensor element count overflow"))?;
    }
    anyhow::ensure!(
        numel <= MAX_TENSOR_ELEMENTS,
        "{op_name} tensor element count {numel} exceeds maximum {MAX_TENSOR_ELEMENTS}"
    );
    Ok(numel)
}

fn eval_binary(a: &TensorValue, b: &TensorValue, op: BinaryOp) -> Result<TensorValue> {
    if let (TensorValue::I64(av, ashape), TensorValue::I64(bv, bshape)) = (a, b) {
        return eval_binary_i64(av, ashape, bv, bshape, op);
    }
    let a_cow = a.as_f32_cow();
    let b_cow = b.as_f32_cow();
    eval_binary_f32(&a_cow, a.shape(), &b_cow, b.shape(), op)
}

fn apply_f32_op(x: f32, y: f32, op: BinaryOp) -> f32 {
    match op {
        BinaryOp::Add => x + y,
        BinaryOp::Sub => x - y,
        BinaryOp::Mul => x * y,
        BinaryOp::Div => x / y,
        BinaryOp::Pow => x.powf(y),
    }
}

fn eval_binary_f32(
    a: &[f32],
    a_shape: &[usize],
    b: &[f32],
    b_shape: &[usize],
    op: BinaryOp,
) -> Result<TensorValue> {
    if a_shape == b_shape {
        let out = a
            .iter()
            .zip(b.iter())
            .map(|(&x, &y)| apply_f32_op(x, y, op))
            .collect();
        return Ok(TensorValue::F32(out, a_shape.to_vec()));
    }
    let (out_shape, a_strides, b_strides) = broadcast_shapes(a_shape, b_shape)?;
    let total: usize = out_shape.iter().product();
    if total == 0 {
        return Ok(TensorValue::F32(Vec::new(), out_shape));
    }
    if b.len() == 1 && a.len() == total {
        let y = b[0];
        let out = a.iter().map(|&x| apply_f32_op(x, y, op)).collect();
        return Ok(TensorValue::F32(out, out_shape));
    }
    if a.len() == 1 && b.len() == total {
        let x = a[0];
        let out = b.iter().map(|&y| apply_f32_op(x, y, op)).collect();
        return Ok(TensorValue::F32(out, out_shape));
    }
    let rank = out_shape.len();
    let mut coords = vec![0usize; rank];
    let mut out = Vec::with_capacity(total);
    let mut a_off = 0usize;
    let mut b_off = 0usize;

    for _ in 0..total {
        let x = *a.get(a_off).context("Broadcast LHS index out of bounds")?;
        let y = *b.get(b_off).context("Broadcast RHS index out of bounds")?;
        out.push(apply_f32_op(x, y, op));

        for axis in (0..rank).rev() {
            coords[axis] += 1;
            a_off += a_strides[axis];
            b_off += b_strides[axis];
            if coords[axis] < out_shape[axis] {
                break;
            }
            a_off -= coords[axis] * a_strides[axis];
            b_off -= coords[axis] * b_strides[axis];
            coords[axis] = 0;
        }
    }

    Ok(TensorValue::F32(out, out_shape))
}

fn apply_i64_op(x: i64, y: i64, op: BinaryOp) -> Result<i64> {
    match op {
        BinaryOp::Add => Ok(x.wrapping_add(y)),
        BinaryOp::Sub => Ok(x.wrapping_sub(y)),
        BinaryOp::Mul => Ok(x.wrapping_mul(y)),
        BinaryOp::Div => {
            if y == 0 {
                bail!("Integer division by zero in ONNX graph");
            }
            Ok(x.wrapping_div(y))
        }
        BinaryOp::Pow => {
            let exp = u32::try_from(y).context("Negative or overflowing integer Pow exponent")?;
            Ok(x.wrapping_pow(exp))
        }
    }
}

fn eval_binary_i64(
    a: &[i64],
    a_shape: &[usize],
    b: &[i64],
    b_shape: &[usize],
    op: BinaryOp,
) -> Result<TensorValue> {
    let (out_shape, a_strides, b_strides) = broadcast_shapes(a_shape, b_shape)?;
    let total: usize = out_shape.iter().product();
    if total == 0 {
        return Ok(TensorValue::I64(Vec::new(), out_shape));
    }
    let rank = out_shape.len();
    let mut coords = vec![0usize; rank];
    let mut out = Vec::with_capacity(total);
    let mut a_off = 0usize;
    let mut b_off = 0usize;

    for _ in 0..total {
        let x = *a.get(a_off).context("Broadcast LHS index out of bounds")?;
        let y = *b.get(b_off).context("Broadcast RHS index out of bounds")?;
        out.push(apply_i64_op(x, y, op)?);

        for axis in (0..rank).rev() {
            coords[axis] += 1;
            a_off += a_strides[axis];
            b_off += b_strides[axis];
            if coords[axis] < out_shape[axis] {
                break;
            }
            a_off -= coords[axis] * a_strides[axis];
            b_off -= coords[axis] * b_strides[axis];
            coords[axis] = 0;
        }
    }

    Ok(TensorValue::I64(out, out_shape))
}

fn map_f32(t: &TensorValue, f: impl Fn(f32) -> f32) -> Result<TensorValue> {
    let (data, shape) = t.as_f32()?;
    Ok(TensorValue::F32(
        data.iter().map(|&x| f(x)).collect(),
        shape.to_vec(),
    ))
}

mod numeric;
use numeric::*;
mod shape;
use shape::*;
fn erf_approx(x: f32) -> f32 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152) * t) + 1.421_413_7) * t - 0.284_496_74) * t
            + 0.254_829_6)
            * t
            * (-ax * ax).exp();
    sign * y
}

fn eval_node(
    node: &ParsedNode,
    values: &HashMap<String, TensorValue>,
    initializers: &HashMap<String, TensorValue>,
) -> Result<Vec<TensorValue>> {
    let get_in = |idx: usize| -> Result<&TensorValue> {
        let name = node
            .inputs
            .get(idx)
            .filter(|n| !n.is_empty())
            .with_context(|| format!("Node '{}' missing required input {idx}", node.op_type))?;
        values
            .get(name)
            .or_else(|| initializers.get(name))
            .with_context(|| format!("Missing tensor '{name}' for node '{}'", node.op_type))
    };
    let get_opt = |idx: usize| -> Result<Option<&TensorValue>> {
        let Some(name) = node.inputs.get(idx).filter(|n| !n.is_empty()) else {
            return Ok(None);
        };
        let val = values
            .get(name)
            .or_else(|| initializers.get(name))
            .with_context(|| format!("Missing optional tensor '{name}' for '{}'", node.op_type))?;
        Ok(Some(val))
    };

    let single = match node.op_type.as_str() {
        "Constant" => {
            if let Some(t) = node.attr("value").and_then(|a| a.t.as_ref()) {
                t.clone()
            } else if let Some(f) = node.attr_f("value_float") {
                TensorValue::F32(vec![f], Vec::new())
            } else if let Some(fs) = node.attr_floats("value_floats") {
                TensorValue::F32(fs.to_vec(), vec![fs.len()])
            } else if let Some(i) = node.attr_i("value_int") {
                TensorValue::I64(vec![i], Vec::new())
            } else if let Some(is) = node.attr_ints("value_ints") {
                TensorValue::I64(is.to_vec(), vec![is.len()])
            } else {
                bail!("Constant node missing value attribute");
            }
        }
        "Identity" | "Dropout" => get_in(0)?.clone(),
        "Shape" => {
            let s = get_in(0)?.shape();
            let rank_i = s.len() as i64;
            let start = node
                .attr_i("start")
                .map(|v| (if v < 0 { v + rank_i } else { v }).clamp(0, rank_i) as usize)
                .unwrap_or(0);
            let end = node
                .attr_i("end")
                .map(|v| (if v < 0 { v + rank_i } else { v }).clamp(0, rank_i) as usize)
                .unwrap_or(s.len())
                .max(start);
            let dims: Vec<i64> = s[start..end].iter().map(|&d| d as i64).collect();
            let len = dims.len();
            TensorValue::I64(dims, vec![len])
        }
        "Cast" => {
            let x = get_in(0)?;
            let to = node.attr_i("to").context("Cast missing 'to' attribute")?;
            match to {
                1 | 10 | 11 => TensorValue::F32(x.to_f32_vec(), x.shape().to_vec()),
                6 | 7 => match x {
                    TensorValue::F32(v, s) => {
                        TensorValue::I64(v.iter().map(|&f| f as i64).collect(), s.clone())
                    }
                    TensorValue::I64(_, _) => x.clone(),
                },
                9 => match x {
                    TensorValue::F32(v, s) => TensorValue::I64(
                        v.iter().map(|&f| i64::from(f != 0.0)).collect(),
                        s.clone(),
                    ),
                    TensorValue::I64(v, s) => {
                        TensorValue::I64(v.iter().map(|&i| i64::from(i != 0)).collect(), s.clone())
                    }
                },
                other => bail!("Unsupported Cast target type {other}"),
            }
        }
        "Conv" => eval_conv(get_in(0)?, get_in(1)?, get_opt(2)?, node)?,
        "BatchNormalization" => eval_batch_norm(
            get_in(0)?,
            get_in(1)?,
            get_in(2)?,
            get_in(3)?,
            get_in(4)?,
            node,
        )?,
        "AveragePool" => eval_pool2d(get_in(0)?, node, PoolKind::Average)?,
        "MaxPool" => eval_pool2d(get_in(0)?, node, PoolKind::Max)?,
        "GlobalAveragePool" => eval_global_average_pool(get_in(0)?)?,
        "MatMul" => eval_matmul(get_in(0)?, get_in(1)?)?,
        "Gemm" => eval_gemm(get_in(0)?, get_in(1)?, get_opt(2)?, node)?,
        "Add" => eval_binary(get_in(0)?, get_in(1)?, BinaryOp::Add)?,
        "Sub" => eval_binary(get_in(0)?, get_in(1)?, BinaryOp::Sub)?,
        "Mul" => eval_binary(get_in(0)?, get_in(1)?, BinaryOp::Mul)?,
        "Div" => eval_binary(get_in(0)?, get_in(1)?, BinaryOp::Div)?,
        "Pow" => eval_binary(get_in(0)?, get_in(1)?, BinaryOp::Pow)?,
        "Sqrt" => map_f32(get_in(0)?, f32::sqrt)?,
        "Relu" => map_f32(get_in(0)?, |x| x.max(0.0))?,
        "Sigmoid" => map_f32(get_in(0)?, |x| 1.0 / (1.0 + (-x).exp()))?,
        "Tanh" => map_f32(get_in(0)?, f32::tanh)?,
        "Exp" => map_f32(get_in(0)?, f32::exp)?,
        "Neg" => match get_in(0)? {
            TensorValue::F32(v, s) => TensorValue::F32(v.iter().map(|&x| -x).collect(), s.clone()),
            TensorValue::I64(v, s) => {
                TensorValue::I64(v.iter().map(|&x| x.wrapping_neg()).collect(), s.clone())
            }
        },
        "Abs" => match get_in(0)? {
            TensorValue::F32(v, s) => {
                TensorValue::F32(v.iter().map(|&x| x.abs()).collect(), s.clone())
            }
            TensorValue::I64(v, s) => {
                TensorValue::I64(v.iter().map(|&x| x.wrapping_abs()).collect(), s.clone())
            }
        },
        "Floor" => map_f32(get_in(0)?, f32::floor)?,
        "Ceil" => map_f32(get_in(0)?, f32::ceil)?,
        "Erf" => map_f32(get_in(0)?, erf_approx)?,
        "Swish" | "Silu" => map_f32(get_in(0)?, |x| x / (1.0 + (-x).exp()))?,
        "Clip" => {
            let x = get_in(0)?;
            let min_v = get_opt(1)?
                .and_then(TensorValue::first_as_f32)
                .or_else(|| node.attr_f("min"))
                .unwrap_or(f32::NEG_INFINITY);
            let max_v = get_opt(2)?
                .and_then(TensorValue::first_as_f32)
                .or_else(|| node.attr_f("max"))
                .unwrap_or(f32::INFINITY);
            anyhow::ensure!(
                !min_v.is_nan() && !max_v.is_nan() && min_v <= max_v,
                "Invalid Clip bounds: min={min_v}, max={max_v}"
            );
            map_f32(x, |v| v.clamp(min_v, max_v))?
        }
        "HardSigmoid" => {
            let alpha = node.attr_f("alpha").unwrap_or(0.2);
            let beta = node.attr_f("beta").unwrap_or(0.5);
            map_f32(get_in(0)?, |x| (alpha * x + beta).clamp(0.0, 1.0))?
        }
        "HardSwish" => map_f32(get_in(0)?, |x| x * ((x / 6.0 + 0.5).clamp(0.0, 1.0)))?,
        "Softmax" => eval_softmax(get_in(0)?, node)?,
        "ReduceMean" => eval_reduce_mean(get_in(0)?, get_opt(1)?, node)?,
        "LayerNormalization" => eval_layer_norm(get_in(0)?, get_in(1)?, get_opt(2)?, node)?,
        "Transpose" => eval_transpose(get_in(0)?, node)?,
        "Reshape" => eval_reshape(get_in(0)?, get_in(1)?, node)?,
        "Flatten" => {
            let x = get_in(0)?;
            let xs = x.shape();
            let axis = normalize_axis(node.attr_i("axis").unwrap_or(1), xs.len() + 1)?;
            let d0: usize = xs[..axis].iter().product();
            let d1: usize = xs[axis..].iter().product();
            x.with_shape(vec![d0, d1])
        }
        "Squeeze" => eval_squeeze(get_in(0)?, get_opt(1)?, node)?,
        "Unsqueeze" => eval_unsqueeze(get_in(0)?, get_opt(1)?, node)?,
        "Slice" => eval_slice(
            get_in(0)?,
            get_opt(1)?,
            get_opt(2)?,
            get_opt(3)?,
            get_opt(4)?,
            node,
        )?,
        "Concat" => {
            let mut inputs = Vec::with_capacity(node.inputs.len());
            for idx in 0..node.inputs.len() {
                inputs.push(get_in(idx)?);
            }
            eval_concat(&inputs, node)?
        }
        "Gather" => eval_gather(get_in(0)?, get_in(1)?, node)?,
        "Split" => return eval_split(get_in(0)?, get_opt(1)?, node),
        "Expand" => eval_expand(get_in(0)?, get_in(1)?)?,
        "Pad" => eval_pad(get_in(0)?, get_opt(1)?, get_opt(2)?, node)?,
        "ConstantOfShape" => {
            let (raw_shape, _) = get_in(0)?.as_i64()?;
            let shape: Vec<usize> = raw_shape
                .iter()
                .map(|&d| usize::try_from(d).context("Negative ConstantOfShape dim"))
                .collect::<Result<_>>()?;
            let numel = checked_tensor_numel(&shape, "ConstantOfShape")?;
            match node.attr("value").and_then(|a| a.t.as_ref()) {
                Some(TensorValue::I64(v, _)) => {
                    let fill = v.first().copied().unwrap_or(0);
                    TensorValue::I64(vec![fill; numel], shape)
                }
                Some(TensorValue::F32(v, _)) => {
                    let fill = v.first().copied().unwrap_or(0.0);
                    TensorValue::F32(vec![fill; numel], shape)
                }
                None => TensorValue::F32(vec![0.0; numel], shape),
            }
        }
        other => bail!("Unsupported ONNX operator '{other}'"),
    };

    Ok(vec![single])
}

pub(super) fn run_graph(
    model: &ParsedModel,
    input: TensorValue,
    cancel: &CancellationToken,
) -> Result<TensorValue> {
    let mut values: HashMap<String, TensorValue> = HashMap::with_capacity(model.nodes.len() + 1);
    values.insert(model.input_name.clone(), input);

    for (idx, node) in model.nodes.iter().enumerate() {
        if idx.is_multiple_of(16) && cancel.is_cancelled() {
            bail!("OCR cancelled by user");
        }
        let outputs = eval_node(node, &values, &model.initializers)?;
        for (out_name, out_val) in node.outputs.iter().zip(outputs) {
            if !out_name.is_empty() {
                values.insert(out_name.clone(), out_val);
            }
        }
        for inp_name in &node.inputs {
            if !inp_name.is_empty() && model.last_use.get(inp_name) == Some(&idx) {
                values.remove(inp_name);
            }
        }
    }

    values
        .remove(&model.output_name)
        .or_else(|| model.initializers.get(&model.output_name).cloned())
        .with_context(|| format!("Graph did not produce output '{}'", model.output_name))
}

#[cfg(test)]
mod tests;
