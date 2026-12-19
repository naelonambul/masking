use super::{RegionDetector, Span, digits, luhn_valid, scan};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Canada;
impl RegionDetector for Canada {
    fn code(&self) -> &'static str {
        "CA"
    }
    fn detect(&self, text: &str) -> Vec<Span> {
        scan(text, &RULES, |kind, value| {
            let valid = match kind {
                "CA_SIN" => luhn_valid(&digits(value)),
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
            "CA_SIN",
            Regex::new(r"[1-79][0-9]{2}[ -][0-9]{3}[ -][0-9]{3}").unwrap(),
        ),
        (
            "PHONE",
            Regex::new(r"(?:\+1[ -]?(?:\([2-9][0-9]{2}\)|[2-9][0-9]{2})[ -]?[2-9][0-9]{2}[ -]?[0-9]{4}|(?:\([2-9][0-9]{2}\) ?|[2-9][0-9]{2}[ -])[2-9][0-9]{2}[ -][0-9]{4})").unwrap(),
        ),
    ]
});

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sin_after_numeric_prefix() {
        for text in ["124-130-692-544", "124 130-692-544"] {
            let spans = Canada.detect(text);
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].category, "CA_SIN");
            assert_eq!(&text[spans[0].start..spans[0].end], "130-692-544");
        }
    }

    #[test]
    fn identifiers() {
        super::super::tests::check(
            &Canada,
            &[
                ("130-692-544", "CA_SIN"),
                ("912 345 675", "CA_SIN"),
                ("+1 (416) 555-0100", "PHONE"),
                ("+14165550100", "PHONE"),
                ("(604) 555-0100", "PHONE"),
                ("514-555-0100", "PHONE"),
            ],
            &[
                "130-692-545",
                "130692544",
                "0130-692-544",
                "046-454-286",
                "812-345-676",
                "114-555-0100",
                "(416) 155-0100",
                "123-45-6789",
            ],
        );
    }
}
