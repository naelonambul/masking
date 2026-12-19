use super::{DocumentFormat, FormatError, hwpx, limits::ExtractBudget, odf, ofd, ooxml, xml};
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

    let is_ofd = archive.file_names().any(|name| name == "OFD.xml");
    if is_ofd
        && archive.file_names().any(|name| {
            matches!(
                name,
                "[Content_Types].xml"
                    | "word/document.xml"
                    | "xl/workbook.xml"
                    | "ppt/presentation.xml"
                    | "content.xml"
                    | "Contents/content.hpf"
            ) || hwpx::section(name).is_some()
        })
    {
        return Err(FormatError::FormatMismatch);
    }
    let mut parts = std::collections::HashMap::new();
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
        if is_ofd {
            if file.name().ends_with(".xml") {
                parts.insert(file.name().to_owned(), data);
            }
            continue;
        }
        let text = |data| String::from_utf8(data).map_err(|_| FormatError::InvalidEncoding);
        match file.name() {
            "word/document.xml" => word = Some(text(data)?),
            "[Content_Types].xml" => types = true,
            "Contents/content.hpf" => hpf = Some(text(data)?),
            "content.xml" => content = Some(text(data)?),
            "mimetype" => mime = text(data)?,
            "META-INF/manifest.xml" => xml::parse(&text(data)?, |node| {
                if matches!(
                    node,
                    xml::Node::Start("encryption-data" | "encryptionData", _)
                ) {
                    return Err(EncryptedDocument);
                }
                Ok(())
            })?,
            path @ ("xl/workbook.xml"
            | "xl/_rels/workbook.xml.rels"
            | "xl/sharedStrings.xml"
            | "ppt/presentation.xml"
            | "ppt/_rels/presentation.xml.rels"
            | "styles.xml") => {
                parts.insert(path.to_owned(), data);
            }
            path if (path.starts_with("xl/worksheets/") || path.starts_with("ppt/slides/"))
                && path.ends_with(".xml") =>
            {
                parts.insert(path.to_owned(), data);
            }
            path => {
                if let Some(number) = hwpx::section(path) {
                    sections.push((number, text(data)?));
                }
            }
        }
    }

    use DocumentFormat::{Docx, Hwpx, Odp, Ods, Odt, Ofd, Pptx, Xlsx};
    let mut candidates = [
        (is_ofd, Ofd),
        (types && word.is_some(), Docx),
        (types && parts.contains_key("xl/workbook.xml"), Xlsx),
        (types && parts.contains_key("ppt/presentation.xml"), Pptx),
        (
            hpf.is_some() || (!sections.is_empty() && mime.trim() == "application/hwp+zip"),
            Hwpx,
        ),
        (
            content.is_some() && mime.trim() == "application/vnd.oasis.opendocument.text",
            Odt,
        ),
        (
            content.is_some() && mime == "application/vnd.oasis.opendocument.spreadsheet",
            Ods,
        ),
        (
            content.is_some() && mime == "application/vnd.oasis.opendocument.presentation",
            Odp,
        ),
    ]
    .into_iter()
    .filter_map(|(matches, format)| matches.then_some(format));
    let format = candidates.next().ok_or(FormatError::UnsupportedFormat)?;
    if candidates.next().is_some() {
        return Err(FormatError::FormatMismatch);
    }
    let mut output = Markdown::new(budget.max_extracted_utf8_bytes);
    match format {
        Ofd => ofd::render(&parts, &mut output)?,
        Docx => output.parse(
            &word.ok_or(IncompleteExtraction)?,
            &["document", "body"],
            ooxml::element,
        )?,
        Hwpx => hwpx::render(sections, hpf.as_deref(), &mut output)?,
        Odt => output.parse(
            &content.ok_or(IncompleteExtraction)?,
            &["document-content", "body", "text"],
            odf::element,
        )?,
        Xlsx | Pptx => super::office::render(format, &parts, &mut output, &mut budget)?,
        Ods | Odp => super::odf::render(
            format,
            &content.ok_or(IncompleteExtraction)?,
            parts.get("styles.xml").map(Vec::as_slice),
            &mut output,
            &mut budget,
        )?,
        _ => unreachable!(),
    }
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
    pub(super) text: String,
    limit: usize,
    pub(super) visible: bool,
}

