use super::{RegionDetector, Span, scan};
use regex::Regex;
use std::sync::LazyLock;

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("SSN", r"[0-9]{3}-[0-9]{2}-[0-9]{4}"),
        (
            "PHONE",
            r"(?:\+?1[ -])?(?:\([2-9][0-9]{2}\) ?|[2-9][0-9]{2}[ -])[2-9][0-9]{2}[ -][0-9]{4}",
        ),
        ("EIN", r"[0-9]{2}-[0-9]{7}"),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

pub(super) struct UnitedStates;
impl RegionDetector for UnitedStates {
    fn code(&self) -> &'static str {
        "US"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, |kind, value| {
            let valid = match kind {
                "SSN" => {
                    !matches!(&value[..3], "000" | "666")
                        && !value.starts_with('9')
                        && &value[4..6] != "00"
                        && &value[7..] != "0000"
                }
                "EIN" => matches!(value[..2].parse::<u8>().unwrap(),
                    1..=6 | 10..=16 | 20..=27 | 30..=48 | 50..=68 | 71..=77 | 80..=88 | 90..=95 | 98..=99),
                "PHONE" => true,
                _ => false,
            };
            valid.then_some(kind)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        for (value, kind) in [
            ("123-45-6789", "SSN"),
            ("899-01-0001", "SSN"),
            ("01-1234567", "EIN"),
            ("99-7654321", "EIN"),
            ("(212) 555-0100", "PHONE"),
            ("212-555-0100", "PHONE"),
            ("+1-212-555-0100", "PHONE"),
            ("+1 (212) 555-0100", "PHONE"),
            ("1-212-555-0100", "PHONE"),
        ] {
            let text = format!("값 {value} 끝");
            let spans = UnitedStates.detect(&text);
            assert_eq!(spans.len(), 1, "{value}");
            assert_eq!(spans[0].category, kind);
            assert_eq!(&text[spans[0].start..spans[0].end], value);
            for embedded in [format!("0{value}"), format!("{value}0")] {
                assert!(UnitedStates.detect(&embedded).is_empty(), "{embedded}");
            }
        }
        for invalid in [
            "000-12-3456",
            "666-12-3456",
            "900-12-3456",
            "999-12-3456",
            "123-00-3456",
            "123-12-0000",
            "112-555-0100",
            "(012) 555-0100",
            "+1-212-155-0100",
            "212-055-0100",
            "00-1234567",
            "07-1234567",
            "17-1234567",
            "28-1234567",
            "49-1234567",
            "69-1234567",
            "78-1234567",
            "89-1234567",
            "97-1234567",
            "900101-1234567",
        ] {
            assert!(UnitedStates.detect(invalid).is_empty(), "{invalid}");
        }
    }
}
