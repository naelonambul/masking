use super::{
    FormatError::{self, *},
    limits::ExtractBudget,
    xml::{self, Node},
};
use lopdf::{Document, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Response {
    Success { ok: bool, markdown: String },
    Failure { ok: bool, error: FormatError },
}

pub fn run_worker_stdio() -> io::Result<()> {
    let limit = std::env::var("MAX_INPUT_BYTES")
        .or_else(|_| std::env::var("MAX_UPLOAD_BYTES"))
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_else(|| crate::config::Config::default().max_input_bytes)
        .min(ExtractBudget::default().max_total_decompressed_bytes);
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    let result = if bytes.len() > limit {
        Err(ArchiveLimitExceeded)
    } else {
        extract_in_worker(&bytes)
    };
    let response = match result {
        Ok(markdown) => Response::Success { ok: true, markdown },
        Err(error) => Response::Failure { ok: false, error },
    };
    serde_json::to_writer(io::stdout().lock(), &response)?;
    Ok(())
}

pub fn extract_via_worker(
    bytes: &[u8],
    worker_bin: &Path,
    timeout: Duration,
) -> Result<String, FormatError> {
    let limit = ExtractBudget::default().max_extracted_utf8_bytes;
    let mut command = Command::new(worker_bin);
    command.args(["--extract-worker", "pdf"]);
    let data = exchange(command, bytes, timeout, limit + 64 * 1024)?;
    match serde_json::from_slice(&data).map_err(|_| IncompleteExtraction)? {
        Response::Success { ok: true, markdown }
            if markdown.len() <= limit && !markdown.trim().is_empty() =>
        {
            Ok(markdown)
        }
        Response::Failure { ok: false, error } => Err(error),
        _ => Err(IncompleteExtraction),
    }
}

fn exchange(
    mut command: Command,
    bytes: &[u8],
    timeout: Duration,
    wire_limit: usize,
) -> Result<Vec<u8>, FormatError> {
    if bytes.len() > ExtractBudget::default().max_total_decompressed_bytes {
        return Err(ArchiveLimitExceeded);
    }
    let bytes = bytes.to_vec();
    let start = Instant::now();
    let mut child = command
        .env_clear()
        .env("MAX_INPUT_BYTES", bytes.len().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| IncompleteExtraction)?;

    // Own both pipe ends in separate threads so neither a full pipe nor a
    // stalled worker can block the deadline check.
    let result = (|| {
        let mut input = child.stdin.take().ok_or(IncompleteExtraction)?;
        let output = child.stdout.take().ok_or(IncompleteExtraction)?;
        let writer = thread::Builder::new()
            .spawn(move || input.write_all(&bytes))
            .map_err(|_| IncompleteExtraction)?;
        let reader = thread::Builder::new()
            .spawn(move || {
                let mut data = Vec::new();
                output
                    .take(wire_limit as u64 + 1)
                    .read_to_end(&mut data)
                    .map_err(|_| IncompleteExtraction)?;
                if data.len() > wire_limit {
                    return Err(IncompleteExtraction);
                }
                Ok(data)
            })
            .map_err(|_| IncompleteExtraction)?;

        let mut reader = Some(reader);
        let mut writer = Some(writer);
        let mut response = None;
        loop {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(ExtractionTimeout);
            }
            if writer.as_ref().is_some_and(thread::JoinHandle::is_finished) {
                writer
                    .take()
                    .unwrap()
                    .join()
                    .map_err(|_| IncompleteExtraction)?
                    .map_err(|_| IncompleteExtraction)?;
            }
            if reader.as_ref().is_some_and(thread::JoinHandle::is_finished) {
                response = Some(
                    reader
                        .take()
                        .unwrap()
                        .join()
                        .map_err(|_| IncompleteExtraction)??,
                );
            }
            if writer.is_none()
                && reader.is_none()
                && let Some(status) = child.try_wait().map_err(|_| IncompleteExtraction)?
            {
                if !status.success() {
                    return Err(IncompleteExtraction);
                }
                return response.ok_or(IncompleteExtraction);
            }
            thread::sleep(remaining.min(Duration::from_millis(2)));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn append(out: &mut String, text: &str, limit: usize) -> Result<(), FormatError> {
    if out.len() + text.len() > limit {
        return Err(ArchiveLimitExceeded);
    }
    out.push_str(text);
    Ok(())
}

fn unsupported_object(obj: &Object) -> bool {
    let dict = match obj {
        Object::Array(items) => return items.iter().any(unsupported_object),
        Object::Dictionary(dict) => dict,
        Object::Stream(stream) => &stream.dict,
        Object::Name(name) => return name == b"JavaScript" || name == b"JS",
        _ => return false,
    };
    dict.get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|s| s == b"FileAttachment")
        || dict.has(b"JS")
        || dict.has(b"JavaScript")
        || dict.iter().any(|(_, value)| unsupported_object(value))
}

fn has_image(doc: &Document, page: ObjectId, budget: &mut ExtractBudget) -> lopdf::Result<bool> {
    let mut node = doc.get_dictionary(page)?;
    let mut visited = HashSet::new();
    while !node.has(b"Resources") && node.has(b"Parent") {
        let parent = node.get(b"Parent")?.as_reference()?;
        if !visited.insert(parent) {
            return Err(lopdf::Error::ReferenceCycle(parent));
        }
        node = doc.get_dictionary(parent)?;
    }
    let mut pending = vec![(node, doc.get_and_decode_page_content(page)?)];
    let mut seen = HashSet::new();
    while let Some((owner, content)) = pending.pop() {
        for op in content.operations {
            if op.operator == "BI" {
                return Ok(true);
            }
            if op.operator != "Do" {
                continue;
            }
            let [name] = op.operands.as_slice() else {
                return Err(lopdf::Error::Syntax("invalid Do".into()));
            };
            let resources = owner.get_deref(b"Resources", doc)?.as_dict()?;
            let objects = resources.get_deref(b"XObject", doc)?.as_dict()?;
            let (id, obj) = doc.dereference(objects.get(name.as_name()?)?)?;
            if id.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            let stream = obj.as_stream()?;
            match stream.dict.get_deref(b"Subtype", doc)?.as_name()? {
                b"Image" => return Ok(true),
                b"Form" => {
                    let data = decode(stream, budget)
                        .map_err(|_| lopdf::Error::Syntax("invalid form".into()))?;
                    let owner = if stream.dict.has(b"Resources") {
                        &stream.dict
                    } else {
                        owner
                    };
                    pending.push((owner, lopdf::content::Content::decode(&data)?));
                }
                _ => {}
            }
        }
    }
    Ok(false)
}

fn extract_in_worker(bytes: &[u8]) -> Result<String, FormatError> {
    // Check the raw marker for malformed trailers. For successful loads use
    // the parsed key or lopdf's original encryption state, since empty-password
    // decryption removes the key and ordinary page text can contain /Encrypt.
    let marker = bytes.windows(8).any(|s| s == b"/Encrypt");
    let mut doc = Document::load_mem(bytes).map_err(|_| {
        if marker {
            EncryptedDocument
        } else {
            IncompleteExtraction
        }
    })?;
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err(EncryptedDocument);
    }
    let mut budget = ExtractBudget::default();
    let limit = budget.max_extracted_utf8_bytes;
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err(IncompleteExtraction);
    }
    if pages.len() > budget.max_pdf_pages {
        return Err(ArchiveLimitExceeded);
    }
    let mut out = String::new();
    let mut digital = false;
    for (number, id) in pages {
        // Bound page inflation before lopdf concatenates the content streams.
        for stream_id in doc.get_page_contents(id) {
            let stream = doc
                .get_object_mut(stream_id)
                .and_then(Object::as_stream_mut)
                .map_err(|_| IncompleteExtraction)?;
            if stream.dict.has(b"Filter") {
                let data = decode(stream, &mut budget)?;
                stream.set_plain_content(data);
            } else {
                budget.charge_entry(stream.content.len(), stream.content.len() as u64)?;
            }
        }
        let text = doc
            .extract_text(&[number])
            .map_err(|_| IncompleteExtraction)?;
        let text = text.trim();
        if text.is_empty() {
            if has_image(&doc, id, &mut budget).map_err(|_| IncompleteExtraction)? {
                return Err(ScannedPdf);
            }
        } else {
            digital = true;
        }
        append(&mut out, &format!("# Page {number}\n\n"), limit)?;
        for line in text.lines() {
            append(&mut out, line.trim_end(), limit)?;
            append(&mut out, "\n", limit)?;
        }
        append(&mut out, "\n", limit)?;
    }
    if doc.objects.values().any(unsupported_object) {
        return Err(UnsupportedContent);
    }
    let files = attachments(&doc).map_err(|_| UnsupportedContent)?;
    if !digital {
        return Err(IncompleteExtraction);
    }
    if !files.is_empty() {
        append(&mut out, "# Embedded Invoice Data\n\n", limit)?;
        for stream in files {
            let data = decode(stream, &mut budget)?;
            invoice(&data, &mut out, limit)?;
        }
    }
    Ok(out)
}

// A file can occur in both the name tree and AF, and F and UF commonly
// reference the same stream. Preserve first-seen order across those aliases.
fn attachments(doc: &Document) -> lopdf::Result<Vec<&Stream>> {
    let catalog = doc.catalog()?;
    let mut specs = Vec::new();
    if catalog.has(b"Names") {
        let names = catalog.get_deref(b"Names", doc)?.as_dict()?;
        if names.has(b"EmbeddedFiles") {
            let mut pending = vec![names.get(b"EmbeddedFiles")?];
            let mut visited = HashSet::new();
            while let Some(item) = pending.pop() {
                let (id, node) = doc.dereference(item)?;
                if let Some(id) = id
                    && !visited.insert(id)
                {
                    return Err(lopdf::Error::ReferenceCycle(id));
                }
                let node = node.as_dict()?;
                if node.has(b"Kids") {
                    pending.extend(node.get_deref(b"Kids", doc)?.as_array()?.iter().rev());
                }
                if node.has(b"Names") || !node.has(b"Kids") {
                    for pair in node.get_deref(b"Names", doc)?.as_array()?.chunks(2) {
                        pair[0].as_str()?;
                        specs.push(
                            pair.get(1)
                                .ok_or(lopdf::Error::Syntax("missing filespec".into()))?,
                        );
                    }
                }
            }
        }
    }
    if catalog.has(b"AF") {
        specs.extend(catalog.get_deref(b"AF", doc)?.as_array()?);
    }
    let mut files = Vec::new();
    let mut streams = HashSet::new();
    let mut seen = HashSet::new();
    for spec in specs {
        let (id, spec) = doc.dereference(spec)?;
        if id.is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let ef = spec.as_dict()?.get_deref(b"EF", doc)?.as_dict()?;
        if !ef.has(b"F") && !ef.has(b"UF") {
            return Err(lopdf::Error::Syntax("missing embedded stream".into()));
        }
        for (_, value) in ef {
            let (id, obj) = doc.dereference(value)?;
            if id.is_none_or(|id| streams.insert(id)) {
                files.push(obj.as_stream()?);
            }
        }
    }
    for (id, obj) in &doc.objects {
        if let Object::Stream(stream) = obj
            && stream.dict.has_type(b"EmbeddedFile")
            && !streams.contains(id)
        {
            return Err(lopdf::Error::Syntax("unlisted attachment".into()));
        }
    }
    Ok(files)
}

fn decode(stream: &Stream, budget: &mut ExtractBudget) -> Result<Vec<u8>, FormatError> {
    let size = stream.content.len();
    let data = if stream.dict.has(b"Filter") {
        if stream.filters().map_err(|_| UnsupportedContent)? != [b"FlateDecode".as_slice()] {
            return Err(UnsupportedContent);
        }
        let mut data = Vec::new();
        let mut decoder = flate2::Decompress::new(true);
        let mut block = [0; 8192];
        loop {
            let start = decoder.total_in() as usize;
            let status = decoder
                .decompress(
                    &stream.content[start..],
                    &mut block,
                    flate2::FlushDecompress::None,
                )
                .map_err(|_| UnsupportedContent)?;
            let written = decoder.total_out() as usize - data.len();
            if data.len() + written > budget.max_entry_bytes {
                return Err(ArchiveLimitExceeded);
            }
            data.extend_from_slice(&block[..written]);
            if status == flate2::Status::StreamEnd {
                if decoder.total_in() as usize != size {
                    return Err(UnsupportedContent);
                }
                break;
            }
            if written == 0 && decoder.total_in() as usize == start {
                return Err(UnsupportedContent);
            }
        }
        data
    } else {
        if size > budget.max_entry_bytes {
            return Err(ArchiveLimitExceeded);
        }
        stream.content.clone()
    };
    budget.charge_entry(data.len(), size as u64)?;
    Ok(data)
}

fn invoice(data: &[u8], out: &mut String, limit: usize) -> Result<(), FormatError> {
    let input = std::str::from_utf8(data).map_err(|_| UnsupportedContent)?;
    if !input
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('<')
    {
        return Err(UnsupportedContent);
    }
    let mut root = false;
    let mut leaf = false;
    let mut value = String::new();
    xml::parse(input, |event| {
        match event {
            Node::Start(name, _) => {
                if !root
                    && !matches!(
                        name,
                        "CrossIndustryInvoice" | "Invoice" | "CreditNote" | "DebitNote"
                    )
                {
                    return Err(UnsupportedContent);
                }
                root = true;
                leaf = true;
                value.clear();
            }
            Node::Text(s) if leaf => append(&mut value, s, limit)?,
            Node::End(name) => {
                if leaf && !value.trim().is_empty() {
                    for part in [name, ": ", value.trim(), "\n\n"] {
                        append(out, part, limit)?;
                    }
                }
                leaf = false;
            }
            _ => {}
        }
        Ok(())
    })?;
    xml::validate_namespaces(input)
}

#[cfg(test)]
#[path = "../../tests/support/pdf.rs"]
mod fixtures;

#[cfg(test)]
mod tests {
    use super::{fixtures::*, *};

    #[cfg(unix)]
    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[cfg(unix)]
    #[test]
    fn worker_handles_full_pipes_and_exact_wire_limit() {
        let bytes = vec![b'x'; 1024 * 1024];
        let data = exchange(
            shell("/bin/cat"),
            &bytes,
            Duration::from_secs(5),
            bytes.len(),
        )
        .unwrap();
        assert_eq!(data, bytes);
        assert_eq!(
            exchange(shell("printf abc"), b"", Duration::from_secs(5), 2),
            Err(IncompleteExtraction)
        );
        assert_eq!(
            exchange(shell("exit 1"), b"", Duration::from_secs(5), 2),
            Err(IncompleteExtraction)
        );
    }

    #[cfg(unix)]
    #[test]
    fn worker_deadline_covers_blocked_input_and_closed_pipes() {
        for script in ["exec /bin/sleep 10", "exec 1>&-; exec /bin/sleep 10"] {
            let start = Instant::now();
            let bytes = if script.starts_with("exec 1") {
                vec![]
            } else {
                vec![0; 1024 * 1024]
            };
            assert_eq!(
                exchange(shell(script), &bytes, Duration::from_millis(100), 32),
                Err(ExtractionTimeout)
            );
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn digital_pages_exclude_metadata_and_annotations() {
        let data = pdf(&[Some(VISIBLE); 2], &[], false);
        assert_eq!(
            extract_in_worker(&data).unwrap(),
            format!("# Page 1\n\n{VISIBLE}\n\n# Page 2\n\n{VISIBLE}\n\n")
        );
    }

    #[test]
    fn rejects_scanned_and_mixed_pages() {
        for pages in [&[None][..], &[Some(VISIBLE), None], &[None; 20]] {
            assert_eq!(extract_in_worker(&pdf(pages, &[], false)), Err(ScannedPdf));
        }
        assert_eq!(
            extract_in_worker(&pdf(&[Some("")], &[], false)),
            Err(IncompleteExtraction)
        );
        assert_eq!(
            extract_in_worker(&pdf(&[None; 21], &[], false)),
            Err(ScannedPdf)
        );
        assert_eq!(
            extract_in_worker(&pdf(&[None], &[b"<Invoice/>"], false)),
            Err(ScannedPdf)
        );
        let mut doc =
            Document::load_mem(&pdf(&[Some(VISIBLE), Some(VISIBLE)], &[], false)).unwrap();
        let last = doc.get_page_contents(doc.get_pages()[&2])[0];
        doc.get_object_mut(last)
            .unwrap()
            .as_stream_mut()
            .unwrap()
            .dict
            .set("Filter", Object::Name(b"Unknown".to_vec()));
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        assert_eq!(extract_in_worker(&bytes), Err(UnsupportedContent));
    }

    #[test]
    fn unused_image_is_blank() {
        let mut doc = Document::load_mem(&pdf(&[None], &[], false)).unwrap();
        let id = doc.get_page_contents(doc.get_pages()[&1])[0];
        doc.get_object_mut(id)
            .unwrap()
            .as_stream_mut()
            .unwrap()
            .set_plain_content(b"q Q".to_vec());
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        assert_eq!(extract_in_worker(&bytes), Err(IncompleteExtraction));
    }

    #[test]
    fn page_bounds() {
        assert_eq!(
            extract_in_worker(&pdf(&[], &[], false)),
            Err(IncompleteExtraction)
        );
        assert_eq!(
            extract_in_worker(&pdf(&[Some(VISIBLE); 201], &[], false)),
            Err(ArchiveLimitExceeded)
        );
    }

    #[test]
    fn rejects_empty_password_encryption() {
        let data = pdf(&[Some(VISIBLE)], &[], true);
        assert!(Document::load_mem(&data).unwrap().was_encrypted());
        assert_eq!(extract_in_worker(&data), Err(EncryptedDocument));
    }

    #[test]
    fn encryption_marker_in_text_is_not_a_trailer_key() {
        let data = pdf(&[Some("Example /Encrypt")], &[], false);
        assert!(
            extract_in_worker(&data)
                .unwrap()
                .contains("Example /Encrypt")
        );
    }

    #[test]
    fn bounded_inflation_requires_complete_stream() {
        let mut stream = Stream::new(lopdf::Dictionary::new(), vec![b'x'; 9000]);
        stream.compress().unwrap();
        let mut budget = ExtractBudget::default();
        budget.max_entry_bytes = 8999;
        assert_eq!(decode(&stream, &mut budget), Err(ArchiveLimitExceeded));
        stream.content.pop();
        assert_eq!(
            decode(&stream, &mut ExtractBudget::default()),
            Err(UnsupportedContent)
        );
    }

    #[test]
    fn hybrid_invoices() {
        for root in ["CrossIndustryInvoice", "Invoice", "CreditNote", "DebitNote"] {
            let xml = invoice_xml(root);
            let data = pdf(&[Some(VISIBLE)], &[xml.as_bytes()], false);
            assert_eq!(
                extract_in_worker(&data).unwrap(),
                format!(
                    "# Page 1\n\n{VISIBLE}\n\n# Embedded Invoice Data\n\nName: Alice Smith\n\nIBAN: DE89370400440532013000\n\n"
                )
            );
        }
    }

    #[test]
    fn rejects_any_unsupported_or_unsafe_attachment() {
        for data in [b"PK\x03\x04".as_slice(), b"<other/>", b"\xff", b"alert(1)"] {
            assert_eq!(
                extract_in_worker(&pdf(&[Some(VISIBLE)], &[b"<Invoice/>", data], false)),
                Err(UnsupportedContent)
            );
        }
        assert_eq!(
            extract_in_worker(&pdf(
                &[Some(VISIBLE)],
                &[b"<!DOCTYPE Invoice><Invoice/>"],
                false
            )),
            Err(UnsafeXml)
        );
    }
}
