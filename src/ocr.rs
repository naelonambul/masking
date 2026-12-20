use crate::{
    config::Config,
    format::{DocumentFormat, MAX_EXTRACTED_BYTES, MAX_OCR_PAGES},
};
use regex::Regex;
use reqwest::{Client, StatusCode, header::CONTENT_TYPE};
use serde::Deserialize;
use std::sync::LazyLock;

pub(crate) struct OcrClient {
    client: Client,
    url: String,
}

#[derive(Deserialize)]
struct Response {
    pages: Vec<String>,
}

impl OcrClient {
    pub fn new(config: &Config) -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: crate::model_client(config.ocr_timeout_secs)?,
            url: format!("{}/ocr", config.ocr_base_url.trim_end_matches('/')),
        })
    }

    pub async fn extract(
        &self,
        format: DocumentFormat,
        bytes: Vec<u8>,
        expected: usize,
    ) -> Result<String, &'static str> {
        use DocumentFormat::*;
        let mime = match format {
            Png => "image/png",
            Jpeg => "image/jpeg",
            Webp => "image/webp",
            Pdf => "application/pdf",
            _ => return Err("Unsupported OCR format"),
        };
        let failure = |e: reqwest::Error| {
            if e.is_timeout() {
                "OCR timed out"
            } else {
                "OCR failed"
            }
        };
        let mut response = self
            .client
            .post(&self.url)
            .header(CONTENT_TYPE, mime)
            .body(bytes)
            .send()
            .await
            .map_err(failure)?;
        if response.status() != StatusCode::OK {
            return Err("OCR failed");
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failure)? {
            if chunk.len() > MAX_EXTRACTED_BYTES - body.len() {
                return Err("OCR response too large");
            }
            body.extend_from_slice(&chunk);
        }
        let Response { pages } =
            serde_json::from_slice(&body).map_err(|_| "Invalid OCR response")?;
        if pages.len() != expected || !(1..=MAX_OCR_PAGES).contains(&expected) {
            return Err("Incomplete OCR response");
        }
        let mut out = String::new();
        for (i, page) in pages.iter().enumerate() {
            let page = normalize(page);
            let page = page.trim();
            if page.is_empty() {
                return Err("Empty OCR page");
            }
            if expected > 1 {
                if i > 0 {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("# Page {}\n\n", i + 1));
            }
            out.push_str(page);
        }
        Ok(out)
    }
}

fn normalize(page: &str) -> String {
    static TABLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<table\b[^>]*>.*?</table\s*>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)<(/?)(table|thead|tbody|tfoot|tr|td|th|br|p|div|span|b|strong|i|em|u|a|font|sup|sub)(?:\s[^>]*)?/?>").unwrap()
    });
    let page = page.replace("\r\n", "\n").replace('\r', "\n");
    TABLE
        .replace_all(&page, |table: &regex::Captures| {
            let rows = TAG.replace_all(&table[0], |tag: &regex::Captures| {
                match (&tag[1], tag[2].to_ascii_lowercase().as_str()) {
                    ("/", "tr") => "\n",
                    ("/", "th" | "td") => "\t",
                    (_, "br" | "p" | "div") => " ",
                    _ => "",
                }
            });
            let rows = rows
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            rows.replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&nbsp;", " ")
                .replace("&amp;", "&")
        })
        .into_owned()
}

#[test]
fn cleans_tables_only() {
    assert_eq!(
        normalize("<table><tr><td><alice@example.com></td></tr></table>"),
        "<alice@example.com>"
    );
    assert_eq!(
        normalize(
            "intro &amp;\r\n<table border='1'><tr><th style='x'>A &amp; B</th><td>&lt;C&gt;</td></tr><tr><td>&quot;D&#39;&nbsp;E</td></tr></table>\rend"
        ),
        "intro &amp;\nA & B\t<C>\n\"D' E\nend"
    );
}
