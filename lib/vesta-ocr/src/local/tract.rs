//! One shared, width-polymorphic plan for the verified PP-OCRv4 exports.
use super::{TARGET_LINE_HEIGHT, TensorValue, build_vocab_from_character_dict, decode_scores};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use tract_onnx::prelude::*;

pub(super) struct PaddlePlan {
    plan: std::sync::Arc<TypedRunnableModel>,
    pub(super) vocab: Vec<String>,
}

impl std::fmt::Debug for PaddlePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaddlePlan")
            .field("classes", &self.vocab.len())
            .finish_non_exhaustive()
    }
}

// These rewrites are specific to two ONNX exports. Never infer compatibility
// from a file name or apply them to an arbitrary user-supplied graph.
pub(super) fn verified_digest(bytes: &[u8]) -> Option<[u8; 32]> {
    use std::fmt::Write;
    let mut digest = String::with_capacity(64);
    let key: [u8; 32] = Sha256::digest(bytes).into();
    for byte in key {
        let _ = write!(digest, "{byte:02x}");
    }
    matches!(
        digest.as_str(),
        "48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b"
            | "e8770c967605983d1570cdf5352041dfb68fa0c21664f49f47b155abd3e0e318"
    )
    .then_some(key)
}

impl PaddlePlan {
    pub(super) fn load(bytes: &[u8]) -> Result<Self> {
        let onnx = tract_onnx::onnx();
        let proto = onnx.proto_model_for_read(&mut &bytes[..])?;
        let dict = proto
            .metadata_props
            .iter()
            .find(|p| p.key == "character")
            .context("Missing CTC character dictionary")?;
        let vocab = build_vocab_from_character_dict(&dict.value)?;
        let mut model = onnx.model_for_proto_model(&proto)?;
        let steps = model.symbols.sym("steps");
        model.set_input_fact(
            0,
            f32::fact(tvec!(
                1.to_dim(),
                3.to_dim(),
                TARGET_LINE_HEIGHT.to_dim(),
                steps.to_dim() * 8
            ))
            .into(),
        )?;

        // The exporter computes T from Shape/Gather. Express T as ONNX's
        // inferred dimension instead, preserving the original pixels and T.
        let mut replaced = 0;
        for i in 0..model.nodes().len() {
            let node = model.node(i);
            let shape: &[i64] = match node.name.trim_start_matches("p2o.") {
                "Reshape.67" | "Reshape.73" => &[0, -1, 3, 8, 15],
                "Reshape.68" | "Reshape.74" => &[0, -1, 120],
                "Reshape.79" => &[0, 1, -1, 120],
                _ => continue,
            };
            ensure!(
                node.op.name() == "Reshape" && node.inputs.len() == 2,
                "Unexpected OCR reshape node"
            );
            let c = model.add_const(format!("vesta_shape_{i}"), tensor1(shape))?;
            model.add_edge(c, InletId::new(i, 1))?;
            replaced += 1;
        }
        ensure!(replaced == 5, "Unexpected PP-OCRv4 graph layout");
        let plan = model.into_optimized()?.into_runnable()?;
        Ok(Self { plan, vocab })
    }

    pub(super) fn recognize(&self, input: &TensorValue) -> Result<String> {
        let (data, shape) = input.as_f32()?;
        let output = self
            .plan
            .run(tvec!(Tensor::from_shape(shape, data)?.into()))?;
        let scores = output.first().context("Missing Tract OCR scores")?;
        ensure!(
            scores.shape().last() == Some(&self.vocab.len()),
            "Unexpected OCR vocabulary size"
        );
        decode_scores(
            scores.try_as_plain_ram()?.as_slice::<f32>()?,
            scores.shape(),
            &self.vocab,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::{LocalOcrBackend, Runtime, parse_onnx_model};
    use std::time::Instant;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn one_plan_decodes_variable_length_scores_and_checks_the_dictionary() -> Result<()> {
        // Pass synthetic scores through Tract without downloading model weights.
        let mut graph = TypedModel::default();
        let steps = graph.symbols.sym("steps");
        let input = graph.add_source(
            "scores",
            f32::fact(tvec!(1.to_dim(), steps.to_dim(), 3.to_dim())),
        )?;
        graph.select_output_outlets(&[input])?;
        let mut model = PaddlePlan {
            plan: graph.into_runnable()?,
            vocab: build_vocab_from_character_dict("A")?,
        };
        let row = [0., 1., 0.];
        for count in [1, 120, 6] {
            let input = TensorValue::F32(row.repeat(count), vec![1, count, 3]);
            assert_eq!(model.recognize(&input)?, "A");
        }
        model.vocab.pop();
        let input = TensorValue::F32(row.to_vec(), vec![1, 1, 3]);
        assert!(model.recognize(&input).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires VESTA_TEST_ONNX pointing to a verified local model"]
    fn measure_model_reuse() -> Result<()> {
        use std::sync::Arc;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("model.onnx");
        std::fs::copy(std::env::var("VESTA_TEST_ONNX")?, &path)?;
        let start = Instant::now();
        let first = LocalOcrBackend::from_path(&path)?;
        let cold = start.elapsed();
        let start = Instant::now();
        let second = LocalOcrBackend::from_path(&path)?;
        eprintln!("OCR cold {cold:?}, warm {:?}", start.elapsed());
        assert!(Arc::ptr_eq(&first.model, &second.model));
        std::fs::write(&path, b"not a model")?;
        assert!(LocalOcrBackend::from_path(&path).is_err());
        std::fs::remove_file(&path)?;
        assert!(LocalOcrBackend::from_path(&path).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires a catalog ONNX model and local subtitle PNGs"]
    fn compare_catalog_model() -> Result<()> {
        let bytes = std::fs::read(std::env::var("VESTA_TEST_ONNX")?)?;
        let mut files = std::fs::read_dir(std::env::var("VESTA_TEST_CUES")?)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        files.retain(|p| p.extension().is_some_and(|x| x == "png"));
        files.sort();
        ensure!(!files.is_empty(), "Expected at least one PNG");
        let start = Instant::now();
        let backend = LocalOcrBackend::from_bytes(&bytes)?;
        ensure!(
            matches!(&*backend.model, Runtime::Tract(_)),
            "Unknown model digest"
        );
        eprintln!("Tract setup {:?}", start.elapsed());
        let start = Instant::now();
        let reference = Runtime::Compatible(parse_onnx_model(&bytes)?);
        eprintln!("Reference setup {:?}", start.elapsed());
        let cancel = CancellationToken::new();
        let mut totals = [std::time::Duration::ZERO; 2];
        for path in &files {
            let png = std::fs::read(path)?;
            let mut run = |i, model: &Runtime| -> Result<String> {
                let start = Instant::now();
                let text = LocalOcrBackend::recognize_cue_sync(model, &png, &cancel)?;
                totals[i] += start.elapsed();
                Ok(text)
            };
            let expected = run(0, &reference)?;
            let actual = run(1, &backend.model)?;
            assert_eq!(actual, expected, "OCR mismatch for {}", path.display());
        }
        eprintln!(
            "{} cues: reference {:?}, Tract {:?}",
            files.len(),
            totals[0],
            totals[1]
        );
        Ok(())
    }
}
