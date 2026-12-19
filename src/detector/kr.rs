use super::{RegionDetector, Span, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Korea;
impl RegionDetector for Korea {
    fn code(&self) -> &'static str {
        "KR"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, classify)
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("ID", r"[0-9]{6}-[0-9]{7}"),
        (
            "PHONE",
            r"0(?:1[016789]|2|3[1-9]|[45][0-9]|6[0-4]|70)[ -][0-9]{3,4}[ -][0-9]{4}",
        ),
        ("PHONE", r"01[016789][0-9]{7,8}"),
        ("BRN", r"[0-9]{3}-[0-9]{2}-[0-9]{5}"),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

fn rrn(d: &[u32]) -> bool {
    let year = 10 * d[0] + d[1];
    let month = 10 * d[2] + d[3];
    let day = 10 * d[4] + d[5];
    let leap = year.is_multiple_of(4) && (year != 0 || matches!(d[6], 3 | 4 | 7 | 8));
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&day) && (1..=8).contains(&d[6])
}

fn classify(kind: &'static str, value: &str) -> Option<&'static str> {
    if kind == "PHONE" {
        return Some(kind);
    }
    let d: Vec<_> = value.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = match kind {
        "ID" if rrn(&d) => return Some("RRN"),
        "ID" => {
            d[..12]
                .iter()
                .zip([1, 2].into_iter().cycle())
                .map(|(n, w)| n * w)
                .sum::<u32>()
                + d[12]
        }
        "BRN" => {
            d.iter()
                .zip([1, 3, 7, 1, 3, 7, 1, 3, 5, 1])
                .map(|(n, w)| n * w)
                .sum::<u32>()
                + d[8] * 5 / 10
        }
        _ => return None,
    };
    sum.is_multiple_of(10)
        .then_some(if kind == "ID" { "CRN" } else { kind })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        for (value, kind) in [
            ("900101-1234567", "RRN"),
            ("000229-8234567", "RRN"),
            ("010-1234-5678", "PHONE"),
            ("01012345678", "PHONE"),
            ("019 123 4567", "PHONE"),
            ("02-123-4567", "PHONE"),
            ("064 1234 5678", "PHONE"),
            ("070-1111-2222", "PHONE"),
            ("220-81-62517", "BRN"),
            ("110111-0000002", "CRN"),
        ] {
            let text = format!("값 {value} 끝");
            let spans = Korea.detect(&text);
            assert_eq!(spans.len(), 1, "{value}");
            let span = spans[0];
            assert_eq!(&text[span.start..span.end], value);
            assert_eq!(span.category, kind);
        }
        for value in [
            "900231-1234567",
            "901301-1234567",
            "900101-9234567",
            "110111-0000003",
            "220-81-62518",
            "0010-1234-5678",
            "012-123-4567",
            "123-45-6789",
        ] {
            assert!(Korea.detect(value).is_empty(), "{value}");
        }
    }
}
