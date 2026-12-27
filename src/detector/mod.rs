mod au;
mod ca;
mod cn;
mod eu;
mod gcc;
mod global;
mod india;
mod jp;
mod kr;
mod latam;
mod sea;
mod uk;
mod us;

use regex::Regex;
use std::str::FromStr;

#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub category: &'static str,
    pub deterministic: bool,
}

pub trait RegionDetector {
    fn code(&self) -> &'static str;
    fn detect(&self, text: &str) -> Vec<Span>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Kr,
    Us,
    Jp,
    Cn,
    Eu,
    Uk,
    Sea,
    Gcc,
    In,
    Ca,
    Au,
    Latam,
}

impl Region {
    pub const ALL: &'static [Region] = &[
        Self::Kr,
        Self::Us,
        Self::Jp,
        Self::Cn,
        Self::Eu,
        Self::Uk,
        Self::Sea,
        Self::Gcc,
        Self::In,
        Self::Ca,
        Self::Au,
        Self::Latam,
    ];

    fn detector(&self) -> &'static dyn RegionDetector {
        match self {
            Self::Kr => &kr::Korea,
            Self::Us => &us::UnitedStates,
            Self::Jp => &jp::Japan,
            Self::Cn => &cn::China,
            Self::Eu => &eu::EuropeanUnion,
            Self::Uk => &uk::UnitedKingdom,
            Self::Sea => &sea::SoutheastAsia,
            Self::Gcc => &gcc::GulfCooperationCouncil,
            Self::In => &india::India,
            Self::Ca => &ca::Canada,
            Self::Au => &au::Australia,
            Self::Latam => &latam::LatinAmerica,
        }
    }

    pub fn code(&self) -> &'static str {
        self.detector().code()
    }

    pub fn parse_list(value: &str) -> Result<Vec<Self>, &'static str> {
        if value.trim().eq_ignore_ascii_case("all") {
            return Ok(Self::ALL.to_vec());
        }
        let mut regions = Vec::new();
        if value.trim().eq_ignore_ascii_case("none") {
            return Ok(regions);
        }
        for code in value.split(',') {
            let region = code.trim().parse()?;
            if !regions.contains(&region) {
                regions.push(region);
            }
        }
        Ok(regions)
    }
}

impl FromStr for Region {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("GB") {
            return Ok(Self::Uk);
        }
        if value.eq_ignore_ascii_case("SA") {
            return Ok(Self::Gcc);
        }
        Self::ALL
            .iter()
            .copied()
            .find(|c| c.code().eq_ignore_ascii_case(value))
            .ok_or("Unsupported region code")
    }
}

pub fn detect(text: &str, regions: &[Region]) -> Vec<Span> {
    let mut spans = global::detect(text);
    for region in Region::ALL {
        if regions.contains(region) {
            spans.extend(region.detector().detect(text));
        }
    }
    spans
}

fn digits(value: &str) -> Vec<u32> {
    value.chars().filter_map(|c| c.to_digit(10)).collect()
}

fn luhn_valid(digits: &[u32]) -> bool {
    digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &n)| {
            if i % 2 == 0 {
                n
            } else {
                2 * n % 10 + 2 * n / 10
            }
        })
        .sum::<u32>()
        .is_multiple_of(10)
}

fn iban_regex(lengths: &[(&str, usize)]) -> Regex {
    // Match the exact length for each prefix so trailing words stay outside a spaced IBAN.
    let mut formats = Vec::new();
    for &(prefixes, length) in lengths {
        let mut pattern = format!("(?:{prefixes})[0-9]{{2}}");
        for offset in (4..length).step_by(4) {
            pattern.push_str(&format!(" ?[A-Z0-9]{{{}}}", (length - offset).min(4)));
        }
        formats.push(pattern);
    }
    Regex::new(&formats.join("|")).unwrap()
}

