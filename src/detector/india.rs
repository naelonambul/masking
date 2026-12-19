use super::{RegionDetector, Span, digits, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct India;
impl RegionDetector for India {
    fn code(&self) -> &'static str {
        "IN"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, |kind, value| {
            let valid = match kind {
                "AADHAAR" => verhoeff_valid(&digits(value)),
                "IN_PAN" => true,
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
            "AADHAAR",
            Regex::new(r"[2-9][0-9]{3}(?:[ -][0-9]{4}[ -][0-9]{4}|[0-9]{8})").unwrap(),
        ),
        (
            "IN_PAN",
            Regex::new(r"[A-Z]{3}[ABCFGHLJPT][A-Z][0-9]{4}[A-Z]").unwrap(),
        ),
        (
            "PHONE",
            Regex::new(r"\+91[ -]?[6-9][0-9]{4}[ -]?[0-9]{5}").unwrap(),
        ),
    ]
});

fn verhoeff_valid(digits: &[u32]) -> bool {
    const PRODUCT: [[usize; 10]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
        [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
        [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
        [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
        [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
        [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
        [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
        [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
    ];
    const PERMUTATION: [[usize; 10]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
        [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
        [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
        [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
        [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
        [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
        [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
    ];
    digits.iter().rev().enumerate().fold(0, |state, (i, &n)| {
        PRODUCT[state][PERMUTATION[i % 8][n as usize]]
    }) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &India,
            &[
                ("2345 6789 0124", "AADHAAR"),
                ("2345-6789-0124", "AADHAAR"),
                ("234567890124", "AADHAAR"),
                ("ABCPA1234Z", "IN_PAN"),
                ("+91 98765 43210", "PHONE"),
            ],
            &[
                "234567890125",
                "123456789012",
                "0234567890124",
                "2345 6789 01240",
                "ABCZA1234Z",
                "XABCPA1234Z",
                "ABCPA1234Z9",
                "+91 58765 43210",
                "784-1990-1234567-6",
            ],
        );
    }
}
