use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

#[path = "support/pdf.rs"]
mod pdf_fixtures;
use pdf_fixtures::{VISIBLE, invoice_xml, pdf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "masking-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, data: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), data).unwrap();
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_masking"));
        cmd.current_dir(&self.0).env_clear().args(args);
        cmd
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(cmd: &mut Command, code: i32) -> String {
    let out = cmd.output().unwrap();
    check(cmd, out, code)
}

fn check(cmd: &Command, out: Output, code: i32) -> String {
    let err = String::from_utf8(out.stderr).unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(code), "{err}");
    for secret in [
        "Acme Labs",
        "12 Main Street",
        "Park Jimin",
        "CANARY",
        "Alice Smith",
        "홍길동",
        "010-1234-5678",
        "DE89370400440532013000",
        "123-45-6789",
    ] {
        assert!(!err.contains(secret));
        if code != 0 || cmd.get_args().any(|arg| arg == "--json" || arg == "mask") {
            assert!(!text.contains(secret));
        }
    }
    if code != 0 {
        assert!(text.is_empty());
        assert!(!err.trim().is_empty());
        return err;
    }
    text
}

fn mask(dir: &Temp, args: &[&str], code: i32) -> String {
    run(dir.cli(&["mask"]).args(args), code)
}

fn person_file(dir: &Temp, name: &str) {
    dir.write(
        "spans.json",
        json!({"spans":[{"text":name,"category":"PERSON"}]}).to_string(),
    );
}

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for &(name, content) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn office() -> [(&'static str, Vec<u8>); 2] {
    [
        (
            "docx",
            package(&[
                (
                    "[Content_Types].xml",
                    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
                ),
                (
                    "word/document.xml",
                    r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
                <w:p><w:r><w:t>Report 홍</w:t></w:r><w:r><w:t>길동</w:t></w:r><w:del><w:r><w:delText>CANARY</w:delText></w:r></w:del></w:p>
                <w:tbl><w:tr><w:tc><w:p><w:r><w:t>홍길동 010-1234-5678</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#,
                ),
                ("word/comments.xml", "<comments>CANARY</comments>"),
                ("docProps/core.xml", "<author>CANARY</author>"),
            ]),
        ),
        (
            "hwpx",
            package(&[
                ("mimetype", "application/hwp+zip"),
                (
                    "Contents/content.hpf",
                    "<package><metadata>CANARY</metadata></package>",
                ),
                (
                    "Contents/section0.xml",
                    r#"<hs:sec xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section" xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph">
                <hp:p><hp:run><hp:t>Report 홍길동</hp:t></hp:run></hp:p>
                <hp:p><hp:run><hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>홍길동 010-1234-5678</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p>
            </hs:sec>"#,
                ),
            ]),
        ),
    ]
}

#[test]
fn utf8_summary_and_non_clobber() {
    let d = Temp::new();
    let source = "900101-1234567 010-1234-5678 220-81-62517 110111-0000002 mail@example.org 4111111111111111";
    let masked = "[RRN_1] [PHONE_1] [BRN_1] [CRN_1] [EMAIL_1] [CARD_1]";
    d.write("report.txt", source);
    let summary: Value = serde_json::from_str(&mask(&d, &["report.txt", "--json"], 0)).unwrap();
    assert_eq!(summary["input_format"], "txt");
    assert_eq!(summary["output_format"], "txt");
    assert_eq!(summary["encoding"], "utf-8");
    assert_eq!(summary["output_path"], "report.masked.txt");
    assert_eq!(
        summary["counts"],
        json!({"RRN":1,"PHONE":1,"BRN":1,"CRN":1,"EMAIL":1,"CARD":1})
    );
    assert_eq!(summary["total_masked"], 6);
    assert!(summary.get("chunks").is_none());
    assert_eq!(d.read("report.masked.txt"), masked);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(d.0.join("report.masked.txt"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    d.write("report.masked.txt", "keep");
    mask(&d, &["report.txt"], 1);
    assert_eq!(d.read("report.masked.txt"), "keep");
    mask(&d, &["report.txt", "--overwrite"], 0);
    assert_eq!(d.read("report.masked.txt"), masked);
    assert_eq!(d.read("report.txt"), source);
}

#[test]
fn stdin_spans_merge_aliases_and_deterministic_matches() {
    let d = Temp::new();
    d.write("input.txt","Park Jimin 박지민 (Park Jimin) Acme Labs 010-1234-5678\n\n12 Main Street 박지민 Park Jimin Acme Labs");
    let spans = json!({"spans":[
        {"text":"박지민","category":"PERSON"},
        {"text":"Acme","category":"PERSON"},
        {"text":"Acme Labs","category":"ORG"},
        {"text":"12 Main Street","category":"ADDRESS"},
        {"text":"010-1234-5678","category":"OTHER_PII"}
    ]});
    let mut cmd = d.cli(&["mask", "input.txt", "--spans-stdin", "--stdout"]);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &spans).unwrap();
    assert_eq!(
        check(&cmd, child.wait_with_output().unwrap(), 0),
        "[PERSON_1] [PERSON_1] ([PERSON_1]) [ORG_1] [PHONE_1]\n\n[ADDRESS_1] [PERSON_1] [PERSON_1] [ORG_1]"
    );
    assert!(!d.0.join("input.masked.txt").exists());
}

#[test]
fn supplied_aliases_and_spans_file_protection() {
    let d = Temp::new();
    d.write("a.txt", "Park Jimin\n박지민");
    let spans = r#"[{"text":"박지민 (Park Jimin)","category":"PERSON"}]"#;
    d.write("entities.json", spans);
    assert_eq!(
        mask(&d, &["a.txt", "--spans", "entities.json", "--stdout"], 0),
        "[PERSON_1]\n[PERSON_1]"
    );
    mask(
        &d,
        &[
            "a.txt",
            "--spans",
            "entities.json",
            "-o",
            "./entities.json",
            "--overwrite",
        ],
        1,
    );
    assert_eq!(d.read("entities.json"), spans);
}

#[test]
fn invalid_and_oversized_spans_fail_before_output() {
    let d = Temp::new();
    d.write("input.txt", "Alice Smith");
    let args = ["input.txt", "--spans", "spans.json"];
    d.write("spans.json", r#"{"spans":[CANARY]}"#);
    mask(&d, &args, 1);
    for invalid in [
        r#"{"spans":[{"text":" ","category":"PERSON"}]}"#,
        r#"{"spans":[{"text":"Alice Smith","category":"INVALID"}]}"#,
    ] {
        d.write("spans.json", invalid);
        mask(&d, &args, 1);
    }
    let mut oversized = br#"{"spans":[]}"#.to_vec();
    oversized.resize(4 * 1024 * 1024 + 1, b' ');
    d.write("spans.json", oversized);
    mask(&d, &args, 1);
    run(
        d.cli(&["mask", "input.txt", "--spans-stdin"])
            .stdin(fs::File::open(d.0.join("spans.json")).unwrap()),
        1,
    );
    assert!(!d.0.join("input.masked.txt").exists());
}

#[test]
fn usage_errors() {
    let d = Temp::new();
    d.write("a.txt", "Alice Smith");
    for command in ["mask", "extract"] {
        for options in [
            &["--stdout", "-o", "out"][..],
            &["--stdout", "--json"],
            &["--encoding", "bad"],
        ] {
            run(d.cli(&[command, "a.txt"]).args(options), 2);
        }
    }
    run(
        &mut d.cli(&["mask", "a.txt", "--spans", "file", "--spans-stdin"]),
        2,
    );
    run(&mut d.cli(&["extract", "a.txt", "--json"]), 2);
    run(&mut d.cli(&["mask", "a.txt", "--regions", "invalid"]), 2);
    assert!(!d.0.join("out").exists());
}

#[test]
fn cp949_auto_and_explicit_extraction() {
    let d = Temp::new();
    let (bytes, _, errors) = encoding_rs::EUC_KR.encode("한글 010-1234-5678");
    assert!(!errors);
    d.write("legacy.txt", bytes);
    let summary: Value =
        serde_json::from_str(&mask(&d, &["legacy.txt", "--json", "-o", "masked"], 0)).unwrap();
    assert_eq!(summary["encoding"], "euc-kr");
    assert_eq!(d.read("masked"), "한글 [PHONE_1]");
    assert_eq!(
        run(
            &mut d.cli(&["extract", "legacy.txt", "--encoding", "cp949", "--stdout"]),
            0
        ),
        "한글 010-1234-5678"
    );
    run(
        &mut d.cli(&["extract", "legacy.txt", "--encoding", "utf-8"]),
        1,
    );
}

#[test]
fn structured_values_and_quoted_csv() {
    let d = Temp::new();
    person_file(&d, "홍길동");
    d.write(
        "a.json",
        r#"{"names":["홍길동","홍길동"],"card":4111111111111111,"count":42,"active":true}"#,
    );
    let out = mask(
        &d,
        &[
            "a.json",
            "--spans",
            "spans.json",
            "--stdout",
            "--regions",
            "none",
        ],
        0,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"names":["[PERSON_1]","[PERSON_1]"],"card":"[CARD_1]","count":42,"active":true})
    );
    d.write(
        "a.csv",
        "name,note\n홍길동,\"one,two\n홍길동 010-1234-5678\"\n",
    );
    let out = mask(&d, &["a.csv", "--spans", "spans.json", "--stdout"], 0);
    let mut csv = csv::Reader::from_reader(out.as_bytes());
    assert_eq!(
        csv.headers().unwrap(),
        &csv::StringRecord::from(vec!["name", "note"])
    );
    let rows = csv.records().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(
        rows,
        vec![csv::StringRecord::from(vec![
            "[PERSON_1]",
            "one,two\n[PERSON_1] [PHONE_1]"
        ])]
    );
}

#[test]
fn office_mask_and_offline_extract() {
    let d = Temp::new();
    person_file(&d, "홍길동");
    for (ext, data) in office() {
        let name = format!("report.{ext}");
        d.write(&name, data);
        let raw = run(&mut d.cli(&["extract", &name]), 0);
        assert!(raw.contains("Report 홍길동"));
        assert!(raw.contains("010-1234-5678"));
        assert!(!raw.contains("CANARY"));
        mask(&d, &[&name, "--overwrite", "--spans", "spans.json"], 0);
        let text = d.read("report.masked.md");
        assert_eq!(
            text,
            raw.replace("홍길동", "[PERSON_1]")
                .replace("010-1234-5678", "[PHONE_1]")
        );
    }
}

#[test]
fn xlsx_multiple_sheets() {
    let d = Temp::new();
    let first = "123-45-6789";
    let second = "123-45-6789 DE89370400440532013000";
    let sheet = |s| {
        format!(
            "<worksheet><sheetData><row><c t='inlineStr'><is><t>{s}</t></is></c></row></sheetData></worksheet>"
        )
    };
    d.write(
        "a.xlsx",
            package(&[
                ("[Content_Types].xml", "<Types/>"),
                (
                    "xl/workbook.xml",
                    "<workbook><sheets><sheet name='CANARY' r:id='a'/><sheet r:id='b'/></sheets></workbook>",
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    "<Relationships><Relationship Id='a' Target='/xl/worksheets/sheet1.xml'/><Relationship Id='b' Target='worksheets/sheet2.xml'/></Relationships>",
                ),
                ("xl/worksheets/sheet1.xml", &sheet(first)),
                ("xl/worksheets/sheet2.xml", &sheet(second)),
            ]),
    );
    let text = mask(&d, &["a.xlsx", "--stdout", "--regions", "US,EU"], 0);
    let (one, two) = text.split_once("# Sheet 2").unwrap();
    assert!(one.starts_with("# Sheet 1") && one.contains("[SSN_1]"));
    assert!(two.contains("[SSN_1] [IBAN_1]"));
}

#[test]
fn digital_pdf_worker_and_extract_file_summary() {
    let d = Temp::new();
    person_file(&d, "Alice Smith");
    let invoice = invoice_xml("Invoice");
    d.write(
        "a.pdf",
        pdf(&[Some(VISIBLE); 2], &[invoice.as_bytes()], false),
    );
    let raw = run(&mut d.cli(&["extract", "a.pdf"]), 0);
    assert_eq!(
        raw,
        format!(
            "# Page 1\n\n{VISIBLE}\n\n# Page 2\n\n{VISIBLE}\n\n# Embedded Invoice Data\n\nName: Alice Smith\n\nIBAN: DE89370400440532013000\n\n"
        )
    );
    let text = mask(
        &d,
        &[
            "a.pdf",
            "--spans",
            "spans.json",
            "--regions",
            "EU",
            "--stdout",
        ],
        0,
    );
    assert_eq!(
        text,
        raw.replace("Alice Smith", "[PERSON_1]")
            .replace("DE89370400440532013000", "[IBAN_1]")
    );
    d.write("out.md", "keep");
    let args = ["extract", "a.pdf", "--output", "out.md", "--json"];
    run(&mut d.cli(&args), 1);
    assert_eq!(d.read("out.md"), "keep");
    let summary: Value = serde_json::from_str(&run(d.cli(&args).arg("--overwrite"), 0)).unwrap();
    assert_eq!(summary["input_format"], "pdf");
    assert_eq!(summary["output_format"], "md");
    assert_eq!(summary["output_path"], "out.md");
    assert_eq!(d.read("out.md"), raw);
}

#[test]
fn invalid_documents_fail_without_leaking_content() {
    let d = Temp::new();
    d.write("broken.docx", package(&[("private.xml", "<p>CANARY</p>")]));
    d.write("locked.pdf", pdf(&[Some(VISIBLE)], &[], true));
    d.write("scan.pdf", pdf(&[None], &[], false));
    for (name, reason) in [
        ("broken.docx", "document"),
        ("locked.pdf", "encrypt"),
        ("scan.pdf", "scanned"),
    ] {
        for command in ["extract", "mask"] {
            let err = run(&mut d.cli(&[command, name, "--stdout"]), 1).to_ascii_lowercase();
            assert!(err.contains(reason), "{err}");
            assert!(!err.contains("private.xml") && !err.contains("panicked"));
        }
    }
}

#[test]
fn formats_and_regions() {
    let d = Temp::new();
    let formats: Value = serde_json::from_str(&run(&mut d.cli(&["formats", "--json"]), 0)).unwrap();
    let text = run(&mut d.cli(&["formats"]), 0);
    assert_eq!(formats["formats"].as_object().unwrap().len(), 17);
    for ext in [
        "txt", "md", "csv", "tsv", "json", "xml", "yaml", "docx", "hwpx", "odt", "xlsx", "ods",
        "pptx", "odp", "eml", "ofd", "pdf",
    ] {
        let output = match ext {
            "txt" | "csv" | "tsv" | "json" | "xml" | "yaml" => ext,
            _ => "md",
        };
        assert_eq!(formats["formats"][ext], output);
        assert!(text.contains(ext));
    }
    let encodings = [
        "auto",
        "utf-8",
        "cp949",
        "shift_jis",
        "gb18030",
        "windows-1252",
        "windows-1256",
    ];
    assert_eq!(
        formats["encodings"].as_array().unwrap().len(),
        encodings.len()
    );
    for label in encodings {
        assert!(
            formats["encodings"]
                .as_array()
                .unwrap()
                .contains(&json!(label))
        );
        assert!(text.contains(label));
    }
    assert!(formats.get("ocr_formats").is_none());
    let regions: Value = serde_json::from_str(&run(&mut d.cli(&["regions", "--json"]), 0)).unwrap();
    let text = run(&mut d.cli(&["regions"]), 0);
    let codes = regions["regions"].as_array().unwrap();
    assert_eq!(codes.len(), 12);
    for code in [
        "KR", "US", "JP", "CN", "EU", "UK", "SEA", "GCC", "IN", "CA", "AU", "LATAM",
    ] {
        assert!(codes.contains(&json!(code)));
        assert!(text.contains(code));
    }
    assert_eq!(regions["global_detectors"], json!(["EMAIL", "CARD"]));
    assert!(text.contains("EMAIL") && text.contains("CARD"));
}

#[test]
fn help_and_version() {
    let d = Temp::new();
    for flag in ["--help", "-h"] {
        let help = run(&mut d.cli(&[flag]), 0);
        for command in ["mask", "extract", "formats", "regions"] {
            assert!(help.contains(command));
        }
    }
    for flag in ["--version", "-V"] {
        assert!(run(&mut d.cli(&[flag]), 0).contains(env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn offline_input_limits_and_precedence() {
    let d = Temp::new();
    d.write("a.txt", "test");
    let mut cmd = d.cli(&["extract", "a.txt"]);
    cmd.env("MAX_UPLOAD_BYTES", "3");
    assert!(run(&mut cmd, 1).contains("MAX_INPUT_BYTES"));
    assert_eq!(run(cmd.env("MAX_INPUT_BYTES", "4"), 0), "test");
    assert!(run(cmd.env("MAX_INPUT_BYTES", "2"), 1).contains("MAX_INPUT_BYTES"));
}

#[test]
fn xml_and_tsv_preserve_structure() {
    let d = Temp::new();
    person_file(&d, "홍길동");
    d.write(
        "a.xml",
        r#"<x a="홍길동 &amp; &quot;">홍길동 &lt; <![CDATA[a@example.org]]></x>"#,
    );
    assert_eq!(
        mask(&d, &["a.xml", "--stdout", "--spans", "spans.json"], 0),
        r#"<x a="[PERSON_1] &amp; &quot;">[PERSON_1] &lt; [EMAIL_1]</x>"#
    );
    d.write(
        "spans.json",
        json!({"spans":[
            {"text":"Acme Labs","category":"ORG"},
            {"text":"12 Main Street","category":"ADDRESS"}
        ]})
        .to_string(),
    );
    d.write("a.tsv", "Acme Labs\t12 Main Street\t010-1234-5678\n");
    let out = mask(&d, &["a.tsv", "--stdout", "--spans", "spans.json"], 0);
    assert_eq!(out.trim_end(), "[ORG_1]\t[ADDRESS_1]\t[PHONE_1]");
}

#[test]
fn overwrite_keeps_input_and_does_not_follow_destination_links() {
    let d = Temp::new();
    d.write("source.txt", "original");
    for command in ["mask", "extract"] {
        run(
            &mut d.cli(&[command, "source.txt", "-o", "./source.txt", "--overwrite"]),
            1,
        );
    }
    assert_eq!(d.read("source.txt"), "original");
    #[cfg(unix)]
    {
        d.write("other", "keep");
        std::os::unix::fs::symlink("other", d.0.join("out")).unwrap();
        run(
            &mut d.cli(&["extract", "source.txt", "-o", "out", "--overwrite"]),
            0,
        );
        assert_eq!(d.read("other"), "keep");
        assert_eq!(d.read("out"), "original");
    }
}

#[test]
fn all_regions_and_global_detectors() {
    let d = Temp::new();
    d.write("a.txt", "010-1234-5678 123-45-6789 mail@example.org");
    let text = mask(&d, &["a.txt", "--regions", "all", "--stdout"], 0);
    assert_eq!(text, "[PHONE_1] [SSN_1] [EMAIL_1]");
}
