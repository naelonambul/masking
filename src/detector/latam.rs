use super::{RegionDetector, Span, digits, scan, valid_date};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct LatinAmerica;
impl RegionDetector for LatinAmerica {
    fn code(&self) -> &'static str {
        "LATAM"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, |kind, value| {
            let valid = match kind {
                "BR_CPF" => brazil_valid(&digits(value), &[11, 10, 9, 8, 7, 6, 5, 4, 3, 2]),
                "BR_CNPJ" => brazil_valid(&digits(value), &[6, 5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2]),
                "MX_CURP" => {
                    let century = if value.as_bytes()[16].is_ascii_digit() {
                        1900
                    } else {
                        2000
                    };
                    valid_date(
                        century + value[4..6].parse::<u32>().unwrap(),
                        value[6..8].parse().unwrap(),
                        value[8..10].parse().unwrap(),
                    )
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
            "BR_CPF",
            Regex::new(r"[0-9]{3}\.[0-9]{3}\.[0-9]{3}-[0-9]{2}").unwrap(),
        ),
        (
            "BR_CNPJ",
            Regex::new(r"[0-9]{2}\.[0-9]{3}\.[0-9]{3}/[0-9]{4}-[0-9]{2}").unwrap(),
        ),
        (
            "MX_CURP",
            Regex::new(r"[A-Z][AEIOUX][A-Z]{2}[0-9]{6}[HM](?:AS|BC|BS|CC|CL|CM|CS|CH|DF|DG|GT|GR|HG|JC|MC|MN|MS|NT|NL|OC|PL|QT|QR|SP|SL|SR|TC|TS|TL|VZ|YN|ZS|NE)[B-DF-HJ-NP-TV-Z]{3}[A-Z0-9][0-9]").unwrap(),
        ),
        (
            "PHONE",
            Regex::new(r"\+(?:55|52|54|56|57)[ -]?[0-9][0-9 -]{7,13}[0-9]").unwrap(),
        ),
    ]
});

fn brazil_valid(digits: &[u32], weights: &[u32]) -> bool {
    if digits.iter().all(|&n| n == digits[0]) {
        return false;
    }
    // The first check skips the initial weight. The second includes the first check digit.
    [&weights[1..], weights].into_iter().all(|w| {
        let sum: u32 = digits.iter().zip(w).map(|(n, k)| n * k).sum();
        let check = match sum % 11 {
            0 | 1 => 0,
            remainder => 11 - remainder,
        };
        check == digits[w.len()]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers() {
        super::super::tests::check(
            &LatinAmerica,
            &[
                ("529.982.247-25", "BR_CPF"),
                ("04.252.011/0001-10", "BR_CNPJ"),
                ("GODE561231HDFRRN09", "MX_CURP"),
                ("GODE000229MNERRNA1", "MX_CURP"),
                ("+55 11 91234-5678", "PHONE"),
                ("+52 55 1234 5678", "PHONE"),
            ],
            &[
                "529.982.247-26",
                "529.982.247-15",
                "0529.982.247-25",
                "111.111.111-11",
                "04.252.011/0001-11",
                "04.252.011/0001-20",
                "00.000.000/0000-00",
                "GODE561231HZZRRN09",
                "GODE560231HDFRRN09",
                "GODE000229HDFRRN09",
                "XGODE561231HDFRRN09",
                "GODE561231HDFRRN09Z",
                "ABCPA1234Z",
            ],
        );
    }
}
