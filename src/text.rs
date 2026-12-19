use encoding_rs::EUC_KR;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum InputError {
    #[error("File is empty")]
    Empty,
    #[error("File is too large")]
    TooLarge,
    #[error("Expected UTF-8 or CP949 text")]
    Invalid,
}

pub fn decode(bytes: &[u8], limit: usize) -> Result<(String, &'static str), InputError> {
    if bytes.len() > limit {
        return Err(InputError::TooLarge);
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.is_empty() {
        return Err(InputError::Empty);
    }
    if bytes.contains(&0) {
        return Err(InputError::Invalid);
    }
    let (text, encoding) = match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_owned(), "utf-8"),
        Err(_) => (
            EUC_KR
                .decode_without_bom_handling_and_without_replacement(bytes)
                .ok_or(InputError::Invalid)?
                .into_owned(),
            "euc-kr",
        ),
    };
    let mut controls = 0;
    let mut chars = 0;
    for c in text.chars() {
        chars += 1usize;
        if c.is_control() && !c.is_whitespace() {
            controls += 1usize
        }
    }
    if controls > chars / 20 {
        return Err(InputError::Invalid);
    }
    Ok((text, encoding))
}

pub fn filename(name: &str, id: uuid::Uuid) -> String {
    let ext = name
        .rsplit_once('.')
        .map_or("", |(_, ext)| ext)
        .to_ascii_lowercase();
    let safe = match ext.as_str() {
        "txt" | "md" | "csv" | "tsv" | "json" | "yaml" | "yml" | "xml" | "log" | "ini" | "toml"
        | "sql" => ext.as_str(),
        _ => "txt",
    };
    format!("masked-{}.{safe}", &id.simple().to_string()[..8])
}

// Store only end offsets so queued jobs need one copy of the document.
pub fn chunk_ends(text: &str, max: usize) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut used = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let count = line.chars().count();
        if used > 0 && used + count > max {
            ends.push(offset);
            used = 0
        }
        if count > max {
            for (i, _) in line.char_indices().skip(max).step_by(max) {
                ends.push(offset + i)
            }
            used = (count - 1) % max + 1;
        } else {
            used += count
        }
        offset += line.len();
    }
    if offset > 0 {
        ends.push(offset)
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodings() {
        assert_eq!(
            decode("\u{feff}한글".as_bytes(), 9).unwrap(),
            ("한글".into(), "utf-8")
        );
        let (bytes, _, errors) = EUC_KR.encode("한글힣");
        assert!(!errors);
        assert_eq!(decode(&bytes, 10).unwrap(), ("한글힣".into(), "euc-kr"));
        for bad in [
            b"".as_slice(),
            b"\xef\xbb\xbf",
            b"x\0",
            b"\x01abc",
            b"\xff",
            b"123456",
        ] {
            assert!(decode(bad, 5).is_err())
        }
    }
    #[test]
    fn names() {
        let id = uuid::Uuid::nil();
        for ext in [
            "txt", "md", "csv", "tsv", "json", "yaml", "yml", "xml", "log", "ini", "toml", "sql",
        ] {
            assert_eq!(
                filename(&format!("홍길동.{ext}"), id),
                format!("masked-00000000.{ext}")
            );
        }
        assert_eq!(filename("../홍길동.CSV", id), "masked-00000000.csv");
        for name in [
            "notes",
            "홍길동.html",
            "a.HTM",
            "a.js",
            "a.svg",
            "a.csv.exe",
            "a.unknown",
        ] {
            assert_eq!(filename(name, id), "masked-00000000.txt");
        }
    }
    #[test]
    fn boundaries() {
        let text = "한글\r\n\n 가나다라🙂마\n  끝 ";
        for max in 1..20 {
            let mut start = 0;
            let mut joined = String::new();
            for end in chunk_ends(text, max) {
                let chunk = &text[start..end];
                assert!((1..=max).contains(&chunk.chars().count()));
                joined.push_str(chunk);
                start = end;
            }
            assert_eq!(joined, text);
        }
        assert_eq!(chunk_ends("a\nbbb\n", 4), [2, 6]);
    }
}
