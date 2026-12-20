use crate::{
    config::Config,
    detector::Region,
    format::{DocumentFormat, MAX_OCR_PAGES, OutputFormat, detect, pdf, structured},
    llm::OpenAiCompatibleClient,
    masking::{self, Counts},
    ocr::OcrClient,
};
use axum::body::Bytes;
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::Semaphore, time::Instant};
use uuid::Uuid;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Queued,
    Extracting,
    Ocr,
    Masking,
    Completed,
    Failed,
}

pub enum Upload {
    Text {
        format: DocumentFormat,
        text: String,
        ends: Vec<usize>,
        encoding: &'static str,
    },
    Package {
        hint: Option<DocumentFormat>,
        bytes: Vec<u8>,
    },
}

#[derive(Clone, Serialize)]
pub struct Info {
    job_id: Uuid,
    pub regions: Vec<&'static str>,
    status: Status,
    stage: Stage,
    input_format: Option<DocumentFormat>,
    output_format: OutputFormat,
    total_chunks: usize,
    completed_chunks: usize,
    detected_encoding: &'static str,
    pub output_filename: String,
    category_counts: Counts,
    error: Option<String>,
    created_at_unix: u64,
    completed_at_unix: Option<u64>,
}

struct Job {
    info: Info,
    output: Option<Bytes>,
    finished: Option<Instant>,
}
pub struct Jobs {
    entries: Mutex<HashMap<Uuid, Job>>,
    workers: Semaphore,
    admission: Arc<Semaphore>,
    pdf_worker_bin: Option<std::path::PathBuf>,
    pdf_worker_timeout: Duration,
    ttl: Duration,
    chunk_max_chars: usize,
    max_retained_bytes: usize,
    ocr: Option<OcrClient>,
    pub model: OpenAiCompatibleClient,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

struct WorkerGuard {
    jobs: Arc<Jobs>,
    id: Uuid,
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        let mut entries = self.jobs.entries();
        if let Some(job) = entries.get_mut(&self.id)
            && job.finished.is_none()
        {
            job.fail("Masking worker stopped".into());
        }
    }
}

impl Job {
    fn fail(&mut self, error: String) {
        self.output = None;
        self.info.error = Some(error);
        self.info.status = Status::Failed;
        self.info.stage = Stage::Failed;
        self.finish();
    }

    fn finish(&mut self) {
        self.finished = Some(Instant::now());
        self.info.completed_at_unix = Some(now());
    }
}

