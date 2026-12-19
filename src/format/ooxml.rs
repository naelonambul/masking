use super::package::{Element, attr};

pub(super) fn element(name: &str, attrs: &[(String, String)]) -> Element {
    use Element::*;
    match name {
        "document" | "body" | "hyperlink" | "ins" | "moveTo" | "pPr" | "rPr" => Group,
        "p" => Paragraph,
        "pStyle" => {
            let style = attr(attrs, "val").unwrap_or_default().to_ascii_lowercase();
            if style == "title" {
                Heading(1)
            } else if let Some(level) = style.strip_prefix("heading") {
                Heading(level.trim().parse().unwrap_or(1))
            } else {
                Skip
            }
        }
        "r" => Run,
        "vanish" | "webHidden" if !matches!(attr(attrs, "val"), Some("0" | "false" | "off")) => {
            HideRun
        }
        "t" => Text,
        "br" | "cr" | "tab" => Space,
        "tbl" => Table,
        "tr" => Row,
        "trPr" => RowProperties,
        "del" => Delete,
        "tc" => Cell,
        _ => Skip,
    }
}
