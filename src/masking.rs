use crate::detector::{self, Region, Span};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

const MAX_MATCHES: usize = 1_000_000;
const CATEGORIES: &str = "PERSON|ORG|ADDRESS|ACCOUNT|DRIVER_LICENSE|PASSPORT|VEHICLE|RRN|PHONE|EMAIL|CARD|BRN|CRN|SSN|EIN|MY_NUMBER|JP_CORP_NO|CN_ID|IBAN|VAT|NINO|NHS|NRIC|MYKAD|SA_ID|UAE_ID|AADHAAR|IN_PAN|CA_SIN|AU_TFN|AU_ABN|BR_CPF|BR_CNPJ|MX_CURP|OTHER_PII";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub text: String,
    pub category: String,
}

pub type Counts = BTreeMap<String, usize>;

#[derive(Default)]
struct EntityRegistry<'a> {
    aliases: HashMap<&'a str, &'a str>,
    entities: HashMap<&'a str, (&'static str, usize)>,
    next: Counts,
    counts: Counts,
}
impl<'a> EntityRegistry<'a> {
    fn replace(&mut self, value: &'a str, kind: &'static str) -> String {
        let value = value.trim();
        let value = if kind == "PERSON" {
            self.aliases.get(value).copied().unwrap_or(value)
        } else {
            value
        };
        let (kind, id) = *self.entities.entry(value).or_insert_with(|| {
            let n = self.next.entry(kind.into()).or_default();
            *n += 1;
            (kind, *n)
        });
        *self.counts.entry(kind.into()).or_default() += 1;
        format!("[{kind}_{id}]")
    }
}

fn render_segment<'a>(
    text: &'a str,
    mut spans: Vec<Span>,
    registry: &mut EntityRegistry<'a>,
) -> String {
    spans.sort_unstable_by_key(|s| (s.start, s.category));
    let mut spans = spans.into_iter().peekable();
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(first) = spans.next() {
        let mut winner = first;
        let mut end = first.end;
        // Cover crossing spans in full, using the highest-priority category.
        while let Some(next) = spans.next_if(|s| s.start < end) {
            if (next.end - next.start, next.deterministic)
                > (winner.end - winner.start, winner.deterministic)
            {
                winner = next;
            }
            end = end.max(next.end);
        }
        output.push_str(&text[cursor..first.start]);
        output.push_str(&registry.replace(&text[first.start..end], winner.category));
        cursor = end;
    }
    output.push_str(&text[cursor..]);
    output
}

fn latin_alias(after: &str) -> Option<(&str, usize)> {
    static NAME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[ \t]*([(（])[ \t]*([A-Za-z]+(?:-[A-Za-z]+)*(?:[ \t]+[A-Za-z]+(?:-[A-Za-z]+)*){1,3})[ \t]*([)）])").unwrap()
    });
    let m = NAME.captures(after)?;
    if !matches!((&m[1], &m[3]), ("(", ")") | ("（", "）")) {
        return None;
    }
    let name = m.get(2)?.as_str();
    const EXCLUDED: &str = "ceo cto cfo coo vp director manager engineer lead team dept department sales hr it legal finance admin inc ltd llc corp co korea us kr president chief officer executive assistant senior staff marketing operations support development research company group division office";
    for token in name.split([' ', '\t', '-']) {
        if EXCLUDED
            .split_whitespace()
            .any(|word| token.eq_ignore_ascii_case(word))
        {
            return None;
        }
    }
    Some((name, m.get(0)?.end()))
}

