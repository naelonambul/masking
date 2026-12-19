use super::{
    DocumentFormat,
    FormatError::{self, ArchiveLimitExceeded, IncompleteExtraction, UnsupportedContent},
    grid::{Grid, positive},
    limits::ExtractBudget,
    package::Markdown,
    slides,
    xml::{self, Node::*},
};
use std::collections::{HashMap, HashSet};

// OOXML visibility, value and relationship-part attributes are unqualified.
pub(super) fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

type Parts = HashMap<String, Vec<u8>>;
fn part<'a>(parts: &'a Parts, name: &str) -> Result<&'a str, FormatError> {
    std::str::from_utf8(parts.get(name).ok_or(IncompleteExtraction)?)
        .map_err(|_| FormatError::InvalidEncoding)
}

pub(super) fn render(
    format: DocumentFormat,
    parts: &Parts,
    out: &mut Markdown,
    budget: &mut ExtractBudget,
) -> Result<(), FormatError> {
    let spreadsheet = format == DocumentFormat::Xlsx;
    let (main, rels, list, dir, kind) = if spreadsheet {
        (
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "/workbook/sheets/sheet",
            "xl",
            "worksheet",
        )
    } else {
        (
            "ppt/presentation.xml",
            "ppt/_rels/presentation.xml.rels",
            "/presentation/sldIdLst/sldId",
            "ppt",
            "slide",
        )
    };
    let mut targets = HashMap::new();
    xml::paths(part(parts, rels)?, |path, node| {
        if let ("/Relationships/Relationship", Start(_, a)) = (path, node) {
            if attr(a, "TargetMode").is_some_and(|v| v != "Internal")
                || attr(a, "Type").is_some_and(|v| v.rsplit('/').next() != Some(kind))
            {
                return Ok(());
            }
            let id = attr(a, "Id").ok_or(IncompleteExtraction)?;
            let target = attr(a, "Target").ok_or(IncompleteExtraction)?;
            let target = match target.strip_prefix('/') {
                Some(path) => path.to_owned(),
                None => format!("{dir}/{target}"),
            };
            let prefix = format!("{dir}/{kind}s/");
            if !target
                .strip_prefix(&prefix)
                .is_some_and(|s| !s.contains('/') && s.ends_with(".xml"))
            {
                return Ok(());
            }
            if targets.len() >= budget.max_zip_entries {
                return Err(ArchiveLimitExceeded);
            }
            if targets.insert(id.to_owned(), target).is_some() {
                return Err(IncompleteExtraction);
            }
        }
        Ok(())
    })?;
    let mut strings = Vec::new();
    if spreadsheet && parts.contains_key("xl/sharedStrings.xml") {
        let mut value = String::new();
        xml::paths(part(parts, "xl/sharedStrings.xml")?, |path, node| {
            match (path, node) {
                ("/sst/si/t" | "/sst/si/r/t", Text(s)) => value.push_str(s),
                ("/sst/si", End(_)) => {
                    if strings.len() >= budget.max_spreadsheet_cells {
                        return Err(ArchiveLimitExceeded);
                    }
                    strings.push(value.trim().to_owned());
                    value.clear();
                }
                _ => {}
            }
            Ok(())
        })?;
    }
    let mut seen = HashSet::new();
    let mut index = 0;
    xml::paths(part(parts, main)?, |path, node| {
        if path != list {
            return Ok(());
        }
        let Start(_, a) = node else { return Ok(()) };
        // A slide also has an unrelated, unqualified numeric id.
        let mut ids = a
            .iter()
            .filter(|(k, _)| k.ends_with(":id") && k != "xmlns:id");
        let id = ids.next().ok_or(IncompleteExtraction)?.1.as_str();
        if ids.next().is_some() {
            return Err(IncompleteExtraction);
        }
        let hidden = spreadsheet && attr(a, "state").is_some_and(|v| v != "visible");
        let Some(target) = targets.remove(id) else {
            if hidden {
                return Ok(());
            }
            return Err(UnsupportedContent);
        };
        if !seen.insert(target.clone()) {
            return Err(IncompleteExtraction);
        }
        if hidden {
            return Ok(());
        }
        let input = part(parts, &target)?;
        if spreadsheet {
            index += 1;
            out.heading("Sheet", index)?;
            worksheet(input, &strings, out, budget)?;
        } else {
            slides::render(input, &mut index, out, budget)?;
        }
        Ok(())
    })
}