impl Jobs {
    // A worker panic must not prevent the guard, status handlers or TTL cleanup from accessing jobs.
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Job>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn new(c: &Config) -> Result<Arc<Self>, reqwest::Error> {
        let ttl = Duration::from_secs(c.job_ttl_secs);
        let jobs = Arc::new(Self {
            entries: Mutex::default(),
            workers: Semaphore::new(c.max_concurrent_jobs),
            admission: Arc::new(Semaphore::new(
                (2 * c.max_concurrent_jobs).min(Semaphore::MAX_PERMITS),
            )),
            pdf_worker_bin: c.pdf_worker_bin.clone(),
            pdf_worker_timeout: Duration::from_secs(c.pdf_worker_timeout_secs),
            ttl,
            chunk_max_chars: c.chunk_max_chars,
            max_retained_bytes: c.max_upload_bytes.saturating_mul(4).max(16 * 1024 * 1024),
            ocr: c.ocr_enabled.then(|| OcrClient::new(c)).transpose()?,
            model: OpenAiCompatibleClient::new(c)?,
        });
        let weak = Arc::downgrade(&jobs);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(ttl.min(Duration::from_secs(30))).await;
                let Some(jobs) = weak.upgrade() else { break };
                jobs.entries()
                    .retain(|_, j| j.finished.is_none_or(|t| t.elapsed() < ttl));
            }
        });
        Ok(jobs)
    }

    pub fn get(&self, id: Uuid) -> Option<(Info, Option<Bytes>)> {
        let entries = self.entries();
        let job = entries.get(&id)?;
        if job.finished.is_some_and(|t| t.elapsed() >= self.ttl) {
            return None;
        }
        Some((job.info.clone(), job.output.clone()))
    }

    pub fn reserve(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        self.admission.clone().try_acquire_owned().ok()
    }
    pub fn enqueue(
        self: &Arc<Self>,
        admission: tokio::sync::OwnedSemaphorePermit,
        upload: Upload,
        regions: Vec<Region>,
    ) -> Info {
        let id = Uuid::new_v4();
        let (input_format, total_chunks, encoding) = match &upload {
            Upload::Text {
                format,
                ends,
                encoding,
                ..
            } => (Some(*format), ends.len(), *encoding),
            Upload::Package { hint, .. } => (*hint, 0, "utf-8"),
        };
        let output_format = input_format.map_or(OutputFormat::Markdown, DocumentFormat::output);
        let info = Info {
            input_format,
            output_format,
            stage: Stage::Queued,
            job_id: id,
            regions: regions.iter().map(Region::code).collect(),
            status: Status::Queued,
            total_chunks,
            completed_chunks: 0,
            detected_encoding: encoding,
            output_filename: output_format.filename(id),
            category_counts: Counts::new(),
            error: None,
            created_at_unix: now(),
            completed_at_unix: None,
        };
        self.entries().insert(
            id,
            Job {
                info: info.clone(),
                output: None,
                finished: None,
            },
        );
        // Capture the guard before spawning so even cancellation before the first poll is covered.
        let guard = WorkerGuard {
            jobs: self.clone(),
            id,
        };
        tokio::spawn(async move {
            let jobs = &guard.jobs;
            let _permit = jobs.workers.acquire().await.unwrap();
            let result = jobs.run(id, upload, &regions).await;
            jobs.complete(id, result);
            drop(admission);
        });
        info
    }

    async fn run(
        &self,
        id: Uuid,
        upload: Upload,
        regions: &[Region],
    ) -> Result<(String, Counts), String> {
        use DocumentFormat::*;
        {
            let mut entries = self.entries();
            let info = &mut entries.get_mut(&id).unwrap().info;
            info.status = Status::Running;
            info.stage = match upload {
                Upload::Package { .. } => Stage::Extracting,
                _ => Stage::Masking,
            };
        }
        let (format, text, ends) = match upload {
            Upload::Text {
                format, text, ends, ..
            } => (format, text, ends),
            Upload::Package {
                hint: Some(format @ (Pdf | Png | Jpeg | Webp)),
                bytes,
            } => {
                use crate::format::FormatError::OcrRequired;
                let result = if format == Pdf {
                    let bin = match &self.pdf_worker_bin {
                        Some(path) => path.clone(),
                        None => {
                            std::env::current_exe().map_err(|_| "Document extraction stopped")?
                        }
                    };
                    pdf::extract_via_worker(&bytes, &bin, self.pdf_worker_timeout).await
                } else {
                    Err(OcrRequired(1))
                };
                let text = match (result, &self.ocr) {
                    (Ok(text), _) => text,
                    (Err(OcrRequired(pages @ 1..=MAX_OCR_PAGES)), Some(ocr)) => {
                        self.entries().get_mut(&id).unwrap().info.stage = Stage::Ocr;
                        ocr.extract(format, bytes, pages).await?
                    }
                    (Err(err), _) => return Err(err.to_string()),
                };
                let ends = crate::text::chunk_ends(&text, self.chunk_max_chars);
                (format, text, ends)
            }
            Upload::Package { hint, bytes } => {
                let max = self.chunk_max_chars;
                tokio::task::spawn_blocking(move || {
                    let (format, text) = detect::extract(&bytes, hint)?;
                    let ends = crate::text::chunk_ends(&text, max);
                    Ok::<_, crate::format::FormatError>((format, text, ends))
                })
                .await
                .map_err(|_| "Document extraction stopped")?
                .map_err(|err| err.to_string())?
            }
        };
        let progress = |done, total| {
            let mut entries = self.entries();
            let info = &mut entries.get_mut(&id).unwrap().info;
            info.input_format = Some(format);
            info.stage = Stage::Masking;
            info.total_chunks = total;
            info.completed_chunks = done;
        };
        if matches!(format, Json | Xml | Csv | Tsv) {
            return structured::mask(
                format,
                text,
                self.chunk_max_chars,
                regions,
                &self.model,
                progress,
            )
            .await;
        }
        progress(0, ends.len());
        let mut done = 0;
        masking::mask(&text, &ends, regions, &self.model, || {
            done += 1;
            progress(done, ends.len());
        })
        .await
        .map_err(|e| e.to_string())
    }

    fn complete(&self, id: Uuid, result: Result<(String, Counts), String>) {
        let mut entries = self.entries();
        let success = match result {
            Ok((output, counts)) if output.len() <= self.max_retained_bytes => {
                let available = self.max_retained_bytes - output.len();
                let mut retained: usize = entries
                    .values()
                    .filter_map(|j| j.output.as_ref())
                    .map(Bytes::len)
                    .sum();
                if retained > available {
                    let mut completed: Vec<_> = entries
                        .iter()
                        .filter_map(|(&key, j)| Some((j.finished?, key, j.output.as_ref()?.len())))
                        .collect();
                    completed.sort_unstable();
                    for (_, key, len) in completed {
                        entries.remove(&key);
                        retained -= len;
                        if retained <= available {
                            break;
                        }
                    }
                }
                let job = entries.get_mut(&id).unwrap();
                job.output = Some(Bytes::from(output.into_bytes().into_boxed_slice()));
                job.info.category_counts = counts;
                job.info.status = Status::Completed;
                job.info.stage = Stage::Completed;
                job.finish();
                true
            }
            other => {
                let error = other
                    .err()
                    .unwrap_or_else(|| "Masked output too large".into());
                entries.get_mut(&id).unwrap().fail(error);
                false
            }
        };
        drop(entries);
        tracing::info!(job_id=%id,success,"Masking finished");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn worker_panic_marks_job_failed_and_releases_permits() {
        let config = Config::default();
        let jobs = Jobs::new(&config).unwrap();
        // An invalid byte boundary panics during chunk slicing, before any model request.
        let info = jobs.enqueue(
            jobs.reserve().unwrap(),
            Upload::Text {
                format: DocumentFormat::PlainText,
                text: "한".into(),
                ends: vec![1],
                encoding: "utf-8",
            },
            vec![],
        );
        tokio::time::timeout(Duration::from_secs(2), async {
            while jobs.entries()[&info.job_id].finished.is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let (info, output) = jobs.get(info.job_id).unwrap();
        assert!(matches!(info.status, Status::Failed));
        assert!(info.completed_at_unix.is_some());
        assert!(output.is_none());
        assert_eq!(jobs.workers.available_permits(), config.max_concurrent_jobs);
        assert_eq!(
            jobs.admission.available_permits(),
            2 * config.max_concurrent_jobs
        );
    }

    #[tokio::test]
    async fn failed_worker_does_not_disable_store_access() {
        let jobs = Jobs::new(&Config::default()).unwrap();
        let worker = jobs.clone();
        let panic = tokio::spawn(async move {
            let _entries = worker.entries();
            panic!("worker stopped while holding store lock");
        })
        .await
        .unwrap_err();
        assert!(panic.is_panic());
        assert!(jobs.get(Uuid::nil()).is_none());
    }

    #[tokio::test]
    async fn retention_evicts_oldest_completed_output_first() {
        let config = Config {
            max_upload_bytes: 1024,
            ..Config::default()
        };
        let jobs = Jobs::new(&config).unwrap();
        assert_eq!(jobs.max_retained_bytes, 16 * 1024 * 1024);
        // Keep workers queued while supplying controlled completion results.
        let _workers = jobs.workers.acquire_many(2).await.unwrap();
        let submit = || {
            jobs.enqueue(
                jobs.reserve().unwrap(),
                Upload::Text {
                    format: DocumentFormat::PlainText,
                    text: "a".into(),
                    ends: vec![1],
                    encoding: "utf-8",
                },
                vec![],
            )
            .job_id
        };
        let first = submit();
        let second = submit();
        let third = submit();
        jobs.complete(first, Ok(("abc".into(), Counts::new())));
        jobs.complete(second, Ok(("def".into(), Counts::new())));
        assert!(jobs.get(first).is_some());
        jobs.complete(
            third,
            Ok(("x".repeat(jobs.max_retained_bytes - 3), Counts::new())),
        );
        assert!(jobs.get(first).is_none());
        assert_eq!(jobs.get(second).unwrap().1.unwrap(), "def");
        assert_eq!(
            jobs.get(third).unwrap().1.unwrap().len(),
            jobs.max_retained_bytes - 3
        );
    }
}
