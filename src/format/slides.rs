use super::{
    FormatError::{self, IncompleteExtraction},
    grid::Grid,
    limits::ExtractBudget,
    office::attr,
    package::Markdown,
    xml::{self, Node},
};

#[derive(Clone, Copy, PartialEq)]
enum Element {
    Root,
    Group,
    Shape,
    Properties,
    Table,
    Row,
    Cell,
    Paragraph,
    Run,
    Text,
    Skip,
}

pub(super) fn render(
    input: &str,
    index: &mut usize,
    out: &mut Markdown,
    budget: &mut ExtractBudget,
) -> Result<(), FormatError> {
    use Element::*;
    let mut stack = vec![Root];
    let mut grid = Grid::default();
    let mut text = String::new();
    xml::parse(input, |node| {
        match node {
            Node::Start(name, a) => {
                let parent = *stack.last().ok_or(IncompleteExtraction)?;
                let kind = match (parent, name) {
                    (Root, "sld") => {
                        if matches!(attr(a, "show"), Some("0" | "false")) {
                            Skip
                        } else {
                            *index += 1;
                            out.heading("Slide", *index)?;
                            Group
                        }
                    }
                    (Root, _) => return Err(IncompleteExtraction),
                    (Group, "cSld" | "spTree" | "graphic" | "graphicData" | "txBody")
                    | (Shape, "graphic" | "txBody")
                    | (Cell, "txBody") => Group,
                    (Group | Shape, "sp" | "grpSp" | "graphicFrame" | "cxnSp") => Shape,
                    (Shape, "nvSpPr" | "nvGrpSpPr" | "nvGraphicFramePr" | "nvCxnSpPr") => {
                        Properties
                    }
                    (Properties, "cNvPr") if matches!(attr(a, "hidden"), Some("1" | "true")) => {
                        let i = stack.len() - 2;
                        stack[i] = Skip;
                        Skip
                    }
                    (Group | Shape, "tbl") if !stack.contains(&Table) => Table,
                    (Table, "tr") => Row,
                    (Row, "tc") => Cell,
                    (Group | Shape | Cell, "p") => Paragraph,
                    (Paragraph, "r" | "fld") => Run,
                    (Paragraph | Run, "t") => Text,
                    (Paragraph, "br") => {
                        text.push(' ');
                        Skip
                    }
                    _ => Skip,
                };
                stack.push(kind);
            }
            Node::Text(s) if stack.last() == Some(&Text) => text.push_str(s),
            Node::Text(_) => {}
            Node::End(_) => match stack.pop().ok_or(IncompleteExtraction)? {
                Paragraph if stack.contains(&Cell) => text.push(' '),
                Paragraph => {
                    out.paragraph(&text)?;
                    text.clear();
                }
                Cell => {
                    grid.cell(&text, 1, budget)?;
                    text.clear();
                }
                Row => grid.end_row(1, budget)?,
                Table => grid.finish(out, budget)?,
                _ => {}
            },
        }
        Ok(())
    })
}
