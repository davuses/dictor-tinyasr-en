use std::io::Read;

use flate2::read::GzDecoder;

const EN_RU_UK_TZF_GZ: &[u8] = include_bytes!("../../assets/models/en-ru-uk.tzf.gz");
const SILERO_VAD_ONNX_GZ: &[u8] = include_bytes!("../../assets/models/silero_vad.onnx.gz");

pub struct EmbeddedModelBytes {
    pub asr: Vec<u8>,
    pub vad: Vec<u8>,
}

/// Распаковывает встроенные `.gz` модели в память (полностью офлайн).
pub fn decompress_embedded_models() -> Result<EmbeddedModelBytes, String> {
    let asr = gunzip(EN_RU_UK_TZF_GZ, "en-ru-uk.tzf.gz")?;
    let vad = gunzip(SILERO_VAD_ONNX_GZ, "silero_vad.onnx.gz")?;
    Ok(EmbeddedModelBytes { asr, vad })
}

#[cfg(windows)]
pub(super) fn chinese_models() -> Result<EmbeddedModelBytes, String> {
    Ok(EmbeddedModelBytes {
        asr: gunzip(include_bytes!("../../assets/models/zh.tzf.gz"), "zh.tzf.gz")?,
        vad: gunzip(SILERO_VAD_ONNX_GZ, "silero_vad.onnx.gz")?,
    })
}

fn gunzip(compressed: &[u8], label: &str) -> Result<Vec<u8>, String> {
    let mut decoder = GzDecoder::new(compressed);
    let mut out = Vec::with_capacity(compressed.len().saturating_mul(2));
    decoder
        .read_to_end(&mut out)
        .map_err(|e| format!("Could not unpack the embedded {label} model: {e}"))?;
    Ok(out)
}
