use super::{RegionDetector, Span, iban_mod97_valid, iban_regex, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct EuropeanUnion;
impl RegionDetector for EuropeanUnion {
    fn code(&self) -> &'static str {
        "EU"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, classify)
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    vec![
        ("IBAN", iban_regex(&[
            ("BE", 16),
            ("DK|FI|NL", 18),
            ("SI", 19),
            ("AT|EE|LT|LU", 20),
            ("HR|LV", 21),
            ("BG|DE|IE", 22),
            ("CZ|ES|RO|SE|SK", 24),
            ("PT", 25),
            ("FR|GR|IT", 27),
            ("CY|HU|PL", 28),
            ("MT", 31),
        ])),
        (
            "VAT",
            Regex::new(r"(?:DE[0-9]{9}|FR[A-Z0-9]{2}[0-9]{9}|NL[0-9]{9}B[0-9]{2}|ES[A-Z0-9][0-9]{7}[A-Z0-9]|IT[0-9]{11}|BE0[0-9]{9}|PL[0-9]{10}|SE[0-9]{12})").unwrap(),
        ),
        (
            "PHONE",
            Regex::new(r"\+(?:31|32|33|34|39|43|45|46|48|49|351|353|358)[ -]?[0-9][0-9 -]{7,13}[0-9]").unwrap(),
        ),
    ]
});

fn classify(kind: &'static str, value: &str) -> Option<&'static str> {
    (kind != "IBAN" || iban_mod97_valid(value)).then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &EuropeanUnion,
            &[
                ("DE89370400440532013000", "IBAN"),
                ("DE89 3704 0044 0532 0130 00", "IBAN"),
                ("FR14 2004 1010 0505 0001 3M02 606", "IBAN"),
                ("NL91ABNA0417164300", "IBAN"),
                ("BE68539007547034", "IBAN"),
                ("MT84 MALT 0110 0001 2345 MTLC AST0 01S", "IBAN"),
                ("DE123456789", "VAT"),
                ("FRAB123456789", "VAT"),
                ("NL123456789B01", "VAT"),
                ("ESX1234567A", "VAT"),
                ("IT12345678901", "VAT"),
                ("BE0123456789", "VAT"),
                ("PL1234567890", "VAT"),
                ("SE123456789012", "VAT"),
                ("+49 30 12345678", "PHONE"),
                ("+353-1-234-5678", "PHONE"),
            ],
            &[
                "DE88370400440532013000",
                "DE8937040044053201300",
                "DE89 37040 0440 5320 1300 0",
                "XDE89370400440532013000",
                "GB82 WEST 1234 5698 7654 32",
                "DE1234567890",
                "XDE123456789",
                "FRAB123456789Z",
                "BE1123456789",
                "+44 7700 900123",
            ],
        );
    }
}
