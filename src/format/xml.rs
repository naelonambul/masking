use super::{
    FormatError::{self, UnsafeXml},
    limits::ExtractBudget,
};
use quick_xml::{Reader, events::Event};

pub(super) enum Node<'a> {
    Start(&'a str, &'a [(String, String)]),
    Text(&'a str),
    End(&'a str),
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}
pub(super) fn parse(
    input: &str,
    mut visit: impl FnMut(Node<'_>) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    qualified(input, |node| {
        visit(match node {
            Node::Start(name, attrs) => Node::Start(local(name), attrs),
            Node::End(name) => Node::End(local(name)),
            Node::Text(s) => Node::Text(s),
        })
    })
}

fn valid(s: &str) -> bool {
    !s.chars()
        .any(|c| matches!(c,'\0'..='\x08'|'\x0b'|'\x0c'|'\x0e'..='\x1f'|'\u{fffe}'|'\u{ffff}'))
}
fn name(bytes: &[u8]) -> Result<&str, FormatError> {
    let s = std::str::from_utf8(bytes).map_err(|_| UnsafeXml)?;
    if s.split(':').count() > 2
        || s.split(':').any(|part| {
            part.is_empty()
                || part.chars().enumerate().any(|(i, c)| {
                    !(c == '_'
                        || c.is_alphabetic()
                        || i > 0
                            && (c.is_alphanumeric()
                                || matches!(c, '-' | '.' | '\u{b7}' | '\u{300}'..='\u{36f}')))
                })
        })
    {
        return Err(UnsafeXml);
    }
    Ok(s)
}

pub(super) fn qualified(
    input: &str,
    mut visit: impl FnMut(Node<'_>) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    let limits = ExtractBudget::default();
    let mut reader = Reader::from_str(input.trim_start_matches('\u{feff}'));
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    let mut depth = 0usize;
    let mut root = false;
    let mut declaration = false;
    loop {
        match reader.read_event().map_err(|_| UnsafeXml)? {
            Event::Start(tag) => {
                if (depth == 0 && root) || depth >= limits.max_xml_depth {
                    return Err(UnsafeXml);
                }
                root = true;
                depth += 1;
                let mut attrs = Vec::new();
                for item in tag.attributes() {
                    if attrs.len() >= limits.max_xml_attrs {
                        return Err(UnsafeXml);
                    }
                    let a = item.map_err(|_| UnsafeXml)?;
                    if a.value.contains(&b'<') {
                        return Err(UnsafeXml);
                    }
                    let v = a.unescape_value().map_err(|_| UnsafeXml)?;
                    if !valid(&v) {
                        return Err(UnsafeXml);
                    }
                    attrs.push((name(a.key.as_ref())?.to_owned(), v.into_owned()));
                }
                visit(Node::Start(name(tag.name().as_ref())?, &attrs))?;
            }
            Event::End(tag) => {
                depth = depth.checked_sub(1).ok_or(UnsafeXml)?;
                visit(Node::End(name(tag.name().as_ref())?))?;
            }
            Event::Text(t) => {
                if t.windows(3).any(|w| w == b"]]>") {
                    return Err(UnsafeXml);
                }
                let s = t.unescape().map_err(|_| UnsafeXml)?;
                if !valid(&s) || depth == 0 && !s.trim().is_empty() {
                    return Err(UnsafeXml);
                }
                if depth > 0 {
                    visit(Node::Text(&s))?;
                }
            }
            Event::CData(t) => {
                let s = t.decode().map_err(|_| UnsafeXml)?;
                if depth == 0 || !valid(&s) {
                    return Err(UnsafeXml);
                }
                visit(Node::Text(&s))?;
            }
            Event::Decl(d) if !root && !declaration => {
                d.version().map_err(|_| UnsafeXml)?;
                declaration = true;
            }
            Event::Comment(_) | Event::PI(_) => {}
            Event::Eof if root && depth == 0 => return Ok(()),
            Event::DocType(_) | Event::Decl(_) | Event::Eof | Event::Empty(_) => {
                return Err(UnsafeXml);
            }
        }
    }
}

#[test]
fn rejects_unsafe_xml() {
    for input in [
        "<!DOCTYPE a [<!ENTITY b 'secret'>]><a>&b;</a>",
        "<a>&custom;</a>",
        "<a>",
        "<a/><b/>",
        "<a>&#1;</a>",
        &format!("{}{}", "<a>".repeat(129), "</a>".repeat(129)),
        &format!(
            "<a {}/>",
            (0..129).map(|i| format!("a{i}='v' ")).collect::<String>()
        ),
    ] {
        assert_eq!(parse(input, |_| Ok(())), Err(UnsafeXml))
    }
}

// Run after the bounded event pass so namespace processing sees only checked tags.
pub(super) fn validate_namespaces(input: &str) -> Result<(), FormatError> {
    use quick_xml::{NsReader, name::ResolveResult};
    let mut reader = NsReader::from_str(input);
    loop {
        match reader.read_event().map_err(|_| UnsafeXml)? {
            Event::Start(tag) | Event::Empty(tag) => {
                if matches!(
                    reader.resolve_element(tag.name()).0,
                    ResolveResult::Unknown(_)
                ) {
                    return Err(UnsafeXml);
                }
                for a in tag.attributes() {
                    let a = a.map_err(|_| UnsafeXml)?;
                    if a.key.as_namespace_binding().is_none()
                        && matches!(reader.resolve_attribute(a.key).0, ResolveResult::Unknown(_))
                    {
                        return Err(UnsafeXml);
                    }
                }
            }
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

// Match exact ancestry so text from extensions and ignored subtrees stays out.
pub(super) fn paths(
    input: &str,
    mut visit: impl FnMut(&str, Node<'_>) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    let mut path = String::new();
    parse(input, |node| {
        if let Node::Start(name, _) = node {
            path.push('/');
            path.push_str(name);
        }
        let end = matches!(node, Node::End(_));
        visit(&path, node)?;
        if end {
            path.truncate(path.rfind('/').ok_or(UnsafeXml)?);
        }
        Ok(())
    })
}
