use super::{DocumentFormat, FormatError, hwpx, limits::ExtractBudget, odf, ooxml, xml};
use std::io::{Cursor, Read};
use zip::{CompressionMethod, ZipArchive, result::ZipError};

use FormatError::{
    ArchiveLimitExceeded, EncryptedDocument, IncompleteExtraction, UnsupportedContent,
};

fn zip_error(error: ZipError) -> FormatError {
    match error {
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) | ZipError::InvalidPassword => {
            EncryptedDocument
        }
        _ => IncompleteExtraction,
    }
}

// zip 2 collapses duplicate names into one index entry. Bound the classic
// directory before allocation and require its full count to survive indexing.
fn directory_count(bytes: &[u8], budget: &ExtractBudget) -> Result<usize, FormatError> {
    let tail = &bytes[bytes.len().saturating_sub(22 + u16::MAX as usize)..];
    let pos = tail
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or(IncompleteExtraction)?;
    let end = &tail[pos..];
    if end.len() < 22
        || end[..8] != *b"PK\x05\x06\0\0\0\0"
        || end[8..10] != end[10..12]
        || end.len() != 22 + usize::from(u16::from_le_bytes([end[20], end[21]]))
    {
        return Err(IncompleteExtraction);
    }
    let count = usize::from(u16::from_le_bytes([end[10], end[11]]));
    if count > budget.max_zip_entries {
        return Err(ArchiveLimitExceeded);
    }
    let size = u32::from_le_bytes(end[12..16].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(end[16..20].try_into().unwrap()) as usize;
    if offset.checked_add(size) != Some(bytes.len() - end.len()) {
        return Err(IncompleteExtraction);
    }
    Ok(count)
}

pub(super) fn extract(bytes: &[u8]) -> Result<(DocumentFormat, String), FormatError> {
    let mut budget = ExtractBudget::default();
    let count = directory_count(bytes, &budget)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(zip_error)?;
    if archive.len() != count || archive.offset() != 0 {
        return Err(IncompleteExtraction);
    }

    let mut word = None;
    let mut types = false;
    let mut hpf = None;
    let mut sections = Vec::new();
    let mut content = None;
    let mut mime = String::new();
    let mut remaining = budget.max_total_decompressed_bytes;
    let directory = archive.central_directory_start();
    for i in 0..count {
        let mut file = archive.by_index(i).map_err(zip_error)?;
        let name = file.name();
        if name.starts_with('/')
            || name.contains(['\\', ':', '\0'])
            || name.split('/').any(|s| s == "..")
            || file.is_symlink()
            || !matches!(
                file.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(UnsupportedContent);
        }
        let compressed = file.compressed_size();
        let start = usize::try_from(file.header_start()).map_err(|_| IncompleteExtraction)?;
        let local = bytes
            .get(start..)
            .filter(|s| s.len() >= 30)
            .ok_or(IncompleteExtraction)?;
        if local[6] & 1 != 0 {
            return Err(EncryptedDocument);
        }
        let name_len = usize::from(u16::from_le_bytes([local[26], local[27]]));
        if local.get(30..30 + name_len) != Some(file.name_raw())
            || file
                .data_start()
                .checked_add(compressed)
                .is_none_or(|n| n > directory)
        {
            return Err(IncompleteExtraction);
        }
        let limit = remaining.min(budget.max_entry_bytes);
        if file.size() > limit as u64 {
            return Err(ArchiveLimitExceeded);
        }
        let mut data = Vec::new();
        (&mut file)
            .take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| IncompleteExtraction)?;
        budget.charge_entry(data.len(), compressed)?;
        remaining = remaining
            .checked_sub(data.len())
            .ok_or(ArchiveLimitExceeded)?;
        if data.len() as u64 != file.size() {
            return Err(IncompleteExtraction);
        }
        let text = || String::from_utf8(data).map_err(|_| FormatError::InvalidEncoding);
        match file.name() {
            "word/document.xml" => word = Some(text()?),
            "[Content_Types].xml" => types = true,
            "Contents/content.hpf" => hpf = Some(text()?),
            "content.xml" => content = Some(text()?),
            "mimetype" => mime = text()?,
            "META-INF/manifest.xml" => xml::parse(&text()?, |node| {
                if matches!(
                    node,
                    xml::Node::Start("encryption-data" | "encryptionData", _)
                ) {
                    return Err(EncryptedDocument);
                }
                Ok(())
            })?,
            path => {
                if let Some(number) = hwpx::section(path) {
                    sections.push((number, text()?));
                }
            }
        }
    }

    let docx = types && word.is_some();
    let hwpx = hpf.is_some() || (!sections.is_empty() && mime.trim() == "application/hwp+zip");
    let odt = mime.trim() == "application/vnd.oasis.opendocument.text" && content.is_some();
    let mut output = Markdown::new(budget.max_extracted_utf8_bytes);
    let format = match (docx, hwpx, odt) {
        (true, false, false) => {
            output.parse(
                &word.ok_or(IncompleteExtraction)?,
                &["document", "body"],
                ooxml::element,
            )?;
            DocumentFormat::Docx
        }
        (false, true, false) => {
            hwpx::render(sections, hpf.as_deref(), &mut output)?;
            DocumentFormat::Hwpx
        }
        (false, false, true) => {
            output.parse(
                &content.ok_or(IncompleteExtraction)?,
                &["document-content", "body", "text"],
                odf::element,
            )?;
            DocumentFormat::Odt
        }
        (false, false, false) => return Err(FormatError::UnsupportedFormat),
        _ => return Err(FormatError::FormatMismatch),
    };
    if !output.visible {
        return Err(IncompleteExtraction);
    }
    Ok((format, output.text.trim().to_owned()))
}

