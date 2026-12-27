use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Duration,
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
    let err = String::from_utf8(out.stderr).unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(code), "{err}");
    for secret in [
        "mock-secret",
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

fn serve(mut socket: TcpStream) {
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut input = BufReader::new(&socket);
    let mut lines = (&mut input).lines().map(Result::unwrap);
    let route = lines.next().unwrap();
    let mut length = None;
    let mut auth = None;
    for line in lines.take_while(|s| !s.is_empty()) {
        let (name, value) = line.split_once(':').unwrap();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = Some(value.trim().parse().unwrap()),
            "authorization" => auth = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    assert_eq!(auth.as_deref(), Some("Bearer mock-secret"));
    let mut bytes = vec![0; length.unwrap()];
    input.read_exact(&mut bytes).unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["model"], "test-model");
    let responses = route.starts_with("POST /v1/responses ");
    let chunk = if responses {
        &body["input"]
    } else {
        assert!(route.starts_with("POST /v1/chat/completions "));
        &body["messages"][1]["content"]
    }
    .as_str()
    .unwrap();
    let spans: Vec<_> = ["홍길동", "Alice Smith"]
        .into_iter()
        .filter(|name| chunk.contains(name))
        .map(|name| json!({"text":name,"category":"PERSON"}))
        .collect();
    let content = json!({"spans":spans}).to_string();
    let reply = if responses {
        json!({"status":"completed","output":[{
            "type":"message","status":"completed",
            "content":[{"type":"output_text","text":content}]
        }]})
    } else {
        json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]})
    };
    respond(&mut socket, reply);
}

fn respond(socket: &mut TcpStream, reply: Value) {
    let body = reply.to_string();
    write!(socket,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ).unwrap();
}

fn mask(dir: &Temp, args: &[&str], file_key: bool, remote: bool, code: i32) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    // IPv4-mapped IPv6 fails IpAddr::is_loopback but still reaches only our local listener.
    let host = if remote {
        "[::ffff:127.0.0.1]"
    } else {
        "127.0.0.1"
    };
    let mut cmd = dir.cli(&["mask"]);
    cmd.args(args).args([
        "--model",
        "test-model",
        "--base-url",
        &format!("http://{host}:{}/v1", addr.port()),
    ]);
    if file_key {
        dir.write("key", "mock-secret\r\n");
        cmd.env("LLM_API_KEY_FILE", dir.0.join("key"));
    } else {
        cmd.env("LLM_API_KEY", "mock-secret");
    }
    let worker = thread::spawn(move || {
        let mut calls = 0;
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut byte = [0];
            if stream.peek(&mut byte).unwrap() == 0 {
                break;
            }
            serve(stream);
            calls += 1;
        }
        calls
    });
    let result = run(&mut cmd, code);
    // Wake accept with an empty connection after the process exits.
    drop(TcpStream::connect(addr).unwrap());
    let calls = worker.join().unwrap();
    if code == 0 {
        assert!(calls > 0);
    } else {
        assert_eq!(calls, 0);
    }
    result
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
    d.write("report.txt", "Alice Smith 010-1234-5678");
    let summary: Value =
        serde_json::from_str(&mask(&d, &["report.txt", "--json"], false, false, 0)).unwrap();
    assert_eq!(summary["input_format"], "txt");
    assert_eq!(summary["output_format"], "txt");
    assert_eq!(summary["encoding"], "utf-8");
    assert_eq!(summary["output_path"], "report.masked.txt");
    assert_eq!(summary["counts"], json!({"PERSON":1,"PHONE":1}));
    assert_eq!(summary["total_masked"], 2);
    assert_eq!(summary["chunks"], 1);
    assert_eq!(d.read("report.masked.txt"), "[PERSON_1] [PHONE_1]");
    d.write("report.masked.txt", "keep");
    mask(&d, &["report.txt"], false, false, 1);
    assert_eq!(d.read("report.masked.txt"), "keep");
    mask(&d, &["report.txt", "--overwrite"], false, false, 0);
    assert_eq!(d.read("report.masked.txt"), "[PERSON_1] [PHONE_1]");
}

#[test]
fn key_file_responses_and_remote_opt_in() {
    let d = Temp::new();
    d.write("input.txt", "Alice Smith");
    mask(&d, &["input.txt", "--stdout"], true, true, 1);
    assert_eq!(
        mask(
            &d,
            &[
                "input.txt",
                "--stdout",
                "--api-mode",
                "responses",
                "--allow-remote-llm"
            ],
            true,
            true,
            0
        ),
        "[PERSON_1]"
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
            &["--api-key", "mock-secret"],
        ] {
            run(d.cli(&[command, "a.txt"]).args(options), 2);
        }
    }
    run(&mut d.cli(&["extract", "a.txt", "--json"]), 2);
    run(&mut d.cli(&["mask", "a.txt", "--regions", "invalid"]), 2);
    assert!(!d.0.join("out").exists());
}

