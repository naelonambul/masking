use super::{Span, digits, luhn_valid, scan};
use regex::Regex;
use std::sync::LazyLock;

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        (
            "EMAIL",
            r"[a-zA-Z0-9_+%-][a-zA-Z0-9._+%'-]*@[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*\.[a-zA-Z]{2,}",
        ),
        ("CARD", r"(?:[0-9]{4}[ -]){3}[0-9]{4}"),
        ("CARD", r"[0-9]{16}"),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

pub(super) fn detect(text: &str) -> Vec<Span> {
    scan(text, &RULES, |kind, value| {
        if kind == "EMAIL" {
            return Some(kind);
        }
        luhn_valid(&digits(value)).then_some(kind)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_after_year() {
        let text = "2025 4111 1111 1111 1111";
        let spans = detect(text);
        assert_eq!(spans.len(), 1);
        assert_eq!(&text[spans[0].start..spans[0].end], "4111 1111 1111 1111");
    }

    #[test]
    fn identifiers() {
        for (value, kind) in [
            ("a+b@sub.example.kr", "EMAIL"),
            ("4111-1111-1111-1111", "CARD"),
            ("4111111111111111", "CARD"),
            ("4012 8888 8888 1881", "CARD"),
        ] {
            let text = format!("값 {value} 끝");
            let spans = detect(&text);
            assert_eq!(spans.len(), 1, "{value}");
            let span = spans[0];
            assert_eq!(&text[span.start..span.end], value);
            assert_eq!(span.category, kind);
        }
        for value in [
            "4111-1111-1111-1112",
            "04111-1111-1111-1111",
            "41111111111111110",
            "900101-1234567 123-45-6789 S1234567D AB123456C",
            "foo@invalid",
        ] {
            assert!(detect(value).is_empty(), "{value}");
        }
    }
}
