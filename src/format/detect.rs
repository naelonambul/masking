use super::{DocumentFormat as F, FormatError, email, package};

pub(crate) enum Input {
    Text(F),
    Image(F),
    Package(Option<F>),
}

pub(crate) fn classify(bytes: &[u8], name: &str) -> Result<Input, FormatError> {
    if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return Err(FormatError::UnsupportedFormat);
    }
    let ext = name
        .rsplit_once('.')
        .map_or("", |(_, ext)| ext)
        .to_ascii_lowercase();
    let image = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(F::Png)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(F::Jpeg)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(F::Webp)
    } else {
        None
    };
    let expected = match ext.as_str() {
        "png" => Some(F::Png),
        "jpg" | "jpeg" => Some(F::Jpeg),
        "webp" => Some(F::Webp),
        _ => None,
    };
    if image != expected {
        return Err(FormatError::FormatMismatch);
    }
    if let Some(format) = image {
        return Ok(Input::Image(format));
    }
    let hint = match ext.as_str() {
        "ofd" => Some(F::Ofd),
        "eml" => Some(F::Eml),
        "docx" => Some(F::Docx),
        "hwpx" => Some(F::Hwpx),
        "odt" => Some(F::Odt),
        "xlsx" => Some(F::Xlsx),
        "ods" => Some(F::Ods),
        "pptx" => Some(F::Pptx),
        "odp" => Some(F::Odp),
        _ => None,
    };
    if bytes.starts_with(b"%PDF-") {
        return if hint.is_some() {
            Err(FormatError::FormatMismatch)
        } else {
            Ok(Input::Package(Some(F::Pdf)))
        };
    }
    if ext == "pdf" {
        return Err(FormatError::FormatMismatch);
    }
    if matches!(
        bytes.get(..4),
        Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08")
    ) {
        if hint == Some(F::Eml) {
            return Err(FormatError::FormatMismatch);
        }
        return Ok(Input::Package(hint));
    }
    if hint == Some(F::Eml) {
        return Ok(Input::Package(hint));
    }
    if hint.is_some() {
        return Err(FormatError::FormatMismatch);
    }
    Ok(Input::Text(match ext.as_str() {
        "json" => F::Json,
        "xml" => F::Xml,
        "csv" => F::Csv,
        "tsv" => F::Tsv,
        "md" => F::Markdown,
        "yaml" | "yml" => F::Yaml,
        _ => F::PlainText,
    }))
}

pub(crate) fn extract(bytes: &[u8], hint: Option<F>) -> Result<(F, String), FormatError> {
    if hint == Some(F::Eml) {
        return Ok((F::Eml, email::extract(bytes)?));
    }
    let (format, text) = package::extract(bytes)?;
    if hint.is_some_and(|h| h != format) {
        return Err(FormatError::FormatMismatch);
    }
    Ok((format, text))
}

#[test]
fn binary_signatures() {
    assert!(matches!(
        classify(b"%PDF-1.7", "a.txt"),
        Ok(Input::Package(Some(F::Pdf)))
    ));
    assert!(classify(b"hello", "a.pdf").is_err());
    let bytes = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";
    assert!(matches!(
        classify(bytes, "a.txt"),
        Err(FormatError::UnsupportedFormat)
    ));
    assert!(classify(b"hello", "a.docx").is_err());
    assert!(matches!(
        classify(b"PK\x03\x04", "a.txt"),
        Ok(Input::Package(None))
    ));
}

#[test]
fn anonymous_output_names() {
    for (name, ext) in [
        ("홍길동.txt", "txt"),
        ("홍길동.md", "md"),
        ("../홍길동.CSV", "csv"),
        ("a.tsv", "tsv"),
        ("a.json", "json"),
        ("a.xml", "xml"),
        ("a.yml", "yaml"),
        ("a.yaml", "yaml"),
        ("notes", "txt"),
        ("홍길동.html", "txt"),
        ("a.HTM", "txt"),
        ("a.js", "txt"),
        ("a.svg", "txt"),
        ("a.csv.exe", "txt"),
        ("a.unknown", "txt"),
        ("a.log", "txt"),
        ("a.ini", "txt"),
        ("a.toml", "txt"),
        ("a.sql", "txt"),
    ] {
        let Input::Text(format) = classify(b"test", name).unwrap() else {
            panic!()
        };
        assert_eq!(
            format.output().filename(uuid::Uuid::nil()),
            format!("masked-00000000.{ext}")
        );
    }
}

#[test]
fn image_signatures_require_matching_extensions() {
    for (name, data, format) in [
        ("a.PNG", b"\x89PNG\r\n\x1a\n".as_slice(), F::Png),
        ("a.jpg", b"\xff\xd8\xff", F::Jpeg),
        ("a.jpeg", b"\xff\xd8\xff", F::Jpeg),
        ("a.webp", b"RIFF1234WEBP", F::Webp),
    ] {
        assert!(matches!(classify(data,name),Ok(Input::Image(f)) if f==format));
        assert!(classify(b"RIFF1234WAVE", name).is_err());
        assert!(classify(data, "a.txt").is_err());
        assert_eq!(format.output().extension(), "md");
    }
}
