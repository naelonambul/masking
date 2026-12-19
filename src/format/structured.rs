use super::{
    DocumentFormat as F,
    FormatError::{self, InvalidOutput, UnsupportedContent},
    xml::{self, Node},
};
use crate::{
    detector::Region,
    llm::SpanExtractor,
    masking::{Counts, Segments},
};
use quick_xml::{
    Writer,
    events::{BytesEnd, BytesStart, BytesText, Event},
};
use serde_json::Value;

pub(crate) async fn mask(
    format: F,
    input: String,
    max: usize,
    regions: &[Region],
    model: &impl SpanExtractor,
    progress: impl FnMut(usize, usize),
) -> Result<(String, Counts), String> {
    let (input, segments) = tokio::task::spawn_blocking(move || {
        let mut segments = Segments::default();
        let mut remaining = super::limits::ExtractBudget::default().max_extracted_utf8_bytes;
        // Bound the per-value vectors too, even for millions of empty cells.
        let mut fields = 0;
        transform(format, &input, |value| {
            fields += 1;
            remaining = remaining
                .checked_sub(value.len())
                .ok_or(FormatError::ArchiveLimitExceeded)?;
            if fields > 1_000_000 {
                return Err(FormatError::ArchiveLimitExceeded);
            }
            segments.push(value);
            Ok(value.to_owned())
        })?;
        Ok::<_, FormatError>((input, segments))
    })
    .await
    .map_err(|_| "Document parsing stopped")?
    .map_err(|e| e.to_string())?;
    let (values, counts) = segments
        .mask_segments(max, regions, model, progress)
        .await
        .map_err(|e| e.to_string())?;
    drop(segments);
    let output = tokio::task::spawn_blocking(move || {
        let mut values = values.into_iter();
        let output = transform(format, &input, |_| values.next().ok_or(InvalidOutput))?;
        if values.next().is_some() {
            return Err(InvalidOutput);
        }
        Ok(output)
    })
    .await
    .map_err(|_| "Document serialization stopped")?
    .map_err(|e| e.to_string())?;
    Ok((output, counts))
}

fn transform(
    format: F,
    input: &str,
    mut field: impl FnMut(&str) -> Result<String, FormatError>,
) -> Result<String, FormatError> {
    match format {
        F::Json => json(input, &mut field),
        F::Xml => markup(input, &mut field),
        F::Csv | F::Tsv => delimited(
            input,
            if format == F::Csv { b',' } else { b'\t' },
            &mut field,
        ),
        _ => Err(UnsupportedContent),
    }
}

