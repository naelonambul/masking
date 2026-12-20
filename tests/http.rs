use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use masking::{
    config::{Config, LlmApiMode},
    detector::Region,
    server::router,
};
use reqwest::{
    Client, Response,
    multipart::{Form, Part},
};
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::TcpListener,
    time::{sleep, timeout},
};

const INPUT: &str = "홍길동,010-1234-5678\r\n홍길동,서울회사   \n홍길동,서울회사\n";
const EXPECTED: &str = "[PERSON_1],[PHONE_1]\r\n[PERSON_1],[ORG_1]   \n[PERSON_1],[ORG_1]\n";

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

struct TestApp {
    client: Client,
    base: String,
    calls: Arc<AtomicUsize>,
}
impl TestApp {
    async fn health(&self) -> Value {
        self.client
            .get(format!("{}/health", self.base))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn assert_no_output(&self, url: &str) {
        for path in ["preview", "download"] {
            let response = self
                .client
                .get(format!("{url}/{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 409);
            assert!(response.bytes().await.unwrap().is_empty());
        }
    }

    async fn start(mode: &'static str, auth: bool) -> Self {
        Self::with_config(mode, auth, Config::default()).await
    }

    async fn with_config(mode: &'static str, auth: bool, defaults: Config) -> Self {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let responses_count = calls.clone();
        let mock = Router::new()
            .route("/v1/models", get(|| async { Json(json!({"data":[]})) }))
            .route(
                "/v1/responses",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let call = responses_count.fetch_add(1, Ordering::SeqCst);
                    async move {
                        assert_eq!(headers["authorization"], "Bearer mock-secret");
                        assert_eq!(body.as_object().unwrap().len(), 3);
                        assert_eq!(body["model"], "qwen2.5:14b");
                        assert!(body["instructions"].as_str().unwrap().contains("Extract sensitive personal information"));
                        assert_eq!(body["input"], "Alice Smith\n");
                        Json(json!({
                            "status": if call == 0 { "completed" } else { "incomplete" },
                            "output":[{"type":"message","status":"completed","content":[
                                {"type":"output_text","text":r#"{"spans":[{"text":"Alice Smith","category":"PERSON"}]}"#}
                            ]}]
                        }))
                    }
                }),
            )
            .route(
                "/v1/chat/completions",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let call = count.fetch_add(1, Ordering::SeqCst);
                    async move {
                        assert_eq!(headers["authorization"], "Bearer mock-secret");
                        assert_eq!(body["temperature"], 0.0);
                        assert_eq!(body["model"], "qwen2.5:14b");
                        assert_eq!(body["messages"][0]["role"], "system");
                        let chunk = body["messages"][1]["content"].as_str().unwrap();
                        if mode == "500" || (mode == "retry" && call == 0) {
                            return (StatusCode::INTERNAL_SERVER_ERROR, chunk.to_owned())
                                .into_response();
                        }
                        if mode == "slow" {
                            sleep(Duration::from_millis(150)).await
                        }
                        let mut spans = Vec::new();
                        for (text, category) in [
                            ("홍길동", "PERSON"),
                            ("서울회사", "ORG"),
                            ("Alice Smith", "PERSON"),
                        ] {
                            if chunk.contains(text) {
                                spans.push(json!({"text":text,"category":category}))
                            }
                        }
                        let content = if mode == "bad" && call > 0 {
                            format!("invalid {chunk}")
                        } else {
                            format!("```json\n{}\n```", json!({"spans":spans}))
                        };
                        let mut choice = json!({"message":{"content":content}});
                        if mode != "missing" {
                            choice["finish_reason"] = match mode {
                                "null" => Value::Null,
                                "length" | "content_filter" => json!(mode),
                                _ => json!("stop"),
                            };
                        }
                        Json(json!({"choices":[choice]})).into_response()
                    }
                }),
            );
        let config = Config {
            pdf_worker_bin: Some(std::path::PathBuf::from(env!("CARGO_BIN_EXE_masking"))),
            llm_base_url: format!("{}/v1", serve(mock).await),
            llm_api_key: Some("mock-secret".into()),
            access_token: auth.then(|| "private-token".into()),
            chunk_max_chars: if mode == "formats" { 1024 } else { 19 },
            max_upload_bytes: if mode == "formats" { 64 * 1024 } else { 128 },
            max_concurrent_jobs: 1,
            job_ttl_secs: 1,
            ..defaults
        };
        Self {
            client: Client::builder().no_proxy().build().unwrap(),
            base: serve(router(config).unwrap()).await,
            calls,
        }
    }
    async fn upload(&self, data: &str, token: Option<&str>) -> Response {
        let form = Form::new().part("file", Part::text(data.to_owned()).file_name("홍길동.csv"));
        let mut request = self
            .client
            .post(format!("{}/api/mask", self.base))
            .multipart(form);
        if let Some(token) = token {
            request = request.bearer_auth(token)
        }
        request.send().await.unwrap()
    }
    async fn submit(&self) -> String {
        let response = self.upload(INPUT, None).await;
        assert_eq!(response.status(), 202);
        let info = response.json::<Value>().await.unwrap();
        assert_eq!(info["status"], "queued");
        assert_eq!(info["completed_chunks"], 0);
        assert_eq!(info["total_chunks"], 3);
        assert_eq!(info["detected_encoding"], "utf-8");
        format!(
            "{}/api/jobs/{}",
            self.base,
            info["job_id"].as_str().unwrap()
        )
    }
    async fn poll(&self, url: &str) -> Value {
        timeout(Duration::from_secs(5), async {
            loop {
                let info = self
                    .client
                    .get(url)
                    .send()
                    .await
                    .unwrap()
                    .json::<Value>()
                    .await
                    .unwrap();
                if info["status"] == "completed" || info["status"] == "failed" {
                    return info;
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn responses_end_to_end() {
    let config = Config {
        llm_api_mode: LlmApiMode::Responses,
        ..Config::default()
    };
    let app = TestApp::with_config("ok", false, config).await;
    for expected in ["completed", "failed"] {
        let response = app.upload("Alice Smith\n", None).await;
        assert_eq!(response.status(), 202);
        let job = response.json::<Value>().await.unwrap();
        let url = format!("{}/api/jobs/{}", app.base, job["job_id"].as_str().unwrap());
        assert_eq!(app.poll(&url).await["status"], expected);
        for path in ["preview", "download"] {
            let response = app
                .client
                .get(format!("{url}/{path}"))
                .send()
                .await
                .unwrap();
            if expected == "completed" {
                assert_eq!(response.status(), 200);
                assert_eq!(response.text().await.unwrap(), "[PERSON_1]\n");
            } else {
                assert_eq!(response.status(), 409);
                assert!(response.bytes().await.unwrap().is_empty());
            }
        }
    }
    assert_eq!(app.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn end_to_end() {
    let app = TestApp::start("retry", false).await;
    let url = app.submit().await;
    let info = app.poll(&url).await;
    assert_eq!(info["status"], "completed");
    assert_eq!(info["completed_chunks"], 3);
    assert_eq!(
        info["category_counts"],
        json!({"PERSON":3,"PHONE":1,"ORG":2})
    );
    let short_id = &info["job_id"].as_str().unwrap()[..8];
    let name = format!("masked-{short_id}.csv");
    assert_eq!(info["output_filename"], name);
    assert_eq!(app.calls.load(Ordering::SeqCst), 4);
    for path in ["preview", "download"] {
        let r = app
            .client
            .get(format!("{url}/{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["content-type"], "text/plain; charset=utf-8");
        if path == "download" {
            assert_eq!(
                r.headers()["content-disposition"],
                format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}")
            );
        }
        assert_eq!(r.text().await.unwrap(), EXPECTED);
    }
}

#[tokio::test]
async fn active_extension_falls_back_to_plain_text() {
    let app = TestApp::start("ok", false).await;
    let form = Form::new().part("file", Part::text("hello").file_name("홍길동.svg"));
    let info = app
        .client
        .post(format!("{}/api/mask", app.base))
        .multipart(form)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let id = info["job_id"].as_str().unwrap();
    let name = format!("masked-{}.txt", &id[..8]);
    assert_eq!(info["output_filename"], name);
    let url = format!("{}/api/jobs/{id}", app.base);
    assert_eq!(app.poll(&url).await["status"], "completed");
    let download = app
        .client
        .get(format!("{url}/download"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        download.headers()["content-disposition"],
        format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}")
    );
}

#[tokio::test]
async fn failures_are_closed() {
    for (mode, calls) in [
        ("500", 3),
        ("bad", 2),
        ("missing", 1),
        ("null", 1),
        ("length", 1),
        ("content_filter", 1),
    ] {
        let app = TestApp::start(mode, false).await;
        let url = app.submit().await;
        let info = app.poll(&url).await;
        assert_eq!(info["status"], "failed");
        assert!(info["error"].is_string());
        assert!(!info.to_string().contains("홍길동"));
        assert_eq!(app.calls.load(Ordering::SeqCst), calls);
        app.assert_no_output(&url).await;
    }
}

#[tokio::test]
async fn token_and_health() {
    let app = TestApp::start("ok", true).await;
    let health = app.health().await;
    assert_eq!(health["auth_enabled"], true);
    assert_eq!(health["default_regions"], json!(["KR"]));
    assert_eq!(
        health["supported_regions"],
        json!([
            "KR", "US", "JP", "CN", "EU", "UK", "SEA", "GCC", "IN", "CA", "AU", "LATAM"
        ])
    );
    assert_eq!(health["llm_reachable"], true);
    assert!(!health.to_string().contains("mock-secret"));
    assert!(!health.to_string().contains("private-token"));
    for token in [None, Some("private-tokex")] {
        assert_eq!(app.upload(INPUT, token).await.status(), 401);
    }
    let response = app.upload(INPUT, Some("private-token")).await;
    assert_eq!(response.status(), 202);
    let info = response.json::<Value>().await.unwrap();
    let url = format!("{}/api/jobs/{}", app.base, info["job_id"].as_str().unwrap());
    for path in ["", "/download", "/preview"] {
        assert_eq!(
            app.client
                .get(format!("{url}{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
    }
    assert_eq!(
        app.client
            .get(url)
            .header("X-Access-Token", "private-token")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
}

#[tokio::test]
async fn omitted_regions_use_configured_defaults() {
    let config = Config {
        default_regions: vec![Region::Us, Region::Uk],
        ..Config::default()
    };
    let app = TestApp::with_config("ok", false, config).await;
    let response = app
        .upload("123-45-6789 AB123456C 900101-1234567", None)
        .await;
    assert_eq!(response.status(), 202);
    let job = response.json::<Value>().await.unwrap();
    let url = format!("{}/api/jobs/{}", app.base, job["job_id"].as_str().unwrap());
    let info = app.poll(&url).await;
    assert_eq!(info["status"], "completed");
    assert_eq!(info["regions"], json!(["US", "UK"]));
    assert_eq!(info["category_counts"], json!({"SSN":1,"NINO":1}));
}

#[tokio::test]
async fn upload_regions() {
    let app = TestApp::start("ok", false).await;
    let file = "900101-1234567 123-45-6789 a@example.com 홍길동";
    let international =
        "123456789018 11010519491231002X DE123456789 AB123456C S1234567D a@example.com 홍길동";
    let global = "900101-1234567 123-45-6789";
    let zones =
        "1234567897 ABCPA1234Z 51 824 753 556 529.982.247-25 130-692-544 a@example.com 홍길동";
    for (form, codes, expected) in [
        (
            Form::new()
                .text("regions", "GCC,IN,AU,LATAM")
                .text("file", zones),
            json!(["GCC", "IN", "AU", "LATAM"]),
            "[SA_ID_1] [IN_PAN_1] [AU_ABN_1] [BR_CPF_1] 130-692-544",
        ),
        (
            Form::new().text("file", zones).text("regions", "SA,ca,gcc"),
            json!(["GCC", "CA"]),
            "[SA_ID_1] ABCPA1234Z 51 824 753 556 529.982.247-25 [CA_SIN_1]",
        ),
        (
            Form::new()
                .text("regions", "EU,UK,SEA")
                .text("file", international),
            json!(["EU", "UK", "SEA"]),
            "123456789018 11010519491231002X [VAT_1] [NINO_1] [NRIC_1]",
        ),
        (
            Form::new()
                .text("file", international)
                .text("regions", "JP,CN"),
            json!(["JP", "CN"]),
            "[MY_NUMBER_1] [CN_ID_1] DE123456789 AB123456C S1234567D",
        ),
        (
            Form::new()
                .text("file", international)
                .text("regions", "GB"),
            json!(["UK"]),
            "123456789018 11010519491231002X DE123456789 [NINO_1] S1234567D",
        ),
        (
            Form::new().text("file", file),
            json!(["KR"]),
            "[RRN_1] 123-45-6789",
        ),
        (
            Form::new().text("file", file).text("regions", "us"),
            json!(["US"]),
            "900101-1234567 [SSN_1]",
        ),
        (
            Form::new().text("regions", "kr, US, KR").text("file", file),
            json!(["KR", "US"]),
            "[RRN_1] [SSN_1]",
        ),
        (
            Form::new().text("regions", "").text("file", file),
            json!([]),
            global,
        ),
        (
            Form::new().text("file", file).text("regions", "  "),
            json!([]),
            global,
        ),
        (
            Form::new().text("file", file).text("regions", "None"),
            json!([]),
            global,
        ),
    ] {
        let response = app
            .client
            .post(format!("{}/api/mask", app.base))
            .multipart(form)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 202);
        let queued = response.json::<Value>().await.unwrap();
        assert_eq!(queued["regions"], codes);
        let url = format!(
            "{}/api/jobs/{}",
            app.base,
            queued["job_id"].as_str().unwrap()
        );
        let info = app.poll(&url).await;
        assert_eq!(info["status"], "completed");
        assert_eq!(info["regions"], codes);
        let preview = app
            .client
            .get(format!("{url}/preview"))
            .send()
            .await
            .unwrap();
        assert_eq!(preview.status(), 200);
        assert_eq!(
            preview.text().await.unwrap(),
            format!("{expected} [EMAIL_1] [PERSON_1]")
        );
    }
}

#[tokio::test]
async fn invalid_upload_fields() {
    let app = TestApp::start("ok", false).await;
    let file = || Form::new().text("file", "hello");
    for (form, status, message) in [
        (
            file().text("regions", "KR,XX"),
            400,
            "Unsupported region code",
        ),
        (
            file().text("regions", "").text("regions", "KR"),
            400,
            "Duplicate field",
        ),
        (file().text("file", "again"), 400, "Duplicate field"),
        (
            file().text("regions", " ".repeat(1025)),
            413,
            "Regions field too large",
        ),
    ] {
        let response = app
            .client
            .post(format!("{}/api/mask", app.base))
            .multipart(form)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(response.text().await.unwrap(), message);
    }
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn limits_queue_and_expiry() {
    let app = TestApp::start("slow", false).await;
    for (data, status) in [
        ("", 400),
        ("a\0b", 400),
        (&"a".repeat(129), 413),
        (&"b".repeat(70000), 413),
    ] {
        assert_eq!(app.upload(data, None).await.status(), status);
    }
    // Leave a file part open while both queue slots are filled by complete uploads.
    let mut stalled =
        std::net::TcpStream::connect(app.base.strip_prefix("http://").unwrap()).unwrap();
    stalled.write_all(b"POST /api/mask HTTP/1.1\r\nHost: localhost\r\nContent-Type: multipart/form-data; boundary=x\r\nContent-Length: 200\r\n\r\n--x\r\nContent-Disposition: form-data; name=\"file\"\r\n\r\npartial").unwrap();
    let first = app.submit().await;
    let second = app.submit().await;
    assert_eq!(app.upload(INPUT, None).await.status(), 429);
    let info = app
        .client
        .get(&second)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(info["status"], "queued");
    assert_eq!(
        app.client
            .get(format!("{first}/preview"))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(app.poll(&first).await["status"], "completed");
    assert_eq!(app.poll(&second).await["status"], "completed");
    sleep(Duration::from_millis(1050)).await;
    assert_eq!(
        app.client
            .get(format!("{second}/download"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);
impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "current_thread")]
async fn log_safety() {
    let buffer = Capture::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let mut ids = Vec::new();
    for mode in ["ok", "bad"] {
        let app = TestApp::start(mode, false).await;
        let url = app.submit().await;
        let info = app.poll(&url).await;
        assert_eq!(
            info["status"],
            if mode == "ok" { "completed" } else { "failed" }
        );
        ids.push(info["job_id"].as_str().unwrap().to_owned());
    }
    let logs = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    for id in ids {
        assert_eq!(
            logs.lines()
                .filter(|line| line.contains("Masking finished") && line.contains(&id))
                .count(),
            1
        );
    }
    for secret in ["홍길동", "010-1234-5678", "서울회사", "mock-secret"] {
        assert!(!logs.contains(secret))
    }
}

#[tokio::test]
async fn health_advertises_formats_and_encodings() {
    let app = TestApp::start("formats", false).await;
    let health = app.health().await;
    assert_eq!(health["ocr_enabled"], false);
    assert_eq!(
        health["supported_formats"],
        json!([
            "txt", "md", "csv", "tsv", "json", "xml", "yaml", "docx", "hwpx", "odt", "xlsx", "ods",
            "pptx", "odp", "eml", "ofd", "pdf"
        ])
    );
    assert_eq!(
        health["supported_encodings"],
        json!([
            "auto",
            "utf-8",
            "cp949",
            "shift_jis",
            "gb18030",
            "windows-1252",
            "windows-1256"
        ])
    );
}

fn document(ext: &str, bytes: Vec<u8>) -> Form {
    Form::new().part(
        "file",
        Part::bytes(bytes).file_name(format!("private.{ext}")),
    )
}

impl TestApp {
    async fn post_document(&self, form: Form) -> Response {
        self.client
            .post(format!("{}/api/mask", self.base))
            .multipart(form)
            .send()
            .await
            .unwrap()
    }

    async fn queue_document(&self, form: Form, input: &str, output: &str) -> (String, Value) {
        let response = self.post_document(form).await;
        assert_eq!(response.status(), 202);
        let info = response.json::<Value>().await.unwrap();
        assert_eq!(info["status"], "queued");
        assert_eq!(info["stage"], "queued");
        assert_eq!(info["input_format"], input);
        assert_eq!(info["output_format"], output);
        let id = info["job_id"].as_str().unwrap();
        (format!("{}/api/jobs/{id}", self.base), info)
    }

    async fn masked_document(&self, form: Form, input: &str, output: &str) -> (Value, String) {
        let (url, queued) = self.queue_document(form, input, output).await;
        let info = self.poll(&url).await;
        assert_eq!(info["status"], "completed", "{info}");
        assert_eq!(info["stage"], "completed");
        assert_eq!(info["input_format"], input);
        assert_eq!(info["output_format"], output);
        assert_eq!(info["completed_chunks"], info["total_chunks"]);
        let id = queued["job_id"].as_str().unwrap();
        let name = format!("masked-{}.{output}", &id[..8]);
        assert_eq!(info["output_filename"], name);
        let response = self
            .client
            .get(format!("{url}/download"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()["content-disposition"],
            format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}")
        );
        (queued, response.text().await.unwrap())
    }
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

#[tokio::test]
async fn office_documents_download_as_masked_markdown() {
    let app = TestApp::start("formats", false).await;
    for (ext, bytes) in [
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
        (
            "odt",
            package(&[
                ("mimetype", "application/vnd.oasis.opendocument.text"),
                (
                    "content.xml",
                    r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0">
                <office:body><office:text><text:h text:outline-level="1">Report 홍길동</text:h>
                <text:p><office:annotation><text:p>CANARY</text:p></office:annotation></text:p>
                <table:table><table:table-row><table:table-cell><text:p>홍길동 010-1234-5678</text:p></table:table-cell></table:table-row></table:table>
                </office:text></office:body></office:document-content>"#,
                ),
                ("meta.xml", "<meta>CANARY</meta>"),
            ]),
        ),
    ] {
        let (_, text) = app.masked_document(document(ext, bytes), ext, "md").await;
        assert!(text.contains("Report"), "{ext}");
        assert_eq!(text.matches("[PERSON_1]").count(), 2, "{ext}");
        assert!(text.contains("[PHONE_1]"), "{ext}");
        for hidden in ["홍", "길동", "010-1234-5678", "CANARY"] {
            assert!(!text.contains(hidden), "{ext}");
        }
    }
}

#[tokio::test]
async fn malformed_package_fails_after_admission_without_exposing_content() {
    let app = TestApp::start("formats", false).await;
    for bytes in [
        b"PK\x03\x04CANARY".to_vec(),
        package(&[("private.xml", "<p>CANARY</p>")]),
    ] {
        let (url, _) = app
            .queue_document(document("docx", bytes), "docx", "md")
            .await;
        let info = app.poll(&url).await;
        assert_eq!(info["status"], "failed");
        assert_eq!(info["stage"], "failed");
        assert!(info["error"].is_string());
        assert!(!info.to_string().contains("CANARY"));
        assert!(!info.to_string().contains("private"));
        app.assert_no_output(&url).await;
    }
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn explicit_encoding_and_unknown_encoding() {
    let app = TestApp::start("formats", false).await;
    let bad = document("txt", b"hello".to_vec()).text("encoding", "unknown");
    assert_eq!(app.post_document(bad).await.status(), 400);
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
    let form = document("txt", b"caf\xe9 a@example.com".to_vec()).text("encoding", "Windows-1252");
    let (queued, text) = app.masked_document(form, "txt", "txt").await;
    assert_eq!(queued["detected_encoding"], "windows-1252");
    assert_eq!(queued["total_chunks"], 1);
    assert_eq!(text, "café [EMAIL_1]");
}

#[tokio::test]
async fn json_batches_leaf_values_and_quotes_masked_numbers() {
    let app = TestApp::start("formats", false).await;
    let data = json!({"card":4111111111111111_u64,"count":42,"names":["홍길동","홍길동"],"note":"\"서울회사\"\n","active":true,"other":null});
    let (_, text) = app
        .masked_document(
            document("json", data.to_string().into_bytes()),
            "json",
            "json",
        )
        .await;
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({
            "card":"[CARD_1]","count":42,"names":["[PERSON_1]","[PERSON_1]"],
            "note":"\"[ORG_1]\"\n","active":true,"other":null
        })
    );
    assert_eq!(app.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn xml_batches_attributes_and_text() {
    let app = TestApp::start("formats", false).await;
    let xml = r#"<root owner="홍길동"><name>홍길동</name><org>서울회사</org></root>"#;
    let (_, text) = app
        .masked_document(document("xml", xml.as_bytes().to_vec()), "xml", "xml")
        .await;
    assert!(text.contains(r#"owner="[PERSON_1]""#));
    assert!(text.contains("<name>[PERSON_1]</name>"));
    assert!(text.contains("<org>[ORG_1]</org>"));
    assert_eq!(app.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn delimited_files_batch_cells_and_preserve_quoted_newlines() {
    for (ext, sep) in [("csv", ','), ("tsv", '\t')] {
        let app = TestApp::start("formats", false).await;
        let data = format!("홍길동{sep}\"서울회사{sep}HQ\nFloor 2\"\n홍길동{sep}a@example.com\n");
        let (_, text) = app
            .masked_document(document(ext, data.into_bytes()), ext, ext)
            .await;
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .delimiter(sep as u8)
            .from_reader(text.as_bytes());
        let rows = reader
            .deserialize::<(String, String)>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                ("[PERSON_1]".to_owned(), format!("[ORG_1]{sep}HQ\nFloor 2")),
                ("[PERSON_1]".to_owned(), "[EMAIL_1]".to_owned())
            ]
        );
        assert_eq!(app.calls.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn default_kr_decodes_cp949_and_checks_encoding_override() {
    let app = TestApp::start("formats", false).await;
    let (bytes, _, errors) = encoding_rs::EUC_KR.encode("한글 홍길동");
    assert!(!errors);
    let form = || document("txt", bytes.to_vec());
    let (queued, text) = app.masked_document(form(), "txt", "txt").await;
    assert_eq!(queued["detected_encoding"], "euc-kr");
    assert_eq!(text, "한글 [PERSON_1]");
    for bad in [
        form().text("regions", "US"),
        form().text("encoding", "utf-8"),
        form().text("encoding", "auto").text("encoding", "cp949"),
    ] {
        assert_eq!(app.post_document(bad).await.status(), 400);
    }
}

#[tokio::test]
async fn zip_structure_without_extension_and_conflicting_hint() {
    let app = TestApp::start("formats", false).await;
    let bytes = package(&[
        ("mimetype", "application/hwp+zip"),
        (
            "Contents/section0.xml",
            "<sec><p><run><t>123-45-6789 DE89370400440532013000</t></run></p></sec>",
        ),
    ]);
    let (url, _) = app
        .queue_document(document("odt", bytes.clone()), "odt", "md")
        .await;
    assert_eq!(app.poll(&url).await["stage"], "failed");
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
    let form = document("txt", bytes).text("regions", "US,EU");
    let info = app.post_document(form).await.json::<Value>().await.unwrap();
    let url = format!("{}/api/jobs/{}", app.base, info["job_id"].as_str().unwrap());
    let done = app.poll(&url).await;
    assert_eq!(done["input_format"], "hwpx");
    assert_eq!(done["stage"], "completed");
    assert_eq!(done["output_format"], "md");
    assert_eq!(
        app.client
            .get(format!("{url}/download"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "[SSN_1] [IBAN_1]"
    );
}

#[tokio::test]
async fn packages_wait_for_worker_and_structured_batches_share_ids() {
    let app = TestApp::start("slow", false).await;
    let data = r#"["홍길동","a@example.com","b@example.com","홍길동","a@example.com"]"#;
    let (url, _) = app
        .queue_document(document("json", data.as_bytes().to_vec()), "json", "json")
        .await;
    timeout(Duration::from_secs(2), async {
        while app.calls.load(Ordering::SeqCst) == 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let (next, _) = app
        .queue_document(document("docx", b"PK\x03\x04bad".to_vec()), "docx", "md")
        .await;
    for (job, stage) in [(&url, "masking"), (&next, "queued")] {
        let info = app
            .client
            .get(job)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(info["stage"], stage);
    }
    let done = app.poll(&url).await;
    assert!(done["total_chunks"].as_u64().unwrap() > 1);
    assert_eq!(done["total_chunks"], done["completed_chunks"]);
    let result = app
        .client
        .get(format!("{url}/download"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(
        result,
        json!([
            "[PERSON_1]",
            "[EMAIL_1]",
            "[EMAIL_2]",
            "[PERSON_1]",
            "[EMAIL_1]"
        ])
    );
    assert_eq!(app.poll(&next).await["stage"], "failed");
}

#[tokio::test]
async fn spreadsheets_and_slides_mask_across_sections_and_regions() {
    let app = TestApp::start("formats", false).await;
    let first = "123-45-6789";
    let second = "123-45-6789 DE89370400440532013000";
    let sheet = |s| {
        format!(
            "<worksheet><sheetData><row><c t='inlineStr'><is><t>{s}</t></is></c></row></sheetData></worksheet>"
        )
    };
    let slide = |s| {
        format!(
            "<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{s}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"
        )
    };
    let odf = |body, open, close| {
        format!(
            "<office:document-content><office:body><office:{body}>{open}<text:p>{first}</text:p>{close}{open}<text:p>{second}</text:p>{close}</office:{body}></office:body></office:document-content>"
        )
    };
    for (ext, label, bytes) in [
        (
            "xlsx",
            "Sheet",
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
        ),
        (
            "ods",
            "Sheet",
            package(&[
                ("mimetype", "application/vnd.oasis.opendocument.spreadsheet"),
                (
                    "content.xml",
                    &odf(
                        "spreadsheet",
                        "<table:table table:name='CANARY'><table:table-row><table:table-cell>",
                        "</table:table-cell></table:table-row></table:table>",
                    ),
                ),
            ]),
        ),
        (
            "pptx",
            "Slide",
            package(&[
                ("[Content_Types].xml", "<Types/>"),
                (
                    "ppt/presentation.xml",
                    "<p:presentation><p:sldIdLst><p:sldId id='256' r:id='a'/><p:sldId id='257' r:id='b'/></p:sldIdLst></p:presentation>",
                ),
                (
                    "ppt/_rels/presentation.xml.rels",
                    "<Relationships><Relationship Id='a' Target='slides/slide1.xml'/><Relationship Id='b' Target='slides/slide2.xml'/></Relationships>",
                ),
                ("ppt/slides/slide1.xml", &slide(first)),
                ("ppt/slides/slide2.xml", &slide(second)),
            ]),
        ),
        (
            "odp",
            "Slide",
            package(&[
                (
                    "mimetype",
                    "application/vnd.oasis.opendocument.presentation",
                ),
                (
                    "content.xml",
                    &odf(
                        "presentation",
                        "<draw:page draw:name='CANARY'><draw:frame><draw:text-box>",
                        "</draw:text-box></draw:frame></draw:page>",
                    ),
                ),
            ]),
        ),
    ] {
        let form = document(ext, bytes).text("regions", "US,EU");
        let (_, text) = app.masked_document(form, ext, "md").await;
        let (one, two) = text.split_once(&format!("# {label} 2")).unwrap();
        assert!(
            one.starts_with(&format!("# {label} 1")) && one.contains("[SSN_1]"),
            "{ext}"
        );
        assert!(two.contains("[SSN_1] [IBAN_1]"), "{ext}");
        for private in [first, "DE89370400440532013000", "CANARY"] {
            assert!(!text.contains(private), "{ext}");
        }
    }
}

#[tokio::test]
async fn email_and_ofd_share_document_wide_masking() {
    let app = TestApp::start("formats", false).await;
    let identifiers = "11010519491231002X 123-45-6789 900101-1234567";
    let email = format!(
        "From: =?UTF-8?B?7ZmN6ri464+Z?= <user@example.com>\r\nReceived: CANARY\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n홍길동 user@example.com {identifiers}"
    );
    let page = format!(
        "<Page><Content><Layer><TextObject><TextCode>홍길동 user@example.com {identifiers}</TextCode></TextObject></Layer></Content></Page>"
    );
    let ofd = package(&[
        (
            "OFD.xml",
            "<OFD><DocBody><DocInfo>CANARY</DocInfo><DocRoot>Doc_0/Document.xml</DocRoot></DocBody></OFD>",
        ),
        (
            "Doc_0/Document.xml",
            "<Document><Pages><Page BaseLoc='Pages/Page_0/Content.xml'/><Page BaseLoc='Pages/Page_1/Content.xml'/></Pages></Document>",
        ),
        ("Doc_0/Pages/Page_0/Content.xml", &page),
        ("Doc_0/Pages/Page_1/Content.xml", &page),
    ]);
    for (ext, bytes, heading) in [
        ("eml", email.into_bytes(), "# Email"),
        ("ofd", ofd, "# Page 1"),
    ] {
        let form = document(ext, bytes).text("regions", "CN,US,KR");
        let (_, text) = app.masked_document(form, ext, "md").await;
        assert!(text.starts_with(heading));
        assert_eq!(text.matches("[PERSON_1]").count(), 2, "{text}");
        assert_eq!(text.matches("[EMAIL_1]").count(), 2, "{text}");
        assert_eq!(
            text.matches("[CN_ID_1] [SSN_1] [RRN_1]").count(),
            if ext == "ofd" { 2 } else { 1 },
            "{text}"
        );
        for raw in [
            "CANARY",
            "홍길동",
            "user@example.com",
            "11010519491231002X",
            "123-45-6789",
            "900101-1234567",
        ] {
            assert!(!text.contains(raw));
        }
    }
}

#[path = "support/pdf.rs"]
mod pdf_fixtures;

#[tokio::test]
async fn pdf_worker_masks_pages_and_invoices_together() {
    use pdf_fixtures::*;
    let app = TestApp::start("formats", false).await;
    for root in [None, Some("Invoice"), Some("CrossIndustryInvoice")] {
        let xml = root.map(invoice_xml);
        let attachments: Vec<_> = xml.iter().map(String::as_bytes).collect();
        let data = pdf(&[Some(VISIBLE); 2], &attachments, false);
        let form = document("pdf", data).text("regions", "EU");
        let (_, text) = app.masked_document(form, "pdf", "md").await;
        let mut expected =
            String::from("# Page 1\n\n[PERSON_1] [IBAN_1]\n\n# Page 2\n\n[PERSON_1] [IBAN_1]\n\n");
        if root.is_some() {
            expected.push_str("# Embedded Invoice Data\n\nName: [PERSON_1]\n\nIBAN: [IBAN_1]\n\n");
        }
        assert_eq!(text, expected);
        assert!(!text.contains("CANARY"));
    }
}

#[tokio::test]
async fn pdf_worker_rejects_scans_and_encryption() {
    use pdf_fixtures::*;
    let app = TestApp::start("formats", false).await;
    for (data, error) in [
        (pdf(&[None], &[], false), "Document requires OCR"),
        (pdf(&[Some(VISIBLE)], &[], true), "Encrypted document"),
    ] {
        let (url, _) = app.queue_document(document("pdf", data), "pdf", "md").await;
        let info = app.poll(&url).await;
        assert_eq!(info["status"], "failed");
        assert_eq!(info["error"], error);
        app.assert_no_output(&url).await;
    }
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
}

async fn ocr_app(url: &str, enabled: bool) -> TestApp {
    TestApp::with_config(
        "formats",
        false,
        Config {
            ocr_enabled: enabled,
            ocr_base_url: url.into(),
            ocr_timeout_secs: 1,
            ..Config::default()
        },
    )
    .await
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

#[tokio::test]
async fn local_ocr_masks_images_and_scanned_pages() {
    use pdf_fixtures::*;
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let bridge = serve(Router::new().route(
        "/ocr",
        post(
            move |headers: HeaderMap, bytes: axum::body::Bytes| async move {
                count.fetch_add(1, Ordering::SeqCst);
                assert!(!headers.contains_key("authorization"));
                let pages = match headers["content-type"].to_str().unwrap() {
                    "image/png" => {
                        assert_eq!(&bytes[..], PNG);
                        1
                    }
                    "image/jpeg" => {
                        assert_eq!(&bytes[..], b"\xff\xd8\xff");
                        1
                    }
                    "image/webp" => {
                        assert_eq!(&bytes[..], b"RIFF1234WEBP");
                        1
                    }
                    "application/pdf" => {
                        lopdf::Document::load_mem(&bytes).unwrap().get_pages().len()
                    }
                    _ => panic!(),
                };
                Json(json!({"pages":vec!["홍길동 (Hong Gil-dong)\r\nHong Gil-dong";pages]}))
            },
        ),
    ))
    .await;
    let app = ocr_app(&bridge, true).await;
    let health = app.health().await;
    assert_eq!(health["ocr_enabled"], true);
    for (ext, format, bytes) in [
        ("png", "png", PNG),
        ("jpg", "jpeg", b"\xff\xd8\xff"),
        ("jpeg", "jpeg", b"\xff\xd8\xff"),
        ("webp", "webp", b"RIFF1234WEBP"),
    ] {
        assert!(
            health["supported_formats"]
                .as_array()
                .unwrap()
                .contains(&json!(ext))
        );
        let (_, text) = app
            .masked_document(document(ext, bytes.to_vec()), format, "md")
            .await;
        assert_eq!(text, "[PERSON_1] ([PERSON_1])\n[PERSON_1]");
    }
    for pages in [&[None][..], &[Some(VISIBLE), None], &[None; 20]] {
        let (_, text) = app
            .masked_document(document("pdf", pdf(pages, &[], false)), "pdf", "md")
            .await;
        assert_eq!(text.matches("[PERSON_1]").count(), 3 * pages.len());
        assert_eq!(
            text.matches("# Page ").count(),
            if pages.len() == 1 { 0 } else { pages.len() }
        );
        assert!(!text.contains("Hong"));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 7);
}

#[tokio::test]
async fn ocr_preflight_blocks_ineligible_uploads() {
    use pdf_fixtures::*;
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let bridge = serve(Router::new().route(
        "/ocr",
        post(move || async move {
            count.fetch_add(1, Ordering::SeqCst);
            StatusCode::BAD_GATEWAY
        }),
    ))
    .await;
    let disabled = ocr_app(&bridge, false).await;
    assert_eq!(
        disabled
            .post_document(document("png", PNG.to_vec()))
            .await
            .status(),
        400
    );
    let app = ocr_app(&bridge, true).await;
    use lopdf::{Document, Stream, dictionary};
    let mut doc = Document::load_mem(&pdf(&[None], &[], false)).unwrap();
    let file = doc.add_object(Stream::new(dictionary! {}, b"hidden".to_vec()));
    let spec = doc.add_object(dictionary! {"Type"=>"Filespec","EF"=>dictionary!{"F"=>file}});
    let id = doc.get_pages()[&1];
    doc.get_dictionary_mut(id)
        .unwrap()
        .set("AF", vec![spec.into()]);
    let mut attached = Vec::new();
    doc.save_to(&mut attached).unwrap();
    for (service, data) in [
        (&app, attached),
        (&disabled, pdf(&[None], &[], false)),
        (&app, pdf(&[None], &[], true)),
        (&app, pdf(&[Some("")], &[], false)),
        (&app, pdf(&[None; 21], &[], false)),
        (&app, pdf(&[None], &[b"<Invoice/>"], false)),
        (&app, pdf(&[None, Some(VISIBLE)], &[b"unknown"], false)),
    ] {
        let (url, _) = service
            .queue_document(document("pdf", data), "pdf", "md")
            .await;
        assert_eq!(service.poll(&url).await["status"], "failed");
    }
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
    assert_eq!(disabled.calls.load(Ordering::SeqCst), 0);
    app.masked_document(
        document("pdf", pdf(&[Some(VISIBLE)], &[], false)),
        "pdf",
        "md",
    )
    .await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn bridge_failures_never_release_partial_text() {
    use pdf_fixtures::*;
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let bridge = serve(Router::new().route(
        "/ocr",
        post(move || async move {
            match count.fetch_add(1, Ordering::SeqCst) {
                0 => (StatusCode::BAD_GATEWAY, "private").into_response(),
                1 => Json(json!({"pages":["private"]})).into_response(),
                2 => Json(json!({"pages":["private"," "]})).into_response(),
                3 => "x".repeat(8 * 1024 * 1024 + 1).into_response(),
                _ => {
                    sleep(Duration::from_secs(2)).await;
                    StatusCode::BAD_GATEWAY.into_response()
                }
            }
        }),
    ))
    .await;
    let app = ocr_app(&bridge, true).await;
    for error in [
        "OCR failed",
        "Incomplete OCR response",
        "Empty OCR page",
        "OCR response too large",
        "OCR timed out",
    ] {
        let (url, _) = app
            .queue_document(document("pdf", pdf(&[None; 2], &[], false)), "pdf", "md")
            .await;
        let info = app.poll(&url).await;
        assert_eq!(info["status"], "failed");
        assert_eq!(info["error"], error);
        app.assert_no_output(&url).await;
    }
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert_eq!(app.calls.load(Ordering::SeqCst), 0);
}
