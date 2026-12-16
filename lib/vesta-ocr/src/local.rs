//! Pure-Rust offline ONNX executor and PaddleOCR CTC subtitle recognizer.

use crate::backend::OcrBackend;
use crate::bitmap::{BitmapSubtitleCue, decode_png_to_rgba};
use crate::model;
use anyhow::{Context as _, Result, bail};
use std::borrow::Cow;
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const TARGET_LINE_HEIGHT: usize = 48;
const MIN_LINE_WIDTH: f32 = 48.0;
const MAX_LINE_WIDTH: f32 = 960.0;
const MAX_VERTICAL_GAP_PX: usize = 3;
const MIN_LINE_HEIGHT_PX: usize = 6;
const LINE_PAD_PX: usize = 2;
const MAX_TENSOR_ELEMENTS: usize = 64 * 1024 * 1024;

mod compatibility;
mod decoding;
mod preprocessing;
mod tract;
use compatibility::{
    ParsedModel, TensorValue, build_vocab_from_character_dict, parse_onnx_model, run_graph,
};
use decoding::decode_scores;
use preprocessing::{estimate_background_rgb, preprocess_line_strip, segment_text_lines};

#[derive(Debug)]
enum Runtime {
    Tract(tract::PaddlePlan),
    Compatible(ParsedModel),
}

/// Pure-Rust offline OCR backend powered by PaddleOCR CTC ONNX models.
#[derive(Debug, Clone)]
pub struct LocalOcrBackend {
    model: Arc<Runtime>,
}

impl LocalOcrBackend {
    /// Loads a cataloged local OCR model from the local cache directory.
    pub fn from_model_id(model_id: &str) -> Result<Self> {
        let path = model::model_file_path(model_id)?;
        if !path.is_file() {
            bail!(
                "Local OCR model '{model_id}' is not downloaded (expected at {}). Download it before running local OCR.",
                path.display()
            );
        }
        Self::from_path(&path)
    }

    /// Loads an ONNX PaddleOCR recognition model from a file on disk.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .with_context(|| format!("Failed to read ONNX OCR model from {}", path.display()))?;
        // Cache only known exports. A replaced or deleted file must never hit by path.
        if let Some(key) = tract::verified_digest(&bytes) {
            static PLANS: vesta_resources::ModelCache<[u8; 32], Runtime> =
                vesta_resources::ModelCache::new(std::time::Duration::from_secs(120));
            let model = PLANS.load(key, false, || {
                tract::PaddlePlan::load(&bytes)
                    .map(Runtime::Tract)
                    .context("Preparing Tract OCR plan")
            })?;
            return Ok(Self { model });
        }
        Ok(Self {
            model: Arc::new(Runtime::Compatible(parse_onnx_model(&bytes)?)),
        })
    }

    /// Parses an ONNX PaddleOCR recognition model directly from memory.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let parsed = if tract::verified_digest(bytes).is_some() {
            Runtime::Tract(tract::PaddlePlan::load(bytes).context("Preparing Tract OCR plan")?)
        } else {
            Runtime::Compatible(parse_onnx_model(bytes)?)
        };
        Ok(Self {
            model: Arc::new(parsed),
        })
    }

    /// Returns the loaded CTC character vocabulary (`[blank, chars..., " "]`).
    #[cfg(test)]
    pub(crate) fn vocab(&self) -> &[String] {
        match &*self.model {
            Runtime::Tract(m) => &m.vocab,
            Runtime::Compatible(m) => &m.vocab,
        }
    }

    fn recognize_cue_sync(
        model: &Runtime,
        png_bytes: &[u8],
        cancel: &CancellationToken,
    ) -> Result<String> {
        anyhow::ensure!(!cancel.is_cancelled(), "OCR cancelled by user");

        let (rgba, w_u32, h_u32) = decode_png_to_rgba(png_bytes)?;
        let width = w_u32 as usize;
        let height = h_u32 as usize;
        if width == 0 || height == 0 {
            return Ok(String::new());
        }

        let bg = estimate_background_rgb(&rgba, width, height);
        let line_boxes = segment_text_lines(&rgba, width, height, bg);
        if line_boxes.is_empty() {
            return Ok(String::new());
        }

        let mut recognized_lines = Vec::with_capacity(line_boxes.len());
        for line_box in line_boxes {
            anyhow::ensure!(!cancel.is_cancelled(), "OCR cancelled by user");
            let input_tensor = preprocess_line_strip(&rgba, width, bg, line_box);
            let decoded = match model {
                Runtime::Tract(plan) => plan.recognize(&input_tensor)?,
                Runtime::Compatible(m) => {
                    let output = run_graph(m, input_tensor, cancel)?;
                    let (data, shape) = output.as_f32()?;
                    decode_scores(data, shape, &m.vocab)?
                }
            };
            anyhow::ensure!(!cancel.is_cancelled(), "OCR cancelled by user");
            let trimmed = decoded.trim();
            if !trimmed.is_empty() {
                recognized_lines.push(trimmed.to_string());
            }
        }

        Ok(recognized_lines.join("\n"))
    }
}

impl OcrBackend for LocalOcrBackend {
    fn recognize_cue<'a>(
        &'a self,
        cue: &'a BitmapSubtitleCue,
        _language_hint: Option<&'a str>,
        cancel: &'a CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
        Box::pin(async move {
            anyhow::ensure!(!cancel.is_cancelled(), "OCR cancelled by user");
            let permit = vesta_resources::Pool::Inference
                .acquire(1, Some(cancel))
                .await?;
            let model = self.model.clone();
            let png_bytes = cue.png_bytes.clone();
            let token = cancel.clone();
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                Self::recognize_cue_sync(&model, &png_bytes, &token)
            })
            .await
            .context("Local OCR worker task failed")?
        })
    }

    fn recommended_concurrency(&self) -> usize {
        vesta_resources::capacity().min(4)
    }
}