fn matches<'a>(
    text: &'a str,
    registry: &mut EntityRegistry<'a>,
    regions: &[Region],
    entities: &'a [Entity],
) -> Result<Vec<Span>, &'static str> {
    let mut spans = detector::detect(text, regions);
    let mut known = BTreeMap::new();
    for entity in entities {
        let category = CATEGORIES
            .split('|')
            .find(|&c| c == entity.category)
            .ok_or("Invalid span category")?;
        let mut value = entity.text.trim();
        if value.is_empty() {
            return Err("Empty span text");
        }
        if category == "PERSON"
            && let Some(i) = value.find(['(', '（'])
            && i > 0
            && let Some((alias, len)) = latin_alias(&value[i..])
            && i + len == value.len()
        {
            value = value[..i].trim_end_matches([' ', '\t']);
            registry.aliases.entry(alias).or_insert(value);
            known.insert(alias, "PERSON");
        }
        known.entry(value).or_insert(category);
    }
    // Avoid expensive DFA construction for long, repetitive caller patterns.
    let mut builder = aho_corasick::AhoCorasick::builder();
    builder.kind(Some(aho_corasick::AhoCorasickKind::ContiguousNFA));
    if !known.is_empty() && text.contains(['(', '（']) {
        let people = known
            .iter()
            .filter(|(_, kind)| **kind == "PERSON")
            .map(|(name, _)| name);
        let matcher = builder
            .build(people)
            .map_err(|_| "Cannot build span matcher")?;
        for (index, m) in matcher.find_overlapping_iter(text).enumerate() {
            if index >= MAX_MATCHES {
                return Err("Too many span matches");
            }
            if let Some((alias, _)) = latin_alias(&text[m.end()..]) {
                registry
                    .aliases
                    .entry(alias)
                    .or_insert(&text[m.start()..m.end()]);
                known.insert(alias, "PERSON");
            }
        }
    }
    // A name may be recognized only once, even late in the document.
    if !known.is_empty() {
        let matcher = builder
            .build(known.keys())
            .map_err(|_| "Cannot build span matcher")?;
        let categories: Vec<_> = known.into_values().collect();
        for m in matcher.find_overlapping_iter(text) {
            if spans.len() >= MAX_MATCHES {
                return Err("Too many span matches");
            }
            spans.push(Span {
                start: m.start(),
                end: m.end(),
                category: categories[m.pattern().as_usize()],
                deterministic: false,
            });
        }
    }
    Ok(spans)
}

pub fn mask(
    text: &str,
    regions: &[Region],
    entities: &[Entity],
) -> Result<(String, Counts), &'static str> {
    let mut registry = EntityRegistry::default();
    let spans = matches(text, &mut registry, regions, entities)?;
    Ok((render_segment(text, spans, &mut registry), registry.counts))
}

