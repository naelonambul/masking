use super::{RegionDetector, Span, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Japan;
impl RegionDetector for Japan {
    fn code(&self) -> &'static str {
        "JP"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, classify)
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("MY_NUMBER", r"[0-9]{12}|[0-9]{4}[ -][0-9]{4}[ -][0-9]{4}"),
        ("JP_CORP_NO", r"[1-9](?:[0-9]{12}|(?:[ -][0-9]{4}){3})"),
        (
            "PHONE",
            r"(?:0|\+81[ -]?)(?:[789]0[ -][0-9]{4}|[1-9][ -][0-9]{4}|[1-9][0-9][ -][0-9]{3})[ -][0-9]{4}",
        ),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

fn classify(kind: &'static str, value: &str) -> Option<&'static str> {
    if kind == "PHONE" {
        return Some(kind);
    }
    let d: Vec<_> = value.chars().filter_map(|c| c.to_digit(10)).collect();
    let valid = match kind {
        "MY_NUMBER" => {
            let sum: u32 = d[..11]
                .iter()
                .rev()
                .zip([2, 3, 4, 5, 6, 7, 2, 3, 4, 5, 6])
                .map(|(n, w)| n * w)
                .sum();
            let rem = sum % 11;
            d[11] == if rem <= 1 { 0 } else { 11 - rem }
        }
        "JP_CORP_NO" => {
            let sum: u32 = d[1..]
                .iter()
                .rev()
                .zip([1, 2].into_iter().cycle())
                .map(|(n, w)| n * w)
                .sum();
            d[0] == 9 - sum % 9
        }
        _ => false,
    };
    valid.then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn after_year() {
        let text = "2025 1234 5678 9018";
        let spans = Japan.detect(text);
        assert_eq!(spans.len(), 1);
        assert_eq!(&text[spans[0].start..spans[0].end], "1234 5678 9018");
    }
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &Japan,
            &[
                ("123456789018", "MY_NUMBER"),
                ("1234-5678-9018", "MY_NUMBER"),
                ("1234 5678 9018", "MY_NUMBER"),
                ("123456789050", "MY_NUMBER"),
                ("123456789000", "MY_NUMBER"),
                ("7123456789012", "JP_CORP_NO"),
                ("7-1234-5678-9012", "JP_CORP_NO"),
                ("7 1234 5678 9012", "JP_CORP_NO"),
                ("070-1234-5678", "PHONE"),
                ("080 1234 5678", "PHONE"),
                ("090-1234-5678", "PHONE"),
                ("03-1234-5678", "PHONE"),
                ("045-123-4567", "PHONE"),
                ("+81 90 1234 5678", "PHONE"),
                ("+81-3-1234-5678", "PHONE"),
            ],
            &[
                "123456789019",
                "1234-56789018",
                "8123456789012",
                "0123456789012",
                "17123456789012",
                "1234567890180",
                "060-1234-5678",
                "103-1234-5678",
                "123-45-6789",
            ],
        );
    }
}
