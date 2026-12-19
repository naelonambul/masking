use super::package::{Element, attr};

pub(super) fn element(name: &str, attrs: &[(String, String)]) -> Element {
    use Element::*;
    if matches!(attr(attrs, "display"), Some("none" | "false"))
        || matches!(attr(attrs, "visibility"), Some("collapse" | "filter"))
    {
        return Skip;
    }
    match name {
        "document-content" | "body" | "text" | "list" | "list-item" | "section"
        | "table-header-rows" | "table-rows" | "table-row-group" => Group,
        "h" => Heading(
            attr(attrs, "outline-level")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1),
        ),
        "p" => InlineParagraph,
        "span" | "a" => Text,
        "s" | "tab" | "line-break" => Space,
        "table" => Table,
        "table-row" => Row,
        "table-cell" | "covered-table-cell" => Cell,
        _ => Skip,
    }
}

use super::{
    DocumentFormat,
    FormatError::{self, ArchiveLimitExceeded, IncompleteExtraction},
    grid::{Grid, positive},
    limits::ExtractBudget,
    package::Markdown,
    xml::{self, Node},
};
use std::collections::HashSet;

fn checked_attr<'a>(
    attrs: &'a [(String, String)],
    key: &str,
) -> Result<Option<&'a str>, FormatError> {
    let mut values = attrs
        .iter()
        .filter(|(k, _)| !k.starts_with("xmlns:") && k.rsplit(':').next() == Some(key));
    let value = values.next().map(|(_, v)| v.as_str());
    if values.next().is_some() {
        return Err(FormatError::UnsafeXml);
    }
    Ok(value)
}

fn hidden(attrs: &[(String, String)]) -> bool {
    attrs.iter().any(|(k, v)| {
        matches!(
            (k.rsplit(':').next(), v.as_str()),
            (Some("display"), "none" | "false" | "0")
                | (Some("visibility"), "collapse" | "filter" | "hidden")
        )
    })
}

fn hidden_styles(input: &str, names: &mut HashSet<String>) -> Result<(), FormatError> {
    let mut name = None;
    xml::parse(input, |node| {
        match node {
            Node::Start("style", a) => name = checked_attr(a, "name")?.map(str::to_owned),
            Node::Start("table-properties", a) if hidden(a) => {
                if let Some(n) = name.take() {
                    names.insert(n);
                }
            }
            Node::End("style") => name = None,
            _ => {}
        }
        Ok(())
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Root,
    Document,
    Body,
    Sheets,
    Pages,
    Page,
    Frame,
    Table,
    Columns,
    HiddenColumns,
    Rows,
    Row,
    Cell,
    Paragraph,
    Inline,
    Skip,
}

pub(super) fn render(
    format: DocumentFormat,
    input: &str,
    styles: Option<&[u8]>,
    out: &mut Markdown,
    budget: &mut ExtractBudget,
) -> Result<(), FormatError> {
    use Part::*;
    let mut names = HashSet::new();
    if let Some(bytes) = styles {
        hidden_styles(
            std::str::from_utf8(bytes).map_err(|_| FormatError::InvalidEncoding)?,
            &mut names,
        )?;
    }
    hidden_styles(input, &mut names)?;
    let mut stack = vec![Root];
    let mut index = 0;
    let mut grid = Grid::default();
    let mut col = 0usize;
    let mut rows = 1;
    let mut cells = 1;
    let mut text = String::new();
    let mut fallback = String::new();
    xml::parse(input, |node| {
        match node {
            Node::Start(name, a) => {
                let parent = *stack.last().ok_or(IncompleteExtraction)?;
                // Only use a cached value when no display paragraph was supplied.
                if parent == Cell && matches!(name, "p" | "h") {
                    fallback.clear();
                }
                let repeat = |key| checked_attr(a, key)?.map_or(Ok(1), positive);
                let kind = match (parent, name) {
                    (Skip, _) => Skip,
                    (Root, "document-content") => Document,
                    (Document, "body") => Body,
                    (Body, "spreadsheet") if format == DocumentFormat::Ods => Sheets,
                    (Body, "presentation") if format == DocumentFormat::Odp => Pages,
                    (Table | Columns | HiddenColumns, "table-column") => {
                        let end = col
                            .checked_add(repeat("number-columns-repeated")?)
                            .ok_or(ArchiveLimitExceeded)?;
                        if hidden(a) || parent == HiddenColumns {
                            grid.hide(col, end, budget)?;
                        }
                        col = end;
                        Skip
                    }
                    (Row, "table-cell" | "covered-table-cell") => {
                        cells = repeat("number-columns-repeated")?;
                        if hidden(a) || name == "covered-table-cell" {
                            grid.cell("", cells, budget)?;
                            Skip
                        } else {
                            fallback = [
                                "string-value",
                                "date-value",
                                "time-value",
                                "boolean-value",
                                "value",
                            ]
                            .iter()
                            .find_map(|key| attr(a, key))
                            .unwrap_or_default()
                            .to_owned();
                            Cell
                        }
                    }
                    (
                        Table | Columns | HiddenColumns,
                        "table-columns" | "table-header-columns" | "table-column-group",
                    ) => {
                        if hidden(a) || parent == HiddenColumns {
                            HiddenColumns
                        } else {
                            Columns
                        }
                    }
                    _ if hidden(a) => Skip,
                    (Pages, "page") => {
                        index += 1;
                        out.heading("Slide", index)?;
                        Page
                    }
                    (
                        Page | Frame,
                        "frame" | "g" | "text-box" | "custom-shape" | "rect" | "ellipse" | "line"
                        | "connector" | "list" | "list-item",
                    ) => Frame,
                    (Sheets | Page | Frame, "table") => {
                        if checked_attr(a, "style-name")?.is_some_and(|n| names.contains(n)) {
                            Skip
                        } else {
                            if parent == Sheets {
                                index += 1;
                                out.heading("Sheet", index)?;
                            }
                            col = 0;
                            Table
                        }
                    }
                    (Table | Rows, "table-header-rows" | "table-row-group" | "table-rows") => Rows,
                    (Table | Rows, "table-row") => {
                        rows = repeat("number-rows-repeated")?;
                        Row
                    }
                    (Page | Frame | Cell, "p" | "h") => Paragraph,
                    (Paragraph | Inline, "span" | "a") => Inline,
                    (Paragraph | Inline, "s" | "tab" | "line-break") => {
                        text.push(' ');
                        Skip
                    }
                    _ => Skip,
                };
                stack.push(kind);
            }
            Node::Text(s) if matches!(stack.last(), Some(Paragraph | Inline)) => text.push_str(s),
            Node::Text(_) => {}
            Node::End(_) => match stack.pop().ok_or(IncompleteExtraction)? {
                Paragraph if stack.contains(&Cell) => text.push(' '),
                Paragraph => {
                    out.paragraph(&text)?;
                    text.clear();
                }
                Cell => {
                    grid.cell(
                        if text.trim().is_empty() {
                            &fallback
                        } else {
                            &text
                        },
                        cells,
                        budget,
                    )?;
                    text.clear();
                }
                Row => grid.end_row(rows, budget)?,
                Table => grid.finish(out, budget)?,
                _ => {}
            },
        }
        Ok(())
    })
}