// Keep offsets separately so embedded newlines and matches spanning
// multiple fields cannot corrupt the structure of the serialized document.
#[derive(Default)]
pub struct Segments {
    text: String,
    ends: Vec<usize>,
}
impl Segments {
    pub fn push(&mut self, value: &str) {
        self.text.push_str(value);
        self.ends.push(self.text.len());
        self.text.push('\n');
    }
    pub fn mask_segments(
        &self,
        regions: &[Region],
        entities: &[Entity],
    ) -> Result<(Vec<String>, Counts), &'static str> {
        let mut registry = EntityRegistry::default();
        let mut spans = matches(&self.text, &mut registry, regions, entities)?;
        spans.sort_unstable_by_key(|s| s.start);
        let mut output = Vec::with_capacity(self.ends.len());
        let mut start = 0;
        let mut pending = spans.into_iter().peekable();
        let mut active = Vec::new();
        let mut remaining = MAX_MATCHES;
        for &end in &self.ends {
            if start == end {
                output.push(String::new());
                start = end + 1;
                continue;
            }
            // A long match must not keep expired matches in subsequent fields.
            while let Some(span) = pending.next_if(|s| s.start < end) {
                active.push(span);
            }
            active.retain(|s| s.end > start);
            remaining = remaining
                .checked_sub(active.len())
                .ok_or("Too many span matches")?;
            let local = active
                .iter()
                .map(|s| Span {
                    start: s.start.saturating_sub(start),
                    end: s.end.min(end) - start,
                    ..*s
                })
                .collect();
            output.push(render_segment(&self.text[start..end], local, &mut registry));
            start = end + 1;
        }
        Ok((output, registry.counts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(text: &str, spans: Vec<Span>) -> String {
        render_segment(text, spans, &mut EntityRegistry::default())
    }

    fn people() -> Vec<Entity> {
        [
            "김민수 (Kim Min-su)",
            "이지수 (Lee Jisu) (private)",
            "박지민",
            "홍길동",
            "홍길",
            "010-1234-5678",
        ]
        .into_iter()
        .map(|v| Entity {
            text: format!(" {v} "),
            category: "PERSON".into(),
        })
        .collect()
    }
    #[test]
    fn bilingual_aliases() {
        let input = "Park Jimin 박지민 (Park Jimin) 박지민（Park Ji-min） Park Jimin";
        let (out, counts) = mask(input, &[], &people()).unwrap();
        assert_eq!(
            out,
            "[PERSON_1] [PERSON_1] ([PERSON_1]) [PERSON_1]（[PERSON_1]） [PERSON_1]"
        );
        assert_eq!(counts["PERSON"], 6);
        let whole = "김민수 (Kim Min-su) Kim Min-su";
        assert_eq!(
            mask(whole, &[], &people()).unwrap().0,
            "[PERSON_1] ([PERSON_1]) [PERSON_1]"
        );
        let extended = "이지수 (Lee Jisu) (private)";
        assert_eq!(mask(extended, &[], &people()).unwrap().0, "[PERSON_1]");
        for other in [
            "Sales Team",
            "HR Director",
            "IT Manager",
            "Acme Inc",
            "CEO",
            "Park",
            "Park 1",
            "Korea Sales",
            "A B C D E",
            "Tech-Lead Kim",
        ] {
            let input = format!("박지민 ({other})");
            assert_eq!(
                mask(&input, &[], &people()).unwrap().0,
                format!("[PERSON_1] ({other})")
            );
        }
    }

    #[test]
    fn preserves_structure_and_resolves_overlaps() {
        let input = "{\"name\":\"홍길동\"}\r\n홍길동,010-1234-5678\n**홍길동**\n";
        let (out, counts) = mask(input, &[Region::Kr], &people()).unwrap();
        assert_eq!(
            out,
            "{\"name\":\"[PERSON_1]\"}\r\n[PERSON_1],[PHONE_1]\n**[PERSON_1]**\n"
        );
        assert_eq!(counts["PERSON"], 3);
        assert_eq!(counts["PHONE"], 1);
    }
    #[test]
    fn compact_identifiers_require_digit_boundaries_and_valid_checksum() {
        let text = "가01012345678나0101234567다4111111111111111라";
        assert_eq!(
            render(text, detector::detect(text, &[Region::Kr])),
            "가[PHONE_1]나[PHONE_2]다[CARD_1]라"
        );
        for invalid in [
            "001012345678",
            "010123456789",
            "14111111111111111",
            "41111111111111110",
            "4111111111111112",
        ] {
            assert!(
                detector::detect(invalid, &[Region::Kr]).is_empty(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn long_match_across_fields_with_shorter_matches() {
        let mut segments = Segments::default();
        for _ in 0..10_000 {
            segments.push("Alice");
        }
        let entities = [
            Entity {
                text: segments.text.clone(),
                category: "PERSON".into(),
            },
            Entity {
                text: "Ali".into(),
                category: "ORG".into(),
            },
        ];
        let (values, counts) = segments.mask_segments(&[], &entities).unwrap();
        assert_eq!(counts["PERSON"], 10_000);
        assert!(values.iter().all(|v| v == "[PERSON_1]"));
    }

    #[test]
    fn crossing() {
        let text = "prefix010-1234-5678";
        let mut spans = detector::detect(text, &[Region::Kr]);
        spans.push(Span {
            start: 0,
            end: 14,
            category: "ACCOUNT",
            deterministic: false,
        });
        assert_eq!(render(text, spans), "[ACCOUNT_1]");
        let md = "**a@example.com** | `a@example.com`";
        assert_eq!(
            render(md, detector::detect(md, &[Region::Kr])),
            "**[EMAIL_1]** | `[EMAIL_1]`"
        );
    }
}
