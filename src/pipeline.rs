use crate::{
    config::Config,
    format::{
        DocumentFormat, FormatError, MAX_OCR_PAGES, TextEncoding, detect, pdf, plain, structured,
    },
    llm::OpenAiCompatibleClient,
    masking::{self, Counts},
    ocr::OcrClient,
    text::chunk_ends,
};
use std::time::Duration;

pub struct Document {
    pub format: DocumentFormat,
    pub encoding: &'static str,
    pub text: String,
}

pub struct Masked {
    pub text: String,
    pub counts: Counts,
    pub chunks: usize,
}

pub async fn extract(
    config: &Config,
    filename: &str,
    bytes: Vec<u8>,
    encoding: Option<TextEncoding>,
) -> Result<Document, String> {
    config.validate().map_err(|e| e.to_string())?;
    if bytes.len() > config.max_input_bytes {
        return Err("Input exceeds MAX_INPUT_BYTES".into());
    }
    let (format, text) = match detect::classify(&bytes, filename).map_err(|e| e.to_string())? {
        detect::Input::Text(format) => {
            let (text, encoding) = plain::decode(&bytes, encoding, &config.default_regions)
                .map_err(|e| e.to_string())?;
            return Ok(Document {
                format,
                encoding,
                text,
            });
        }
        detect::Input::Image(format)
        | detect::Input::Package(Some(format @ DocumentFormat::Pdf)) => {
            let result = if format == DocumentFormat::Pdf {
                let bin = config
                    .pdf_worker_bin
                    .as_deref()
                    .ok_or("Set pdf_worker_bin to the masking executable")?;
                pdf::extract_via_worker(
                    &bytes,
                    bin,
                    Duration::from_secs(config.pdf_worker_timeout_secs),
                )
                .await
            } else {
                Err(FormatError::OcrRequired(1))
            };
            let text = match result {
                Ok(text) => text,
                Err(FormatError::OcrRequired(pages @ 1..=MAX_OCR_PAGES)) if config.ocr_enabled => {
                    OcrClient::new(config)
                        .map_err(|_| "OCR client unavailable")?
                        .extract(format, bytes, pages)
                        .await?
                }
                Err(error) => return Err(error.to_string()),
            };
            (format, text)
        }
        detect::Input::Package(hint) => {
            tokio::task::spawn_blocking(move || detect::extract(&bytes, hint))
                .await
                .map_err(|_| "Document extraction stopped")?
                .map_err(|e| e.to_string())?
        }
    };
    Ok(Document {
        format,
        encoding: "utf-8",
        text,
    })
}

pub async fn mask(config: &Config, document: Document) -> Result<Masked, String> {
    use DocumentFormat::*;
    config.validate().map_err(|e| e.to_string())?;
    let model = OpenAiCompatibleClient::new(config).map_err(|_| "Model client unavailable")?;
    let max = config.chunk_max_chars;
    let regions = &config.default_regions;
    let mut chunks = 0;
    let (text, counts) = if matches!(document.format, Json | Xml | Csv | Tsv) {
        structured::mask(
            document.format,
            document.text,
            max,
            regions,
            &model,
            |_, total| chunks = total,
        )
        .await?
    } else {
        let ends = chunk_ends(&document.text, max);
        chunks = ends.len();
        masking::mask(&document.text, &ends, regions, &model, || {})
            .await
            .map_err(|e| e.to_string())?
    };
    Ok(Masked {
        text,
        counts,
        chunks,
    })
}
