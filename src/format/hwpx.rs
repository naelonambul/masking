use super::{
    FormatError,
    package::{Element, Markdown, attr},
    xml,
};

pub(super) fn section(path: &str) -> Option<u32> {
    let number = path
        .strip_prefix("Contents/section")?
        .strip_suffix(".xml")?;
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

pub(super) fn render(
    mut sections: Vec<(u32, String)>,
    hpf: Option<&str>,
    output: &mut Markdown,
) -> Result<(), FormatError> {
    sections.sort_unstable_by_key(|(number, _)| *number);
    if sections.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(FormatError::FormatMismatch);
    }
    if let Some(hpf) = hpf
        && let Some(order) = reading_order(hpf)?
    {
        let mut files = sections
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>();
        for number in order {
            let input = files
                .remove(&number)
                .ok_or(FormatError::IncompleteExtraction)?;
            output.parse(&input, &["sec"], element)?;
        }
        return Ok(());
    }
    for (_, input) in sections {
        output.parse(&input, &["sec"], element)?;
    }
    Ok(())
}

// Some minimal HWPX producers omit the manifest. When present, only
// referenced section parts belong to the reading order.
fn reading_order(hpf: &str) -> Result<Option<Vec<u32>>, FormatError> {
    use FormatError::{FormatMismatch, IncompleteExtraction};
    let mut manifest = false;
    let mut spine = false;
    let mut items = std::collections::BTreeMap::new();
    let mut refs = Vec::new();
    let mut stack = Vec::new();
    let max = super::limits::ExtractBudget::default().max_zip_entries;
    xml::parse(hpf, |node| {
        match node {
            xml::Node::Start(name, attrs) => {
                match (stack.last().map(String::as_str), name) {
                    (Some("package"), "manifest") => manifest = true,
                    (Some("package"), "spine") => spine = true,
                    (Some("manifest"), "item") => {
                        let href = attr(attrs, "href").ok_or(IncompleteExtraction)?;
                        let number = section(href).or_else(|| section(&format!("Contents/{href}")));
                        let id = attr(attrs, "id").ok_or(IncompleteExtraction)?;
                        if items.len() >= max || items.insert(id.to_owned(), number).is_some() {
                            return Err(FormatMismatch);
                        }
                    }
                    (Some("spine"), "itemref") => {
                        if refs.len() >= max {
                            return Err(FormatMismatch);
                        }
                        refs.push(attr(attrs, "idref").ok_or(IncompleteExtraction)?.to_owned());
                    }
                    _ => {}
                }
                stack.push(name.to_owned())
            }
            xml::Node::End(_) => {
                stack.pop();
            }
            _ => {}
        }
        Ok(())
    })?;
    if !manifest && !spine {
        return Ok(None);
    }
    let mut order = Vec::new();
    if spine {
        for id in refs {
            if let Some(n) = items.remove(&id).ok_or(IncompleteExtraction)? {
                order.push(n)
            }
        }
    } else {
        order.extend(items.into_values().flatten());
        order.sort_unstable();
    }
    if order.is_empty() {
        return Err(IncompleteExtraction);
    }
    Ok(Some(order))
}

fn element(name: &str, _: &[(String, String)]) -> Element {
    use Element::*;
    match name {
        "sec" | "section" | "run" | "subList" => Group,
        "deleteBegin" | "deleteEnd" => Unsupported,
        "p" => Paragraph,
        "t" => Text,
        "tab" | "lineBreak" => Space,
        "tbl" => Table,
        "tr" => Row,
        "tc" => Cell,
        _ => Skip,
    }
}
