use super::{
    FormatError::{self, FormatMismatch, IncompleteExtraction},
    package::{Markdown, attr},
    xml::{self, Node},
};
use std::collections::{HashMap, HashSet};

fn resolve(base: &str, reference: &str) -> Result<String, FormatError> {
    let reference = reference.trim();
    if reference.contains(['\\', ':', '\0'])
        || reference.split('/').any(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "" | "."
                    | ".."
                    | "attachments"
                    | "attachments.xml"
                    | "signs"
                    | "signatures"
                    | "signatures.xml"
                    | "res"
            )
        })
    {
        return Err(FormatMismatch);
    }
    Ok(match base.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/{reference}"),
        None => reference.to_owned(),
    })
}

pub(super) fn render(
    parts: &HashMap<String, Vec<u8>>,
    output: &mut Markdown,
) -> Result<(), FormatError> {
    let read = |path: &str| {
        std::str::from_utf8(parts.get(path).ok_or(IncompleteExtraction)?)
            .map_err(|_| FormatError::InvalidEncoding)
    };
    let mut seen = HashSet::new();
    let mut page = 0;
    let mut root = String::new();
    let mut has_root = false;
    xml::paths(read("OFD.xml")?, |path, node| {
        if path == "/OFD/DocBody" {
            match node {
                Node::Start(..) => has_root = false,
                Node::End(_) if !has_root => return Err(IncompleteExtraction),
                _ => {}
            }
        }
        if path != "/OFD/DocBody/DocRoot" {
            return Ok(());
        }
        match node {
            Node::Start(..) => {
                if has_root {
                    return Err(FormatMismatch);
                }
                has_root = true;
                root.clear();
            }
            Node::Text(s) => root.push_str(s),
            Node::End(_) => {
                let document = resolve("", &root)?;
                if !seen.insert(document.clone()) {
                    return Err(FormatMismatch);
                }
                let before = page;
                xml::paths(read(&document)?, |path, node| {
                    if path == "/Document/Pages/Page"
                        && let Node::Start(_, attrs) = node
                    {
                        let location = resolve(
                            &document,
                            attr(attrs, "BaseLoc").ok_or(IncompleteExtraction)?,
                        )?;
                        if !seen.insert(location.clone()) {
                            return Err(FormatMismatch);
                        }
                        page += 1;
                        output.heading("Page", page)?;
                        render_page(read(&location)?, output)?;
                    }
                    Ok(())
                })?;
                if page == before {
                    return Err(IncompleteExtraction);
                }
            }
        }
        Ok(())
    })?;
    if page == 0 {
        return Err(IncompleteExtraction);
    }
    Ok(())
}

fn render_page(input: &str, output: &mut Markdown) -> Result<(), FormatError> {
    use super::package::Element::*;
    output.parse(input, &["Page", "Content"], |name, attrs| {
        if matches!(attr(attrs, "Visible"), Some("false" | "0"))
            || attr(attrs, "Alpha") == Some("0")
        {
            return Skip;
        }
        match name {
            "Layer" | "PageBlock" => Group,
            "TextObject" => Paragraph,
            "TextCode" => Text,
            _ => Skip,
        }
    })
}