impl Markdown {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
            visible: false,
        }
    }

    pub(super) fn heading(&mut self, label: &str, index: usize) -> Result<(), FormatError> {
        self.push(&format!("# {label} {index}\n\n"))
    }

    pub(super) fn paragraph(&mut self, text: &str) -> Result<(), FormatError> {
        if !text.trim().is_empty() {
            self.visible = true;
            self.push(text.trim())?;
            self.push("\n\n")?;
        }
        Ok(())
    }

    pub(super) fn push(&mut self, s: &str) -> Result<(), FormatError> {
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
    fn ofd_declared_order_and_visible_text_only() {
        let bytes = fixture(&[
            (
                "OFD.xml",
                "<ofd:OFD xmlns:ofd='http://www.ofdspec.org/2016'><ofd:DocBody><ofd:DocInfo><ofd:Author>CANARY</ofd:Author></ofd:DocInfo><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot><ofd:Signatures>Signatures.xml</ofd:Signatures></ofd:DocBody></ofd:OFD>",
            ),
            (
                "Doc_0/Document.xml",
                "<Document><Pages><Page BaseLoc='Pages/Page_1/Content.xml'/><Page BaseLoc='Pages/Page_0/Content.xml'/></Pages><Attachments>Attachments.xml</Attachments></Document>",
            ),
            (
                "Doc_0/Pages/Page_0/Content.xml",
                "<Page><Content><Layer><TextObject><TextCode>010-1234-5678</TextCode></TextObject></Layer></Content></Page>",
            ),
            (
                "Doc_0/Pages/Page_1/Content.xml",
                "<Page><Content><Layer><TextObject><TextCode>1101051949</TextCode><TextCode>1231002X 010-1234-5678</TextCode></TextObject><TextObject Visible='false'><TextCode>CANARY</TextCode></TextObject></Layer></Content></Page>",
            ),
            (
                "Signatures.xml",
                "<TextObject><TextCode>CANARY</TextCode></TextObject>",
            ),
            (
                "Doc_0/Attachments.xml",
                "<TextObject><TextCode>CANARY</TextCode></TextObject>",
            ),
            ("Doc_0/Attachments/private.txt", "CANARY"),
        ]);
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Ofd,
                "# Page 1\n\n11010519491231002X 010-1234-5678\n\n# Page 2\n\n010-1234-5678".into()
            )
        );
    }

    #[test]
    fn ofd_rejects_invalid_references_and_empty_pages() {
        let root = (
            "OFD.xml",
            "<OFD><DocBody><DocRoot>Doc_0/Document.xml</DocRoot></DocBody></OFD>",
        );
        let document = (
            "Doc_0/Document.xml",
            "<Document><Pages><Page BaseLoc='Content.xml'/></Pages></Document>",
        );
        assert_eq!(extract(&fixture(&[root])), Err(IncompleteExtraction));
        assert_eq!(
            extract(&fixture(&[root, document])),
            Err(IncompleteExtraction)
        );
        assert_eq!(
            extract(&fixture(&[
                root,
                document,
                ("Doc_0/Content.xml", "<Page><Content/></Page>")
            ])),
            Err(IncompleteExtraction)
        );
        let partial = root.1.replace("</OFD>", "<DocBody/></OFD>");
        assert_eq!(
            extract(&fixture(&[
                ("OFD.xml", &partial),
                document,
                (
                    "Doc_0/Content.xml",
                    "<Page><Content><TextObject><TextCode>valid</TextCode></TextObject></Content></Page>"
                )
            ])),
            Err(IncompleteExtraction)
        );
        for xml in ["<OFD>", "<!DOCTYPE OFD><OFD/>"] {
            assert_eq!(
                extract(&fixture(&[("OFD.xml", xml)])),
                Err(FormatError::UnsafeXml)
            );
        }
        for extra in ["content.xml", "[Content_Types].xml", "Contents/content.hpf"] {
            assert_eq!(
                extract(&fixture(&[root, (extra, "")])),
                Err(FormatError::FormatMismatch)
            );
        }
        for pages in [
            "<Page BaseLoc='../Content.xml'/>",
            "<Page BaseLoc='Attachments/Content.xml'/>",
            "<Page BaseLoc='Signs/Sign_0/Content.xml'/>",
            "<Page BaseLoc='Content.xml'/><Page BaseLoc='Content.xml'/>",
        ] {
            let doc = format!("<Document><Pages>{pages}</Pages></Document>");
            assert_eq!(
                extract(&fixture(&[
                    root,
                    (document.0, &doc),
                    ("Doc_0/Content.xml", "<Page><Content/></Page>")
                ])),
                Err(FormatError::FormatMismatch)
            );
        }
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
    fn workbook(row: &str) -> Vec<u8> {
        fixture(&[
            ("[Content_Types].xml","<Types/>"),
            ("xl/workbook.xml","<workbook><sheets><sheet name='PRIVATE' r:id='b'/><sheet state='hidden' r:id='c'/><sheet state='veryHidden' r:id='d'/><sheet r:id='a'/></sheets></workbook>"),
            ("xl/_rels/workbook.xml.rels","<Relationships>
                <Relationship Id='a' Target='worksheets/a.xml'/>
                <Relationship Id='b' Type='urn:test/worksheet' Target='worksheets/b.xml'/>
                <Relationship Id='c' Target='worksheets/c.xml'/>
                <Relationship Id='d' Target='worksheets/d.xml'/>
                <Relationship Id='e' TargetMode='External' Target='https://example.invalid/'/>
            </Relationships>"),
            ("xl/sharedStrings.xml","<sst><si><r><t>Ali</t></r><r><t>ce</t></r></si><si><t>PRIVATE orphan</t></si><si><t>PRIVATE hidden</t></si></sst>"),
            ("xl/worksheets/a.xml","<worksheet><sheetData><row><c t='s'><v>0</v></c></row></sheetData></worksheet>"),
            ("xl/worksheets/b.xml",&format!("<worksheet><cols><col min='2' max='2' hidden='1'/></cols><sheetData>
                <row x:hidden='0' hidden='1'><c><v>PRIVATE collision</v></c></row>
                <row hidden='true'><c><v>PRIVATE row</v></c></row><row>{row}</row></sheetData></worksheet>")),
            ("xl/worksheets/c.xml","<worksheet><sheetData><row><c><v>PRIVATE sheet</v></c></row></sheetData></worksheet>"),
            ("xl/worksheets/d.xml","<worksheet><sheetData><row><c><v>PRIVATE very hidden</v></c></row></sheetData></worksheet>"),
            ("xl/comments1.xml","<t>PRIVATE comment</t>"),
            ("customXml/item1.xml","<t>PRIVATE custom</t>"),
            ("docProps/core.xml","<t>PRIVATE metadata</t>"),
        ])
    }

    #[test]
    fn xlsx_only_referenced_visible_values_in_order() {
        let bytes = workbook(
            "<c r='A2' t='s'><v>0</v></c><c t='s'><v>2</v></c>
            <c t='inlineStr'><is><r><t>foo</t></r><r><t>|bar</t></r></is></c>
            <c t='str'><f>PRIVATE formula</f><v>cached</v></c><c t='b'><v>1</v></c>
            <c><f>PRIVATE</f></c><c><v>42</v></c>",
        );
        assert_eq!(extract(&bytes).unwrap(),(DocumentFormat::Xlsx,
            "# Sheet 1\n\n| Alice | foo\\|bar | cached | 1 |  | 42 |\n| --- | --- | --- | --- | --- | --- |\n\n# Sheet 2\n\n| Alice |\n| --- |".into()));
        assert_eq!(
            extract(&workbook("<c r='XFD1048576'><v>123</v></c>")),
            Err(ArchiveLimitExceeded)
        );
    }

    #[test]
    fn xlsx_rejects_ambiguous_ids_and_honors_default_hidden_rows() {
        let parts = |id| {
            fixture(&[
                ("[Content_Types].xml", "<Types/>"),
                (
                    "xl/workbook.xml",
                    &format!("<workbook><sheets><sheet {id}/></sheets></workbook>"),
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    "<Relationships><Relationship Id='a' Target='worksheets/a.xml'/></Relationships>",
                ),
                (
                    "xl/worksheets/a.xml",
                    "<worksheet><sheetFormatPr zeroHeight='1'/><sheetData>
                <row><c><v>PRIVATE</v></c></row><row hidden='0'><c><v>42</v></c></row>
            </sheetData></worksheet>",
                ),
            ])
        };
        assert_eq!(
            extract(&parts("r:id='a'")).unwrap().1,
            "# Sheet 1\n\n| 42 |\n| --- |"
        );
        assert!(extract(&parts("x:id='a' r:id='b'")).is_err());
    }

    fn ods(tables: &str) -> Vec<u8> {
        fixture(&[
            ("mimetype","application/vnd.oasis.opendocument.spreadsheet"),
            ("content.xml",&format!("<office:document-content>
            <office:automatic-styles><style:style style:name='secret'><style:table-properties table:display='false'/></style:style></office:automatic-styles>
            <office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>")),
        ])
    }

    #[test]
    fn ods_ignores_hidden_content_and_empty_repetitions() {
        let bytes = ods("<table:table table:style-name='secret'><table:table-row><table:table-cell><text:p>PRIVATE style</text:p></table:table-cell></table:table-row></table:table>
            <table:table table:name='PRIVATE'>
            <table:table-column table:visibility='collapse'/>
            <table:table-row table:visibility='filter'><table:table-cell table:number-columns-repeated='2'><text:p>PRIVATE row</text:p></table:table-cell></table:table-row>
            <table:table-row table:number-rows-repeated='2'>
            <table:table-cell><text:p>PRIVATE column</text:p></table:table-cell>
            <table:table-cell table:number-columns-repeated='2'><text:p>A<office:annotation><text:p>PRIVATE</text:p></office:annotation>B</text:p></table:table-cell>
            <table:table-cell table:number-columns-repeated='1000000000'/></table:table-row>
            <table:table-row><table:table-cell/><table:table-cell office:string-value='PRIVATE fallback'><text:p text:display='none'>PRIVATE text</text:p></table:table-cell></table:table-row>
            <table:table-row table:number-rows-repeated='1000000000'><table:table-cell/></table:table-row></table:table>");
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Ods,
                "# Sheet 1\n\n| AB | AB |\n| --- | --- |\n| AB | AB |".into()
            )
        );
    }

    #[test]
    fn cell_and_column_limits_fail_closed() {
        for (rows, cols) in [(250001, 1), (501, 500), (1, 1025), (usize::MAX, 2)] {
            let bytes = ods(&format!(
                "<table><table-row number-rows-repeated='{rows}'><table-cell number-columns-repeated='{cols}'><p>x</p></table-cell></table-row></table>"
            ));
            assert_eq!(extract(&bytes), Err(ArchiveLimitExceeded));
        }
    }

    #[test]
    fn pptx_visible_shapes_and_table_in_presentation_order() {
        let bytes = fixture(&[
            ("[Content_Types].xml","<Types/>"),
            ("ppt/presentation.xml","<p:presentation><p:sldIdLst><p:sldId id='258' r:id='b'/><p:sldId id='259' r:id='c'/><p:sldId id='256' r:id='a'/></p:sldIdLst></p:presentation>"),
            ("ppt/_rels/presentation.xml.rels","<Relationships>
                <Relationship Id='a' Target='slides/slide1.xml'/><Relationship Id='b' Target='slides/slide2.xml'/><Relationship Id='c' Target='slides/slide3.xml'/></Relationships>"),
            ("ppt/slides/slide1.xml","<p:sld><p:cSld><p:spTree><p:graphicFrame><a:graphic><a:graphicData>
                <a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>Table</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl>
            </a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld></p:sld>"),
            ("ppt/slides/slide2.xml","<p:sld><p:cSld><p:spTree>
                <p:sp><p:nvSpPr><p:cNvPr hidden='1'/></p:nvSpPr><p:txBody><a:p><a:t>PRIVATE shape</a:t></a:p></p:txBody></p:sp>
                <p:sp><p:txBody><a:p><a:r><a:t>Ali</a:t></a:r><a:r><a:t>ce</a:t></a:r></a:p></p:txBody></p:sp>
            </p:spTree></p:cSld></p:sld>"),
            ("ppt/slides/slide3.xml","<p:sld show='0'><a:p><a:t>PRIVATE slide</a:t></a:p></p:sld>"),
            ("ppt/notesSlides/notesSlide1.xml","<a:p><a:t>PRIVATE notes</a:t></a:p>"),
            ("ppt/comments/comment1.xml","<a:p><a:t>PRIVATE comment</a:t></a:p>"),
        ]);
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Pptx,
                "# Slide 1\n\nAlice\n\n# Slide 2\n\n| Table |\n| --- |".into()
            )
        );
    }

    #[test]
    fn odp_skips_notes_annotations_and_scripts() {
        let bytes = fixture(&[
            ("mimetype","application/vnd.oasis.opendocument.presentation"),
            ("content.xml","<office:document-content><office:body><office:presentation>
                <draw:page><draw:frame><draw:text-box><text:p>Hello<office:annotation><text:p>PRIVATE comment</text:p></office:annotation></text:p></draw:text-box></draw:frame>
                <presentation:notes><draw:frame><text:p>PRIVATE notes</text:p></draw:frame></presentation:notes>
                <office:scripts><text:p>PRIVATE script</text:p></office:scripts></draw:page>
                <draw:page><draw:frame><table:table><table:table-row><table:table-cell><text:p>World</text:p></table:table-cell></table:table-row></table:table></draw:frame></draw:page>
            </office:presentation></office:body></office:document-content>"),
        ]);
        assert_eq!(
            extract(&bytes).unwrap(),
            (
                DocumentFormat::Odp,
                "# Slide 1\n\nHello\n\n# Slide 2\n\n| World |\n| --- |".into()
            )
        );
    }

    #[test]
    fn conflicting_office_roots() {
        assert_eq!(
            extract(&fixture(&[
                ("[Content_Types].xml", "<Types/>"),
                ("xl/workbook.xml", "<workbook/>"),
                ("ppt/presentation.xml", "<presentation/>")
            ])),
            Err(FormatError::FormatMismatch)
        );
    }
}
