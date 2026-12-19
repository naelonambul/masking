use super::{RegionDetector, Span, digits, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Australia;
impl RegionDetector for Australia {
    fn code(&self) -> &'static str {
        "AU"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, |kind, value| {
            let valid = match kind {
                "AU_TFN" => weighted_sum(value, &[1, 4, 3, 7, 5, 8, 6, 9, 10]).is_multiple_of(11),
                // Subtracting one from the first digit reduces the weighted sum by ten.
                "AU_ABN" => {
                    weighted_sum(value, &[10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19]) % 89 == 10
                }
                "PHONE" => true,
                _ => false,
            };
            valid.then_some(kind)
        })
    }
}

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    vec![
        (
            "AU_TFN",
            Regex::new(r"[0-9]{3}[ -][0-9]{3}[ -][0-9]{3}").unwrap(),
        ),
        (
            "AU_ABN",
            Regex::new(r"[0-9]{2}[ -][0-9]{3}[ -][0-9]{3}[ -][0-9]{3}").unwrap(),
        ),
        (
            "PHONE",
            Regex::new(r"(?:\+61[ -]?4[0-9]{2}[ -]?[0-9]{3}[ -]?[0-9]{3}|04[0-9]{2}[ -][0-9]{3}[ -][0-9]{3}|\+61[ -]?[2378][ -]?[0-9]{4}[ -]?[0-9]{4})").unwrap(),
        ),
    ]
});

fn weighted_sum(value: &str, weights: &[u32]) -> u32 {
    digits(value).iter().zip(weights).map(|(n, w)| n * w).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &Australia,
            &[
                ("123 456 782", "AU_TFN"),
                ("51-824-753-556", "AU_ABN"),
                ("+61 412 345 678", "PHONE"),
                ("0412-345-678", "PHONE"),
                ("+61 2 1234 5678", "PHONE"),
            ],
            &[
                "123 456 783",
                "0123 456 782",
                "51 824 753 557",
                "51-824-753-5560",
                "0412345678",
                "+61 5 1234 5678",
                "130-692-544",
            ],
        );
    }
}
