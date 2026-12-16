use super::*;
pub(super) fn ctc_greedy_decode_indices(indices: &[usize], vocab: &[String]) -> String {
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for &idx in indices {
        if prev != Some(idx)
            && idx != 0
            && let Some(tok) = vocab.get(idx)
        {
            out.push_str(tok);
        }
        prev = Some(idx);
    }
    out.trim().to_string()
}

pub(super) fn decode_scores(data: &[f32], shape: &[usize], vocab: &[String]) -> Result<String> {
    let (timesteps, vocab_size) = match shape {
        [1, t, v] => (*t, *v),
        [t, v] => (*t, *v),
        _ => bail!("Unexpected CTC output tensor shape {shape:?}"),
    };
    if timesteps == 0 || vocab_size == 0 {
        return Ok(String::new());
    }
    anyhow::ensure!(
        data.len() == timesteps * vocab_size,
        "CTC logits length {} != {timesteps}*{vocab_size}",
        data.len()
    );

    let mut indices = Vec::with_capacity(timesteps);
    for step in data.chunks_exact(vocab_size) {
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (idx, &val) in step.iter().enumerate() {
            if val > best_val {
                best_val = val;
                best_idx = idx;
            }
        }
        indices.push(best_idx);
    }

    Ok(ctc_greedy_decode_indices(&indices, vocab))
}
