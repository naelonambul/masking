use crate::{
    detector::{self, Region, Span},
    llm::{ExtractError, SpanExtractor},
};
use std::collections::{BTreeMap, HashMap};

pub type Counts = BTreeMap<String, usize>;

#[derive(Default)]
struct EntityRegistry<'a> {
    entities: HashMap<&'a str, (&'static str, usize)>,
    next: Counts,
    counts: Counts,
}
impl<'a> EntityRegistry<'a> {
    fn replace(&mut self, value: &'a str, kind: &'static str) -> String {
        let (kind, id) = *self.entities.entry(value.trim()).or_insert_with(|| {
            let n = self.next.entry(kind.into()).or_default();
            *n += 1;
            (kind, *n)
        });
        *self.counts.entry(kind.into()).or_default() += 1;
        format!("[{kind}_{id}]")
    }
}

fn render(text: &str, spans: Vec<Span>) -> (String, Counts) {
    let mut registry = EntityRegistry::default();
    let output = render_segment(text, spans, &mut registry);
    (output, registry.counts)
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

async fn matches(
    text: &str,
    ends: &[usize],
    regions: &[Region],
    model: &impl SpanExtractor,
    mut progress: impl FnMut(),
) -> Result<Vec<Span>, ExtractError> {
    // Scan across hard chunk boundaries, then merge model matches in document coordinates.
    let mut spans = detector::detect(text, regions);
    let mut known = BTreeMap::new();
    let mut start = 0;
    for &end in ends {
        const CONTEXT: usize = 64;
        let left = text[..start]
            .char_indices()
            .rev()
            .nth(CONTEXT - 1)
            .map_or(0, |(i, _)| i);
        let right = text[end..]
            .char_indices()
            .nth(CONTEXT)
            .map_or(text.len(), |(i, _)| end + i);
        let chunk = &text[left..right];
        let entities = model.extract(chunk).await?;

        for entity in &entities {
            let value = entity.text.trim();
            let category = entity.kind()?;
            if value.is_empty() || !chunk.contains(value) {
                return Err(ExtractError::Invalid);
            }
            known.entry(value.to_owned()).or_insert(category);
        }
        progress();
        start = end;
    }
    // A name may be recognized only once, even late in the document.
    if !known.is_empty() {
        let matcher =
            aho_corasick::AhoCorasick::new(known.keys()).map_err(|_| ExtractError::Invalid)?;
        let categories: Vec<_> = known.into_values().collect();
        for m in matcher.find_overlapping_iter(text) {
            if spans.len() >= 1_000_000 {
                return Err(ExtractError::Invalid);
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

pub async fn mask(
    text: &str,
    ends: &[usize],
    regions: &[Region],
    model: &impl SpanExtractor,
    progress: impl FnMut(),
) -> Result<(String, Counts), ExtractError> {
    Ok(render(
        text,
        matches(text, ends, regions, model, progress).await?,
    ))
}

// Keep offsets separately so embedded newlines and model matches spanning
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
    pub async fn mask_segments(
        &self,
        max: usize,
        regions: &[Region],
        model: &impl SpanExtractor,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<(Vec<String>, Counts), ExtractError> {
        let chunks = crate::text::chunk_ends(&self.text, max);
        progress(0, chunks.len());
        let mut done = 0;
        let mut spans = matches(&self.text, &chunks, regions, model, || {
            done += 1;
            progress(done, chunks.len());
        })
        .await?;
        spans.sort_unstable_by_key(|s| s.start);
        let mut registry = EntityRegistry::default();
        let mut output = Vec::with_capacity(self.ends.len());
        let mut start = 0;
        let mut first = 0;
        for &end in &self.ends {
            while first < spans.len() && spans[first].end <= start {
                first += 1
            }
            let local = spans[first..]
                .iter()
                .take_while(|s| s.start < end)
                .filter(|s| s.end > start && end > start)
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
    use crate::{llm::Entity, text::chunk_ends};
    struct Model;
    impl SpanExtractor for Model {
        async fn extract(&self, text: &str) -> Result<Vec<Entity>, ExtractError> {
            if text.starts_with("**") {
                return Ok(vec![]);
            }
            Ok(["홍길동", "홍길", "010-1234-5678"]
                .into_iter()
                .filter(|v| text.contains(v))
                .map(|v| Entity {
                    text: format!(" {v} "),
                    category: "PERSON".into(),
                })
                .collect())
        }
    }
    #[tokio::test]
    async fn preserves_structure_and_resolves_overlaps() {
        let input = "{\"name\":\"홍길동\"}\r\n홍길동,010-1234-5678\n**홍길동**\n";
        let ends = chunk_ends(input, 18);
        assert!(ends.len() >= 3);
        let (out, counts) = mask(input, &ends, &[Region::Kr], &Model, || {})
            .await
            .unwrap();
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
            render(text, detector::detect(text, &[Region::Kr])).0,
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

    #[tokio::test]
    async fn name_across_hard_boundary() {
        let prefix = "가".repeat(99);
        let suffix = "🙂".repeat(98);
        let input = format!("{prefix}홍길동{suffix}");
        let ends = chunk_ends(&input, 100);
        assert_eq!(&input[..ends[0]], format!("{prefix}홍"));
        let (out, counts) = mask(&input, &ends, &[Region::Kr], &Model, || {})
            .await
            .unwrap();
        assert_eq!(out, format!("{prefix}[PERSON_1]{suffix}"));
        assert_eq!(counts["PERSON"], 1);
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
        assert_eq!(render(text, spans).0, "[ACCOUNT_1]");
        let md = "**a@example.com** | `a@example.com`";
        assert_eq!(
            render(md, detector::detect(md, &[Region::Kr])).0,
            "**[EMAIL_1]** | `[EMAIL_1]`"
        );
    }
    #[tokio::test]
    async fn hard_split() {
        let text = "가010-1234-5678나";
        assert_eq!(
            mask(text, &chunk_ends(text, 4), &[Region::Kr], &Model, || {})
                .await
                .unwrap()
                .0,
            "가[PHONE_1]나"
        );
    }
}
