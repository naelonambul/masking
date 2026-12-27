use crate::{
    Counts, Entity,
    config::Config,
    format::{DocumentFormat, TextEncoding, detect, pdf, plain, structured},
    masking,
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
}

pub fn extract(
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
        detect::Input::Package(Some(DocumentFormat::Pdf)) => {
            let bin = config
                .pdf_worker_bin
                .as_deref()
                .ok_or("Set pdf_worker_bin to the masking executable")?;
            let text = pdf::extract_via_worker(
                &bytes,
                bin,
                Duration::from_secs(config.pdf_worker_timeout_secs),
            )
            .map_err(|e| e.to_string())?;
            (DocumentFormat::Pdf, text)
        }
        detect::Input::Package(hint) => detect::extract(&bytes, hint).map_err(|e| e.to_string())?,
    };
    Ok(Document {
        format,
        encoding: "utf-8",
        text,
    })
}

pub fn mask(config: &Config, document: Document, entities: &[Entity]) -> Result<Masked, String> {
    use DocumentFormat::*;
    config.validate().map_err(|e| e.to_string())?;
    let regions = &config.default_regions;
    let (text, counts) = match document.format {
        Json | Xml | Csv | Tsv => {
            structured::mask(document.format, &document.text, regions, entities)?
        }
        _ => masking::mask(&document.text, regions, entities)?,
    };
    Ok(Masked { text, counts })
}
