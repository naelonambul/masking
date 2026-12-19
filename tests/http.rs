use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use masking::{config::Config, detector::Region, server::router};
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
    async fn start(mode: &'static str, auth: bool) -> Self {
        Self::with_config(mode, auth, Config::default()).await
    }

    async fn with_config(mode: &'static str, auth: bool, defaults: Config) -> Self {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mock = Router::new()
            .route("/v1/models", get(|| async { Json(json!({"data":[]})) }))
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
                        for (text, category) in [("홍길동", "PERSON"), ("서울회사", "ORG")] {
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
            llm_base_url: format!("{}/v1", serve(mock).await),
            llm_api_key: Some("mock-secret".into()),
            access_token: auth.then(|| "private-token".into()),
            chunk_max_chars: 19,
            max_upload_bytes: 128,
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
        for path in ["preview", "download"] {
            let response = app
                .client
                .get(format!("{url}/{path}"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 409);
            assert!(response.bytes().await.unwrap().is_empty());
        }
    }
}

#[tokio::test]
async fn token_and_health() {
    let app = TestApp::start("ok", true).await;
    let health = app
        .client
        .get(format!("{}/health", app.base))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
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