fn iban_mod97_valid(value: &str) -> bool {
    // Rules match an unbroken four-character header followed by the BBAN.
    value[4..]
        .bytes()
        .chain(value[..4].bytes())
        .fold(0u32, |rem, b| match b {
            b' ' => rem,
            b'0'..=b'9' => (rem * 10 + u32::from(b - b'0')) % 97,
            _ => (rem * 100 + u32::from(b - b'A' + 10)) % 97,
        })
        == 1
}

fn valid_date(year: u32, month: u32, day: u32) -> bool {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=days).contains(&day)
}

fn scan(
    text: &str,
    rules: &[(&'static str, Regex)],
    classify: fn(&'static str, &str) -> Option<&'static str>,
) -> Vec<Span> {
    let mut spans = Vec::new();
    for &(kind, ref regex) in rules {
        let mut offset = 0;
        while let Some(m) = regex.find_at(text, offset) {
            let start = m.start();
            let end = m.end();
            let adjacent = |b: &u8| match kind {
                "EMAIL" => false,
                "CN_ID" | "IBAN" | "VAT" | "NINO" | "NRIC" | "IN_PAN" | "MX_CURP" => {
                    b.is_ascii_alphanumeric()
                }
                _ => b.is_ascii_digit(),
            };
            let embedded = text.as_bytes()[..start].last().is_some_and(adjacent)
                || text.as_bytes().get(end).is_some_and(adjacent);
            offset = end;
            if !embedded && let Some(category) = classify(kind, m.as_str()) {
                spans.push(Span {
                    start,
                    end,
                    category,
                    deterministic: true,
                });
            } else {
                // A preceding number can look like the first group of an identifier.
                let separator = match kind {
                    "CARD" | "MY_NUMBER" | "JP_CORP_NO" | "NHS" => m.as_str().find(' '),
                    "CA_SIN" | "AU_TFN" | "AU_ABN" | "AADHAAR" => m.as_str().find([' ', '-']),
                    _ => None,
                };
                if let Some(index) = separator {
                    offset = start + index + 1;
                }
            }
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn check(detector: &impl RegionDetector, valid: &[(&str, &str)], invalid: &[&str]) {
        for &(value, kind) in valid {
            let text = format!("값 {value} 끝");
            let spans = detector.detect(&text);
            assert_eq!(spans.len(), 1, "{value}");
            let span = spans[0];
            assert_eq!((&text[span.start..span.end], span.category), (value, kind));
            assert!(span.deterministic);
        }
        for &value in invalid {
            assert!(detector.detect(value).is_empty(), "{value}");
        }
    }
    #[test]
    fn isolation() {
        for (region, value) in [
            (Region::Kr, "900101-1234567"),
            (Region::Us, "123-45-6789"),
            (Region::Jp, "123456789018"),
            (Region::Cn, "11010519491231002X"),
            (Region::Eu, "DE123456789"),
            (Region::Uk, "AB123456C"),
            (Region::Sea, "S1234567D"),
            (Region::Gcc, "784-1990-1234567-6"),
            (Region::In, "ABCPA1234Z"),
            (Region::Ca, "130-692-544"),
            (Region::Au, "51 824 753 556"),
            (Region::Latam, "529.982.247-25"),
        ] {
            assert!(detect(value, &[]).is_empty());
            for &other in Region::ALL {
                assert_eq!(
                    detect(value, &[other]).len(),
                    usize::from(region == other),
                    "{value} {other:?}"
                );
            }
        }
    }
    #[test]
    fn selection() {
        let categories = |regions: &[Region]| {
            detect("a@example.com 900101-1234567 123-45-6789", regions)
                .into_iter()
                .map(|s| s.category)
                .collect::<Vec<_>>()
        };
        assert_eq!(categories(&[]), ["EMAIL"]);
        assert_eq!(categories(&[Region::Kr]), ["EMAIL", "RRN"]);
        assert_eq!(categories(&[Region::Us]), ["EMAIL", "SSN"]);
        assert_eq!(
            categories(&[Region::Us, Region::Kr, Region::Us]),
            ["EMAIL", "RRN", "SSN"]
        );
    }
}
