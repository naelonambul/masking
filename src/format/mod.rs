pub(crate) mod detect;
mod email;
mod grid;
mod hwpx;
mod limits;
mod odf;
mod ofd;
mod office;
mod ooxml;
mod package;
pub mod pdf;
pub(crate) mod plain;
mod slides;
pub(crate) mod structured;
mod xml;

use serde::Serialize;
use thiserror::Error;

pub(crate) const MAX_OCR_PAGES: usize = 20;
pub(crate) const MAX_EXTRACTED_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentFormat {
    #[serde(rename = "txt")]
    PlainText,
    #[serde(rename = "md")]
    Markdown,
    Csv,
    Tsv,
    Json,
    Xml,
    Yaml,
    Docx,
    Hwpx,
    Odt,
    Xlsx,
    Ods,
    Pptx,
    Odp,
    Eml,
    Ofd,
    Pdf,
    Png,
    Jpeg,
    Webp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    #[serde(rename = "txt")]
    PlainText,
    #[serde(rename = "md")]
    Markdown,
    Csv,
    Tsv,
    Json,
    Xml,
    Yaml,
}

impl DocumentFormat {
    pub fn output(self) -> OutputFormat {
        match self {
            Self::PlainText => OutputFormat::PlainText,
            Self::Markdown
            | Self::Docx
            | Self::Hwpx
            | Self::Odt
            | Self::Xlsx
            | Self::Ods
            | Self::Pptx
            | Self::Odp
            | Self::Eml
            | Self::Ofd
            | Self::Png
            | Self::Jpeg
            | Self::Webp
            | Self::Pdf => OutputFormat::Markdown,
            Self::Csv => OutputFormat::Csv,
            Self::Tsv => OutputFormat::Tsv,
            Self::Json => OutputFormat::Json,
            Self::Xml => OutputFormat::Xml,
            Self::Yaml => OutputFormat::Yaml,
        }
    }
}
impl OutputFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::PlainText => "txt",
            Self::Markdown => "md",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Yaml => "yaml",
        }
    }
    pub(crate) fn filename(self, id: uuid::Uuid) -> String {
        format!(
            "masked-{}.{}",
            &id.simple().to_string()[..8],
            self.extension()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Cp949,
    ShiftJis,
    Gb18030,
    Windows1252,
    Windows1256,
}

#[derive(Debug, Error, Serialize, serde::Deserialize, PartialEq, Eq)]
pub enum FormatError {
    #[error("Unsupported document format")]
    UnsupportedFormat,
    #[error("Document format mismatch")]
    FormatMismatch,
    #[error("Ambiguous text encoding")]
    AmbiguousEncoding,
    #[error("Invalid text encoding")]
    InvalidEncoding,
    #[error("Encrypted document")]
    EncryptedDocument,
    #[error("Document limit exceeded")]
    ArchiveLimitExceeded,
    #[error("Unsafe or invalid XML")]
    UnsafeXml,
    #[error("Unsupported document content")]
    UnsupportedContent,
    #[error("Incomplete document extraction")]
    IncompleteExtraction,
    #[error("Document requires OCR")]
    OcrRequired(usize),
    #[error("Document extraction timed out")]
    ExtractionTimeout,
    #[error("Invalid document output")]
    InvalidOutput,
}
