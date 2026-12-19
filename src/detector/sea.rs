use super::{RegionDetector, Span, scan, valid_date};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct SoutheastAsia;
impl RegionDetector for SoutheastAsia {
    fn code(&self) -> &'static str {
        "SEA"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, classify)
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("NRIC", r"[STFGM][0-9]{7}[A-Z]"),
        ("MYKAD", r"[0-9]{6}-[0-9]{2}-[0-9]{4}"),
        ("PHONE", r"\+65[ -]?[3689](?:[ -]?[0-9]){7}"),
        (
            "PHONE",
            r"\+60[ -]?(?:1[ -]?[15](?:[ -]?[0-9]){8}|[13](?:[ -]?[0-9]){8}|[4-9](?:[ -]?[0-9]){7})",
        ),
        ("PHONE", r"\+63[ -]?(?:[89](?:[ -]?[0-9]){9}|[2-8](?:[ -]?[0-9]){8})"),
        ("PHONE", r"\+66[ -]?(?:[689](?:[ -]?[0-9]){8}|[2-57](?:[ -]?[0-9]){7})"),
        ("PHONE", r"\+62[ -]?(?:8(?:[ -]?[0-9]){8,11}|[2-79](?:[ -]?[0-9]){7,10})"),
        ("PHONE", r"\+84[ -]?(?:[35789](?:[ -]?[0-9]){8}|2(?:[ -]?[0-9]){9})"),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

fn classify(kind: &'static str, value: &str) -> Option<&'static str> {
    let valid = match kind {
        "NRIC" => {
            let bytes = value.as_bytes();
            let (offset, letters) = match bytes[0] {
                b'S' => (0, b"JZIHGFEDCBA"),
                b'T' => (4, b"JZIHGFEDCBA"),
                b'F' => (0, b"XWUTRQPNMLK"),
                b'G' => (4, b"XWUTRQPNMLK"),
                b'M' => (3, b"XWUTRQPNJLK"),
                _ => return None,
            };
            let sum: usize = bytes[1..8]
                .iter()
                .zip([2, 7, 6, 5, 4, 3, 2])
                .map(|(b, w)| usize::from(b - b'0') * w)
                .sum();
            letters[(sum + offset) % 11] == bytes[8]
        }
        "MYKAD" => {
            let pb = value[7..9].parse::<u8>().unwrap();
            matches!(pb, 1..=16 | 21..=99)
                && valid_date(
                    2000 + value[..2].parse::<u32>().unwrap(),
                    value[2..4].parse().unwrap(),
                    value[4..6].parse().unwrap(),
                )
        }
        "PHONE" => true,
        _ => false,
    };
    valid.then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &SoutheastAsia,
            &[
                ("S1234567D", "NRIC"),
                ("T1234567J", "NRIC"),
                ("F1234567N", "NRIC"),
                ("G1234567X", "NRIC"),
                ("M1234567K", "NRIC"),
                ("000229-01-1234", "MYKAD"),
                ("900101-16-4321", "MYKAD"),
                ("991231-21-4321", "MYKAD"),
                ("990101-99-1234", "MYKAD"),
                ("+65 9123 4567", "PHONE"),
                ("+6561234567", "PHONE"),
                ("+60 12-345 6789", "PHONE"),
                ("+60 3 1234 5678", "PHONE"),
                ("+63 917 123 4567", "PHONE"),
                ("+66 81 234 5678", "PHONE"),
                ("+62 812-3456-7890", "PHONE"),
                ("+84 24 1234 5678", "PHONE"),
            ],
            &[
                "S1234567A",
                "M1234567N",
                "AS1234567D",
                "T1234567J0",
                "010229-01-1234",
                "991331-01-1234",
                "990101-00-1234",
                "990101-17-1234",
                "990101-20-1234",
                "990101-01-12345",
                "+65 1234 5678",
                "+65912345678",
                "+84 12 345 6789",
                "+86 138 1234 5678",
            ],
        );
    }
}
