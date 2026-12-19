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
