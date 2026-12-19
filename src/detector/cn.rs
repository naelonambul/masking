use super::{RegionDetector, Span, scan, valid_date};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct China;
impl RegionDetector for China {
    fn code(&self) -> &'static str {
        "CN"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, classify)
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("CN_ID", r"[1-9][0-9]{5}(?:19|20)[0-9]{9}[0-9Xx]"),
        (
            "PHONE",
            r"(?:\+86[ -]?)?1[3-9][0-9][ -]?[0-9]{4}[ -]?[0-9]{4}",
        ),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

fn classify(kind: &'static str, value: &str) -> Option<&'static str> {
    if kind == "PHONE" {
        return Some(kind);
    }
    if !valid_date(
        value[6..10].parse().unwrap(),
        value[10..12].parse().unwrap(),
        value[12..14].parse().unwrap(),
    ) {
        return None;
    }
    let sum: usize = value
        .bytes()
        .zip([7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2])
        .map(|(b, w)| usize::from(b - b'0') * w)
        .sum();
    (value.as_bytes()[17].to_ascii_uppercase() == b"10X98765432"[sum % 11]).then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &China,
            &[
                ("11010519491231002X", "CN_ID"),
                ("11010519491231002x", "CN_ID"),
                ("110105200002290013", "CN_ID"),
                ("13812345678", "PHONE"),
                ("+86 138 1234 5678", "PHONE"),
                ("+86139-1234-5678", "PHONE"),
            ],
            &[
                "110105194912310021",
                "110105190002290017",
                "110105210001010015",
                "110105200013010013",
                "A11010519491231002X",
                "11010519491231002XA",
                "12812345678",
                "138123456789",
                "090-1234-5678",
            ],
        );
    }
}