pub(super) fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key.rsplit(':').next() == Some(name))
        .map(|(_, v)| v.as_str())
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Element {
    Skip,
    Group,
    Paragraph,
    InlineParagraph,
    Heading(usize),
    Run,
    HideRun,
    Delete,
    RowProperties,
    Unsupported,
    Text,
    Space,
    Table,
    Row,
    Cell,
}

pub(super) struct Markdown {
    text: String,
    limit: usize,
    visible: bool,
}

impl Markdown {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
            visible: false,
        }
    }

    fn push(&mut self, s: &str) -> Result<(), FormatError> {
        if s.len() > self.limit - self.text.len() {
            return Err(ArchiveLimitExceeded);
        }
        self.text.push_str(s);
        Ok(())
    }

    pub(super) fn parse(
        &mut self,
        input: &str,
        path: &[&str],
        classify: impl Fn(&str, &[(String, String)]) -> Element,
    ) -> Result<(), FormatError> {
        use Element::*;
        let mut stack = Vec::new();
        let mut found = false;
        let mut first_row = false;
        let mut columns = 0;
        xml::parse(input, |node| {
            match node {
                xml::Node::Start(name, attrs) => {
                    let mut kind = if stack.last() == Some(&Skip) {
                        Skip
                    } else if let Some(expected) = path.get(stack.len()) {
                        if name == *expected || (*expected == "sec" && name == "section") {
                            if stack.len() + 1 == path.len() {
                                if found {
                                    return Err(FormatError::FormatMismatch);
                                }
                                found = true;
                            }
                            Group
                        } else {
                            Skip
                        }
                    } else {
                        classify(name, attrs)
                    };
                    match kind {
                        Unsupported => return Err(UnsupportedContent),
                        Delete => {
                            // A deletion in Word row properties removes the entire row.
                            if stack.ends_with(&[Row, RowProperties])
                                && stack.contains(&Table)
                                && columns == 0
                            {
                                self.text.pop();
                                let row = stack.len() - 2;
                                stack[row..].fill(Skip);
                            }
                            kind = Skip;
                        }
                        HideRun => {
                            if let Some(index) = stack.iter().rposition(|e| *e == Run) {
                                stack[index..].fill(Skip);
                                kind = Skip;
                            }
                        }
                        Heading(level) if !stack.contains(&Cell) => {
                            self.push(&"#".repeat(level.clamp(1, 6)))?;
                            self.push(" ")?;
                        }
                        Table => {
                            if stack.contains(&Table) {
                                return Err(UnsupportedContent);
                            }
                            if !self.text.is_empty() && !self.text.ends_with("\n\n") {
                                self.push("\n\n")?;
                            }
                            first_row = true;
                        }
                        Row if stack.contains(&Table) => {
                            if stack.contains(&Row) {
                                return Err(UnsupportedContent);
                            }
                            columns = 0;
                            self.push("|")?;
                        }
                        Cell if stack.contains(&Row) => {
                            columns += 1;
                            self.push(" ")?;
                        }
                        Space
                            if stack
                                .iter()
                                .any(|e| matches!(e, Paragraph | InlineParagraph | Heading(_))) =>
                        {
                            self.push(" ")?
                        }
                        _ => {}
                    }
                    stack.push(kind);
                }
                xml::Node::Text(s)
                    if matches!(stack.last(), Some(Text | InlineParagraph | Heading(_)))
                        && stack
                            .iter()
                            .any(|e| matches!(e, Paragraph | InlineParagraph | Heading(_))) =>
                {
                    self.visible |= !s.trim().is_empty();
                    if stack.contains(&Cell) {
                        self.push(&s.replace(['\r', '\n'], " ").replace('|', "\\|"))?;
                    } else {
                        self.push(s)?;
                    }
                }
                xml::Node::Text(_) => {}
                xml::Node::End(_) => match stack.pop().ok_or(IncompleteExtraction)? {
                    Heading(_) if stack.contains(&Paragraph) => {}
                    Paragraph | InlineParagraph | Heading(_) => {
                        if stack.contains(&Cell) {
                            if !self.text.ends_with(' ') {
                                self.push(" ")?;
                            }
                        } else if !self.text.ends_with("\n\n") {
                            self.push("\n\n")?;
                        }
                    }
                    Cell if stack.contains(&Row) => {
                        if !self.text.ends_with(' ') {
                            self.push(" ")?;
                        }
                        self.push("|")?;
                    }
                    Row if stack.contains(&Table) => {
                        self.push("\n")?;
                        if first_row {
                            first_row = false;
                            self.push("|")?;
                            for _ in 0..columns {
                                self.push(" --- |")?;
                            }
                            self.push("\n")?;
                        }
                    }
                    Table => self.push("\n")?,
                    _ => {}
                },
            }
            Ok(())
        })?;
        if !found {
            return Err(IncompleteExtraction);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn fixture(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for &(path, text) in parts {
            let method = if path == "mimetype" {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            zip.start_file(
                path,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn docx_runs_tables_and_hidden_content() {
        let bytes = fixture(&[
            ("[Content_Types].xml", "<Types/>"),
            (
                "word/document.xml",
                r#"<w:document xmlns:w="urn:word"><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>홍</w:t></w:r><w:r><w:t>길동</w:t></w:r></w:p>
            <w:p><w:r><w:t>Ali</w:t></w:r><w:r><w:t>ce</w:t></w:r>
              <w:del><w:r><w:t>deleted</w:t></w:r></w:del>
              <w:r><w:rPr><w:vanish/></w:rPr><w:t>hidden</w:t></w:r>
              <w:customXml><w:r><w:t>custom</w:t></w:r></w:customXml>
            </w:p>
            <w:tbl><w:tr><w:trPr><w:del/></w:trPr><w:tc><w:p><w:r><w:t>deleted row</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>A &amp; B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#,
            ),
            ("word/comments.xml", "<p><t>secret comment</t></p>"),
            ("docProps/core.xml", "<p><t>secret author</t></p>"),
        ]);
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Docx,
                "## 홍길동\n\nAlice\n\n| A & B |\n| --- |".into()
            )
        );
    }

    #[test]
    fn hwpx_sections_in_numeric_order() {
        let bytes = fixture(&[
            ("mimetype", "application/hwp+zip"),
            ("Contents/content.hpf", "<metadata>secret author</metadata>"),
            (
                "Contents/section10.xml",
                "<sec><p><run><tbl><tr><tc><subList><p><run><t>DE89370400440532013000</t></run></p></subList></tc></tr></tbl></run></p></sec>",
            ),
            (
                "Contents/section2.xml",
                r#"<hs:sec xmlns:hs="urn:section" xmlns:hp="urn:paragraph">
             <hp:p><hp:run><hp:t>김</hp:t><hp:t>민수 123-45-6789</hp:t></hp:run></hp:p>
             <hp:comment><hp:p><hp:run><hp:t>secret</hp:t></hp:run></hp:p></hp:comment></hs:sec>"#,
            ),
        ]);
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Hwpx,
                "김민수 123-45-6789\n\n| DE89370400440532013000 |\n| --- |".into()
            )
        );
    }

    #[test]
    fn odt_spans_annotations_and_tables() {
        let bytes = fixture(&[
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            ("meta.xml", "<p>secret author</p>"),
            (
                "content.xml",
                r#"<o:document-content xmlns:o="urn:office" xmlns:t="urn:text">
            <o:body><o:text><t:h t:outline-level="2">London</t:h>
            <t:p>AB<t:span>123456C</t:span><o:annotation><t:p>secret</t:p></o:annotation></t:p>
            <t:tracked-changes><t:deletion><t:p>deleted</t:p></t:deletion></t:tracked-changes>
            <table><table-row><table-cell><t:p>FR1420041010050500013M02606</t:p></table-cell></table-row></table>
            </o:text></o:body></o:document-content>"#,
            ),
        ]);
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Odt,
                "## London\n\nAB123456C\n\n| FR1420041010050500013M02606 |\n| --- |".into()
            )
        );
    }

    #[test]
    fn rejects_corrupt_generic_ambiguous_and_unsafe_packages() {
        assert!(extract(b"PK\x03\x04truncated").is_err());
        assert_eq!(
            extract(&fixture(&[("notes", "text")])),
            Err(FormatError::UnsupportedFormat)
        );
        let mut parts = vec![
            ("[Content_Types].xml", "<Types/>"),
            ("word/document.xml", "<p><t>ok</t></p>"),
        ];
        for path in ["../bad", "/absolute", "word/../bad", "word\\..\\bad"] {
            parts.push((path, "test"));
            assert_eq!(extract(&fixture(&parts)), Err(UnsupportedContent));
            parts.pop();
        }
        let mut encrypted = fixture(&parts);
        encrypted[6] |= 1;
        assert_eq!(extract(&encrypted), Err(EncryptedDocument));
        parts.push(("Contents/content.hpf", "<package/>"));
        assert_eq!(extract(&fixture(&parts)), Err(FormatError::FormatMismatch));
        assert!(
            extract(&fixture(&[
                ("[Content_Types].xml", "<Types/>"),
                ("word/document.xml", "<!DOCTYPE p><p><t>text</t></p>")
            ]))
            .is_err()
        );
    }

    #[test]
    fn only_visible_body_and_referenced_sections() {
        let doc = fixture(&[
            ("[Content_Types].xml", "<Types/>"),
            (
                "word/document.xml",
                "<document><p><t>outside</t></p><body><p><t>inside</t></p></body></document>",
            ),
        ]);
        assert_eq!(extract(&doc).unwrap().1, "inside");
        let hwpx = fixture(&[
            (
                "Contents/content.hpf",
                r#"<package><manifest><item id="s1" href="Contents/section1.xml"/><item id="s0" href="section0.xml"/></manifest><spine><itemref idref="s1"/></spine></package>"#,
            ),
            ("Contents/section0.xml", "<sec><p><t>orphan</t></p></sec>"),
            ("Contents/section1.xml", "<sec><p><t>inside</t></p></sec>"),
        ]);
        assert_eq!(extract(&hwpx).unwrap().1, "inside");
    }

    #[test]
    fn rejects_duplicate_directory_names() {
        let mut bytes = fixture(&[("one", "a"), ("two", "b")]);
        for pos in 0..bytes.len() - 2 {
            if &bytes[pos..pos + 3] == b"two" {
                bytes[pos..pos + 3].copy_from_slice(b"one");
            }
        }
        assert_eq!(extract(&bytes), Err(IncompleteExtraction));
    }

    #[test]
    fn bounds_actual_inflation_even_for_ignored_entries() {
        let data = "a".repeat(ExtractBudget::default().max_entry_bytes + 1);
        let mut bytes = fixture(&[("ignored", &data)]);
        let central = bytes.windows(4).rposition(|s| s == b"PK\x01\x02").unwrap();
        bytes[central + 24..central + 28].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(extract(&bytes), Err(ArchiveLimitExceeded));
    }
}