// Validate the complete document first. Keep the original token spelling for
// numbers (including large identifiers), duplicate keys, and whitespace.
fn json(
    input: &str,
    field: &mut impl FnMut(&str) -> Result<String, FormatError>,
) -> Result<String, FormatError> {
    serde_json::from_str::<serde::de::IgnoredAny>(input).map_err(|_| UnsupportedContent)?;
    let mut rest = input;
    let mut out = String::with_capacity(input.len());
    while let Some(i) = rest.find(['"', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let mut tokens = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let token = tokens
            .next()
            .ok_or(UnsupportedContent)?
            .map_err(|_| UnsupportedContent)?;
        let (raw, tail) = rest.split_at(tokens.byte_offset());
        match token {
            Value::String(_) if tail.trim_start().starts_with(':') => out.push_str(raw),
            Value::String(s) => {
                out.push_str(&serde_json::to_string(&field(&s)?).map_err(|_| InvalidOutput)?)
            }
            Value::Number(_) => {
                let value = field(raw)?;
                if value == raw {
                    out.push_str(raw)
                } else {
                    out.push_str(&serde_json::to_string(&value).map_err(|_| InvalidOutput)?);
                }
            }
            _ => return Err(UnsupportedContent),
        }
        rest = tail;
    }
    out.push_str(rest);
    serde_json::from_str::<serde::de::IgnoredAny>(&out).map_err(|_| InvalidOutput)?;
    Ok(out)
}

fn markup(
    input: &str,
    field: &mut impl FnMut(&str) -> Result<String, FormatError>,
) -> Result<String, FormatError> {
    let mut writer = Writer::new(Vec::new());
    let mut text = String::new();
    xml::qualified(input, |node| {
        if let Node::Text(s) = node {
            text.push_str(s);
            return Ok(());
        }
        if !text.is_empty() {
            writer
                .write_event(Event::Text(BytesText::new(&field(&text)?)))
                .map_err(|_| InvalidOutput)?;
            text.clear();
        }
        let event = match node {
            Node::Start(name, attrs) => {
                let mut tag = BytesStart::new(name);
                for (key, value) in attrs {
                    let v = field(value)?;
                    if (key == "xmlns" || key.starts_with("xmlns:")) && v != *value {
                        return Err(InvalidOutput);
                    }
                    tag.push_attribute((key.as_str(), v.as_str()));
                }
                Event::Start(tag)
            }
            Node::End(name) => Event::End(BytesEnd::new(name)),
            Node::Text(_) => unreachable!(),
        };
        writer.write_event(event).map_err(|_| InvalidOutput)
    })?;
    let output = String::from_utf8(writer.into_inner()).map_err(|_| InvalidOutput)?;
    xml::validate_namespaces(&output)?;
    Ok(output)
}

fn delimited(
    input: &str,
    delimiter: u8,
    field: &mut impl FnMut(&str) -> Result<String, FormatError>,
) -> Result<String, FormatError> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(input.as_bytes());
    let mut writer = csv::WriterBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .from_writer(Vec::new());
    let mut record = csv::StringRecord::new();
    let mut out = String::new();
    let mut offset = 0;
    while reader
        .read_record(&mut record)
        .map_err(|_| UnsupportedContent)?
    {
        for cell in &record {
            writer
                .write_field(field(cell)?)
                .map_err(|_| InvalidOutput)?;
        }
        writer
            .write_record(None::<&str>)
            .map_err(|_| InvalidOutput)?;
        writer.flush().map_err(|_| InvalidOutput)?;
        let row = std::str::from_utf8(&writer.get_ref()[offset..]).map_err(|_| InvalidOutput)?;
        out.push_str(row.strip_suffix('\n').ok_or(InvalidOutput)?);
        offset = writer.get_ref().len();
        // The CSV reader stops immediately after CR for a CRLF terminator.
        let end = reader.position().byte() as usize;
        if input[..end].ends_with('\r') {
            out.push('\r');
            if input[end..].starts_with('\n') {
                out.push('\n')
            }
        } else if input[..end].ends_with('\n') {
            out.push('\n')
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{Entity, ExtractError};
    struct Model;
    impl SpanExtractor for Model {
        async fn extract(&self, text: &str) -> Result<Vec<Entity>, ExtractError> {
            assert!(text.contains("홍길동"));
            Ok(vec![Entity {
                text: "홍길동".into(),
                category: "PERSON".into(),
            }])
        }
    }
    async fn masked(format: F, s: &str) -> String {
        let mut progress = (0, 0);
        let (out, _) = mask(format, s.to_owned(), 1024, &[], &Model, |d, t| {
            progress = (d, t)
        })
        .await
        .unwrap();
        assert_eq!(progress, (1, 1));
        out
    }
    #[tokio::test]
    async fn json_numbers_and_strings() {
        let out=masked(F::Json,r#"{"name":"홍길동","list":[4111111111111111,42,true,"홍길동\""],"big":123456789012345678901234}"#).await;
        assert!(out.contains("123456789012345678901234"));
        let result: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(result["name"], "[PERSON_1]");
        assert_eq!(
            result["list"],
            serde_json::json!(["[CARD_1]", 42, true, "[PERSON_1]\""])
        );
    }
    #[tokio::test]
    async fn xml_fields() {
        let out = masked(
            F::Xml,
            r#"<x a="홍길동 &amp; &quot;">홍길동 &lt; <![CDATA[a@example.org]]></x>"#,
        )
        .await;
        assert_eq!(
            out,
            r#"<x a="[PERSON_1] &amp; &quot;">[PERSON_1] &lt; [EMAIL_1]</x>"#
        );
        assert!(
            mask(
                F::Xml,
                "<!DOCTYPE x><x/>".into(),
                100,
                &[],
                &Model,
                |_, _| {}
            )
            .await
            .is_err()
        );
    }
    #[tokio::test]
    async fn adjacent_xml_text() {
        let out = masked(
            F::Xml,
            r#"<a:x xmlns:a="urn:example">홍<!--hidden-->길동 alice@<![CDATA[example.com]]></a:x>"#,
        )
        .await;
        assert_eq!(
            out,
            r#"<a:x xmlns:a="urn:example">[PERSON_1] [EMAIL_1]</a:x>"#
        );
        assert!(
            mask(F::Xml, "<a:x/>".into(), 100, &[], &Model, |_, _| {})
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn csv_fields() {
        let out = masked(F::Csv, "\"홍길동,\nA\",홍길동\r\n1,2").await;
        assert_eq!(out, "\"[PERSON_1],\nA\",[PERSON_1]\r\n1,2");
    }
}
