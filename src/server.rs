use crate::{
    config::Config,
    detector::Region,
    format::{TextEncoding, detect, plain},
    jobs::{Info, Jobs, Upload},
    text,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Clone)]
struct App {
    config: Arc<Config>,
    jobs: Arc<Jobs>,
}

pub fn router(config: Config) -> Result<Router, Box<dyn std::error::Error>> {
    config.validate()?;
    let limit = config.max_upload_bytes.saturating_add(64 * 1024);
    let state = App {
        jobs: Jobs::new(&config)?,
        config: Arc::new(config),
    };
    let api = Router::new()
        .route("/mask", post(upload).layer(DefaultBodyLimit::max(limit)))
        .route("/jobs/{id}", get(status))
        .route("/jobs/{id}/preview", get(preview))
        .route("/jobs/{id}/download", get(download))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn_with_state(state.clone(), authorize));
    Ok(Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../static/index.html")) }),
        )
        .route("/health", get(health))
        .nest("/api", api)
        .with_state(state))
}

async fn authorize(State(app): State<App>, req: Request, next: Next) -> Response {
    if let Some(token) = &app.config.access_token {
        let headers = req.headers();
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "));
        let custom = headers.get("X-Access-Token").map(|v| v.as_bytes());
        if ![bearer, custom]
            .into_iter()
            .flatten()
            .any(|value| bool::from(token.as_bytes().ct_eq(value)))
        {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    let mut response = next.run(req).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

async fn health(State(app): State<App>) -> Json<Value> {
    let c = &app.config;
    let mut formats = vec![
        "txt", "md", "csv", "tsv", "json", "xml", "yaml", "docx", "hwpx", "odt", "xlsx", "ods",
        "pptx", "odp", "eml", "ofd", "pdf",
    ];
    if c.ocr_enabled {
        formats.extend(["png", "jpg", "jpeg", "webp"]);
    }
    Json(json!({
        "status":"ok",
        "ocr_enabled":c.ocr_enabled,
        "supported_formats":formats,
        "supported_encodings":["auto","utf-8","cp949","shift_jis","gb18030","windows-1252","windows-1256"],
        "llm_base_url":c.llm_base_url,
        "llm_model":c.llm_model,
        "auth_enabled":c.access_token.is_some(),
        "llm_reachable":app.jobs.model.reachable().await,
        "default_regions":c.default_regions.iter().map(Region::code).collect::<Vec<_>>(),
        "supported_regions":Region::ALL.iter().map(Region::code).collect::<Vec<_>>(),
    }))
}

type ApiError = (StatusCode, &'static str);
fn multipart_error(err: axum::extract::multipart::MultipartError) -> ApiError {
    (err.status(), "Invalid multipart upload or file too large")
}
async fn upload(
    State(app): State<App>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Info>), ApiError> {
    let limit = app.config.max_upload_bytes;
    let mut file = None;
    let mut regions = None;
    let mut encoding = None;
    while let Some(mut field) = multipart.next_field().await.map_err(multipart_error)? {
        let (field_limit, message) = match field.name() {
            Some("file") if file.is_none() => (limit, "File too large"),
            Some("regions") if regions.is_none() => (1024, "Regions field too large"),
            Some("encoding") if encoding.is_none() => (1024, "Encoding field too large"),
            Some("file" | "regions" | "encoding") => {
                return Err((StatusCode::BAD_REQUEST, "Duplicate field"));
            }
            _ => continue,
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
            if chunk.len() > field_limit - bytes.len() {
                return Err((StatusCode::PAYLOAD_TOO_LARGE, message));
            }
            bytes.extend_from_slice(&chunk);
        }
        if field.name() == Some("encoding") {
            let bad = (StatusCode::BAD_REQUEST, "Unsupported encoding");
            let value = std::str::from_utf8(&bytes).map_err(|_| bad)?;
            encoding = Some(TextEncoding::parse(value).map_err(|_| bad)?);
        } else if field.name() == Some("regions") {
            let value = std::str::from_utf8(&bytes)
                .map_err(|_| (StatusCode::BAD_REQUEST, "Unsupported region code"))?
                .trim();
            regions = Some(if value.is_empty() {
                Vec::new()
            } else {
                Region::parse_list(value).map_err(|err| (StatusCode::BAD_REQUEST, err))?
            });
        } else {
            file = Some((bytes, field.file_name().unwrap_or_default().to_owned()));
        }
    }
    let (bytes, filename) = file.ok_or((StatusCode::BAD_REQUEST, "Missing file"))?;
    let regions = regions.unwrap_or_else(|| app.config.default_regions.clone());
    let upload = match detect::classify(&bytes, &filename)
        .map_err(|_| (StatusCode::BAD_REQUEST, "Unsupported or mismatched format"))?
    {
        detect::Input::Text(format) => {
            let (text, encoding) =
                plain::decode(&bytes, encoding.flatten(), &regions).map_err(|e| match e {
                    crate::format::FormatError::AmbiguousEncoding => (
                        StatusCode::BAD_REQUEST,
                        "Ambiguous encoding, specify encoding",
                    ),
                    _ => (StatusCode::BAD_REQUEST, "Invalid or empty text"),
                })?;
            let ends = match format {
                crate::format::DocumentFormat::Xml | crate::format::DocumentFormat::Json => {
                    Vec::new()
                }
                _ => text::chunk_ends(&text, app.config.chunk_max_chars),
            };
            Upload::Text {
                format,
                text,
                ends,
                encoding,
            }
        }
        detect::Input::Image(format) => {
            if !app.config.ocr_enabled {
                return Err((StatusCode::BAD_REQUEST, "OCR disabled"));
            }
            Upload::Package {
                bytes,
                hint: Some(format),
            }
        }
        detect::Input::Package(hint) => Upload::Package { bytes, hint },
    };
    let admission = app
        .jobs
        .reserve()
        .ok_or((StatusCode::TOO_MANY_REQUESTS, "Job queue full"))?;
    let info = app.jobs.enqueue(admission, upload, regions);
    Ok((StatusCode::ACCEPTED, Json(info)))
}

fn lookup(app: &App, id: &str) -> Result<(Info, Option<axum::body::Bytes>), StatusCode> {
    Uuid::parse_str(id)
        .ok()
        .and_then(|id| app.jobs.get(id))
        .ok_or(StatusCode::NOT_FOUND)
}
async fn status(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Info>, StatusCode> {
    Ok(Json(lookup(&app, &id)?.0))
}
async fn preview(State(app): State<App>, Path(id): Path<String>) -> Result<Response, StatusCode> {
    result(&app, &id, false)
}
async fn download(State(app): State<App>, Path(id): Path<String>) -> Result<Response, StatusCode> {
    result(&app, &id, true)
}
fn result(app: &App, id: &str, attachment: bool) -> Result<Response, StatusCode> {
    let (info, bytes) = lookup(app, id)?;
    let mut response = (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes.ok_or(StatusCode::CONFLICT)?,
    )
        .into_response();
    if attachment {
        let name = info.output_filename;
        let value = format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}");
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value.parse().unwrap());
    }
    Ok(response)
}
