use super::{
    FormatError::{self, InvalidEncoding},
    TextEncoding,
};
use crate::detector::Region;
use encoding_rs::{EUC_KR, Encoding, GB18030, SHIFT_JIS, UTF_8, WINDOWS_1252, WINDOWS_1256};

impl TextEncoding {
    pub fn parse(value: &str) -> Result<Option<Self>, FormatError> {
        Ok(Some(match value.trim().to_ascii_lowercase().as_str() {
            "auto" => return Ok(None),
            "utf-8" => Self::Utf8,
            "cp949" | "euc-kr" => Self::Cp949,
            "shift_jis" | "cp932" => Self::ShiftJis,
            "gb18030" | "gbk" => Self::Gb18030,
            "windows-1252" => Self::Windows1252,
            "windows-1256" => Self::Windows1256,
            _ => return Err(InvalidEncoding),
        }))
    }
    fn codec(self) -> (&'static Encoding, &'static str) {
        match self {
            Self::Utf8 => (UTF_8, "utf-8"),
            Self::Cp949 => (EUC_KR, "euc-kr"),
            Self::ShiftJis => (SHIFT_JIS, "shift_jis"),
            Self::Gb18030 => (GB18030, "gb18030"),
            Self::Windows1252 => (WINDOWS_1252, "windows-1252"),
            Self::Windows1256 => (WINDOWS_1256, "windows-1256"),
        }
    }
}

pub(crate) fn decode(
    bytes: &[u8],
    explicit: Option<TextEncoding>,
    regions: &[Region],
) -> Result<(String, &'static str), FormatError> {
    use TextEncoding::*;
    let bom = bytes.strip_prefix(b"\xef\xbb\xbf");
    if bom.is_some() && explicit.is_some_and(|e| e != Utf8) {
        return Err(InvalidEncoding);
    }
    let bytes = bom.unwrap_or(bytes);
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(InvalidEncoding);
    }
    let candidate = |encoding: TextEncoding| {
        let (codec, label) = encoding.codec();
        let text = codec.decode_without_bom_handling_and_without_replacement(bytes)?;
        let controls = text
            .chars()
            .filter(|c| c.is_control() && !c.is_whitespace())
            .count();
        (controls <= text.chars().count() / 20).then(|| (text.into_owned(), label))
    };
    if let Some(encoding) = explicit {
        return candidate(encoding).ok_or(InvalidEncoding);
    }
    if bom.is_some() || std::str::from_utf8(bytes).is_ok() {
        return candidate(Utf8).ok_or(InvalidEncoding);
    }
    let mut options = [
        (Region::Kr, Cp949),
        (Region::Jp, ShiftJis),
        (Region::Cn, Gb18030),
    ]
    .into_iter()
    .filter(|(r, _)| regions.contains(r))
    .filter_map(|(_, e)| candidate(e));
    let first = options.next().ok_or(InvalidEncoding)?;
    if options.next().is_some() {
        return Err(FormatError::AmbiguousEncoding);
    }
    Ok(first)
}

#[test]
fn regional_decoding() {
    use TextEncoding::*;
    for (e, region, s, alias) in [
        (Cp949, Region::Kr, "한글힣", "EUC-KR"),
        (ShiftJis, Region::Jp, "日本語", "cp932"),
        (Gb18030, Region::Cn, "汉语", "GBK"),
        (Windows1252, Region::Eu, "café", "Windows-1252"),
        (Windows1256, Region::Gcc, "مرحبا", "windows-1256"),
    ] {
        let (bytes, _, errors) = e.codec().0.encode(s);
        assert!(!errors);
        assert_eq!(
            decode(&bytes, TextEncoding::parse(alias).unwrap(), &[])
                .unwrap()
                .0,
            s
        );
        let auto = decode(&bytes, None, &[region]);
        if matches!(region, Region::Eu | Region::Gcc) {
            assert!(auto.is_err())
        } else {
            assert_eq!(auto.unwrap(), (s.into(), e.codec().1))
        }
    }
    assert_eq!(
        decode(b"\xb0\xa1", None, &[Region::Kr, Region::Cn]),
        Err(FormatError::AmbiguousEncoding)
    );
    assert_eq!(
        decode("é".as_bytes(), Some(Windows1252), &[]).unwrap().0,
        "Ã©"
    );
    assert_eq!(
        decode("\u{feff}한글".as_bytes(), None, &[]).unwrap(),
        ("한글".into(), "utf-8")
    );
    assert!(decode(b"\xef\xbb\xbfhi", Some(Cp949), &[]).is_err());
    for bad in [
        b"".as_slice(),
        b"\xef\xbb\xbf",
        b"x\0",
        b"\x01abc",
        b"\xff",
        b"\xef\xbb\xbf\xb0\xa1",
    ] {
        assert!(decode(bad, None, &[Region::Kr]).is_err())
    }
}