#[test]
fn cp949_auto_and_explicit_extraction() {
    let d = Temp::new();
    let (bytes, _, errors) = encoding_rs::EUC_KR.encode("한글 홍길동");
    assert!(!errors);
    d.write("legacy.txt", bytes);
    let summary: Value = serde_json::from_str(&mask(
        &d,
        &["legacy.txt", "--json", "-o", "masked"],
        false,
        false,
        0,
    ))
    .unwrap();
    assert_eq!(summary["encoding"], "euc-kr");
    assert_eq!(d.read("masked"), "한글 [PERSON_1]");
    assert_eq!(
        run(
            &mut d.cli(&["extract", "legacy.txt", "--encoding", "cp949", "--stdout"]),
            0
        ),
        "한글 홍길동"
    );
    run(
        &mut d.cli(&["extract", "legacy.txt", "--encoding", "utf-8"]),
        1,
    );
}

#[test]
fn structured_values_and_quoted_csv() {
    let d = Temp::new();
    d.write(
        "a.json",
        r#"{"names":["홍길동","홍길동"],"card":4111111111111111,"count":42,"active":true}"#,
    );
    let out = mask(
        &d,
        &["a.json", "--stdout", "--regions", "none"],
        false,
        false,
        0,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"names":["[PERSON_1]","[PERSON_1]"],"card":"[CARD_1]","count":42,"active":true})
    );
    d.write("a.csv", "name,note\n홍길동,\"one,two\n홍길동\"\n");
    let out = mask(&d, &["a.csv", "--stdout"], false, false, 0);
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
            "one,two\n[PERSON_1]"
        ])]
    );
}

#[test]
fn office_mask_and_offline_extract() {
    let d = Temp::new();
    for (ext, data) in office() {
        let name = format!("report.{ext}");
        d.write(&name, data);
        let raw = run(
            d.cli(&["extract", &name])
                .env("LLM_BASE_URL", "http://127.0.0.1:1/v1"),
            0,
        );
        assert!(raw.contains("Report 홍길동"));
        assert!(raw.contains("010-1234-5678"));
        assert!(!raw.contains("CANARY"));
        mask(&d, &[&name, "--overwrite"], false, false, 0);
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
    let text = mask(
        &d,
        &["a.xlsx", "--stdout", "--regions", "US,EU"],
        false,
        false,
        0,
    );
    let (one, two) = text.split_once("# Sheet 2").unwrap();
    assert!(one.starts_with("# Sheet 1") && one.contains("[SSN_1]"));
    assert!(two.contains("[SSN_1] [IBAN_1]"));
}

#[test]
fn digital_pdf_worker_and_extract_file_summary() {
    let d = Temp::new();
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
        &["a.pdf", "--regions", "EU", "--stdout"],
        false,
        false,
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
        ("scan.pdf", "ocr"),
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
    assert_eq!(
        formats["ocr_formats"],
        json!({"png":"md","jpeg":"md","webp":"md"})
    );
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
    cmd.env("MAX_UPLOAD_BYTES", "3")
        .env("LLM_API_KEY_FILE", "missing")
        .env("LLM_BASE_URL", "invalid");
    assert!(run(&mut cmd, 1).contains("MAX_INPUT_BYTES"));
    assert_eq!(run(cmd.env("MAX_INPUT_BYTES", "4"), 0), "test");
    assert!(run(cmd.env("MAX_INPUT_BYTES", "2"), 1).contains("MAX_INPUT_BYTES"));
}

#[test]
fn optional_ocr_is_local_and_receives_no_credentials() {
    let d = Temp::new();
    let png = b"\x89PNG\r\n\x1a\n";
    d.write("scan.png", png);
    let mut cmd = d.cli(&["extract", "scan.png"]);
    cmd.env("LLM_API_KEY", "mock-secret");
    assert!(run(&mut cmd, 1).contains("OCR"));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut input = BufReader::new(&stream);
        let mut lines = (&mut input).lines().map(Result::unwrap);
        assert!(lines.next().unwrap().starts_with("POST /ocr "));
        for header in lines.take_while(|s| !s.is_empty()) {
            assert!(!header.to_ascii_lowercase().starts_with("authorization:"));
        }
        let mut body = [0; 8];
        input.read_exact(&mut body).unwrap();
        assert_eq!(&body, png);
        respond(&mut stream, json!({"pages":["Alice Smith"]}));
    });
    assert_eq!(
        run(cmd.args(["--ocr", "--ocr-base-url", &url]), 0),
        "Alice Smith"
    );
    server.join().unwrap();
}

#[test]
fn overwrite_keeps_input_and_does_not_follow_destination_links() {
    let d = Temp::new();
    d.write("source.txt", "original");
    run(
        &mut d.cli(&["extract", "source.txt", "-o", "./source.txt", "--overwrite"]),
        1,
    );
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
    let text = mask(
        &d,
        &["a.txt", "--regions", "all", "--stdout"],
        false,
        false,
        0,
    );
    assert_eq!(text, "[PHONE_1] [SSN_1] [EMAIL_1]");
}
