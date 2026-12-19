use super::{RegionDetector, Span, iban_mod97_valid, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct UnitedKingdom;
impl RegionDetector for UnitedKingdom {
    fn code(&self) -> &'static str {
        "UK"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, classify)
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        (
            "NINO",
            r"[A-CEGHJ-PR-TW-Z][A-CEGHJ-NPR-TW-Z][ -]?[0-9]{2}[ -]?[0-9]{2}[ -]?[0-9]{2}[ -]?[A-D]",
        ),
        ("NHS", r"[0-9]{3}[ -][0-9]{3}[ -][0-9]{4}"),
        ("IBAN", r"GB[0-9]{2} ?[A-Z]{4}(?: ?[0-9]{4}){3} ?[0-9]{2}"),
        (
            "PHONE",
            r"(?:07[0-9]{3}[ -][0-9]{6}|\+44[ -]?(?:7[0-9]{3}[ -]?[0-9]{6}|[12][0-9][0-9 -]{6,9}[0-9]))",
        ),
    ]
    .map(|(name, pattern)| (name, Regex::new(pattern).unwrap()))
    .into()
});

fn classify(kind: &'static str, value: &str) -> Option<&'static str> {
    let valid = match kind {
        "NINO" => !matches!(&value[..2], "BG" | "GB" | "NK" | "KN" | "TN" | "NT" | "ZZ"),
        "IBAN" => iban_mod97_valid(value),
        "NHS" => {
            // Include the check digit with weight one. A required 10 cannot match a digit.
            let sum: u32 = value
                .chars()
                .filter_map(|c| c.to_digit(10))
                .zip((1..=10).rev())
                .map(|(n, w)| n * w)
                .sum();
            sum.is_multiple_of(11)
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
            &UnitedKingdom,
            &[
                ("AB123456C", "NINO"),
                ("AB 12 34 56 D", "NINO"),
                ("AB-12-34-56-A", "NINO"),
                ("943 476 5919", "NHS"),
                ("943-476-5919", "NHS"),
                ("123 456 7830", "NHS"),
                ("GB82WEST12345698765432", "IBAN"),
                ("GB82 WEST 1234 5698 7654 32", "IBAN"),
                ("07700 900123", "PHONE"),
                ("+447700900123", "PHONE"),
                ("+44 20 7946 0958", "PHONE"),
            ],
            &[
                "AB123456E",
                "AAB123456C",
                "AB123456CA",
                "AO123456C",
                "943 476 5918",
                "9434765919",
                "1943 476 5919",
                "100 000 0000",
                "123 456 7890",
                "GB82WEST12345698765433",
                "GB82WEST12345698765432X",
                "DE89370400440532013000",
                "+49 30 12345678",
            ],
        );
        for prefix in ["BG", "GB", "NK", "KN", "TN", "NT", "ZZ"] {
            assert!(UnitedKingdom.detect(&format!("{prefix}123456A")).is_empty());
        }
    }
}