fn column(reference: &str, max: usize) -> Result<usize, FormatError> {
    let mut col = 0usize;
    let letters = reference.bytes().take_while(u8::is_ascii_alphabetic);
    let mut n = 0;
    for b in letters {
        col = col * 26 + usize::from(b.to_ascii_uppercase() - b'A' + 1);
        if col > max {
            return Err(ArchiveLimitExceeded);
        }
        n += 1;
    }
    if n == 0 || !reference[n..].bytes().all(|b| b.is_ascii_digit()) || n == reference.len() {
        return Err(IncompleteExtraction);
    }
    Ok(col - 1)
}

fn worksheet(
    input: &str,
    strings: &[String],
    out: &mut Markdown,
    budget: &mut ExtractBudget,
) -> Result<(), FormatError> {
    let mut grid = Grid::default();
    let mut hidden = false;
    let mut default_hidden = false;
    let mut started = false;
    let mut value = String::new();
    let mut kind = String::new();
    let mut formula = false;
    xml::paths(input, |path, node| {
        match (path, node) {
            ("/worksheet/sheetFormatPr", Start(_, a)) => {
                if started {
                    return Err(IncompleteExtraction);
                }
                default_hidden = matches!(attr(a, "zeroHeight"), Some("true" | "1"));
            }
            ("/worksheet/cols/col", Start(_, a))
                if matches!(attr(a, "hidden"), Some("1" | "true")) =>
            {
                if started {
                    return Err(IncompleteExtraction);
                }
                let min = positive(attr(a, "min").ok_or(IncompleteExtraction)?)?;
                let max = positive(attr(a, "max").ok_or(IncompleteExtraction)?)?;
                grid.hide(min - 1, max, budget)?;
            }
            ("/worksheet/sheetData", Start(..)) => started = true,
            ("/worksheet/sheetData/row", Start(_, a)) => {
                hidden = attr(a, "hidden").map_or(default_hidden, |v| matches!(v, "1" | "true"))
            }
            _ if hidden => {}
            ("/worksheet/sheetData/row/c", Start(_, a)) => {
                let col = match attr(a, "r") {
                    Some(r) => column(r, budget.max_columns)?,
                    None => grid.column,
                };
                if col < grid.column {
                    return Err(IncompleteExtraction);
                }
                if col >= budget.max_columns {
                    return Err(ArchiveLimitExceeded);
                }
                grid.column = col;
                kind = attr(a, "t").unwrap_or("n").to_owned();
                value.clear();
                formula = false;
            }
            ("/worksheet/sheetData/row/c/f", Start(..)) => formula = true,
            ("/worksheet/sheetData/row/c/v", Text(s)) if kind != "inlineStr" => value.push_str(s),
            ("/worksheet/sheetData/row/c/is/t" | "/worksheet/sheetData/row/c/is/r/t", Text(s))
                if kind == "inlineStr" =>
            {
                value.push_str(s)
            }
            ("/worksheet/sheetData/row/c", End(_)) => {
                let text = if grid.hidden(grid.column) || (formula && kind == "inlineStr") {
                    ""
                } else if kind == "s" && !value.trim().is_empty() {
                    let idx: usize = value.trim().parse().map_err(|_| IncompleteExtraction)?;
                    strings.get(idx).ok_or(IncompleteExtraction)?.as_str()
                } else {
                    &value
                };
                grid.cell(text, 1, budget)?;
            }
            ("/worksheet/sheetData/row", End(_)) => grid.end_xlsx_row(budget)?,
            _ => {}
        }
        Ok(())
    })?;
    if !started {
        return Err(IncompleteExtraction);
    }
    grid.finish(out, budget)
}

#[test]
fn explicit_blank_cells_count_across_worksheets() {
    let mut budget = ExtractBudget::default();
    budget.max_spreadsheet_cells = 2;
    let mut out = Markdown::new(budget.max_extracted_utf8_bytes);
    let sheet = "<worksheet><sheetData><row><c><v>1</v></c><c/></row></sheetData></worksheet>";
    worksheet(sheet, &[], &mut out, &mut budget).unwrap();
    assert_eq!(
        worksheet(sheet, &[], &mut out, &mut budget),
        Err(ArchiveLimitExceeded)
    );
}
