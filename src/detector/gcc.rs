use super::{RegionDetector, Span, digits, iban_mod97_valid, iban_regex, luhn_valid, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct GulfCooperationCouncil;
impl RegionDetector for GulfCooperationCouncil {
    fn code(&self) -> &'static str {
        "GCC"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, |kind, value| {
            let valid = match kind {
                "SA_ID" | "UAE_ID" => luhn_valid(&digits(value)),
                "IBAN" => iban_mod97_valid(value),
                "PHONE" => true,
                _ => false,
            };
            valid.then_some(kind)
        })
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    vec![
        ("SA_ID", Regex::new(r"[12][0-9]{9}").unwrap()),
        (
            "UAE_ID",
            Regex::new(r"784-[0-9]{4}-[0-9]{7}-[0-9]").unwrap(),
        ),
        (
            "IBAN",
            iban_regex(&[
                ("SA", 24),
                ("AE|OM", 23),
                ("QA", 29),
                ("KW", 30),
                ("BH", 22),
            ]),
        ),
        (
            "PHONE",
            Regex::new(r"\+(?:966|971|974|965|973|968)[ -]?[0-9][0-9 -]{6,11}[0-9]").unwrap(),
        ),
    ]
});

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &GulfCooperationCouncil,
            &[
                ("1234567897", "SA_ID"),
                ("2123456788", "SA_ID"),
                ("784-1990-1234567-6", "UAE_ID"),
                ("SA26 1234 5678 9012 3456 7890", "IBAN"),
                ("AE841234567890123456789", "IBAN"),
                ("QA41BANK123456789012345678901", "IBAN"),
                ("KW92BANK1234567890123456789012", "IBAN"),
                ("BH72BANK12345678901234", "IBAN"),
                ("OM311234567890123456789", "IBAN"),
                ("+966 50 123 4567", "PHONE"),
            ],
            &[
                "1234567898",
                "01234567897",
                "3123456786",
                "784-1990-1234567-7",
                "784-1990-1234567-60",
                "SA2512345678901234567890",
                "XAE841234567890123456789",
                "DE89370400440532013000",
                "+91 98765 43210",
            ],
        );
    }
}
