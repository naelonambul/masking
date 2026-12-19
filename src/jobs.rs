use crate::{
    config::Config,
    detector::Region,
    llm::OpenAiCompatibleClient,
    masking::{self, Counts},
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

#[derive(Clone, Serialize)]
pub struct Info {
    job_id: Uuid,
    pub regions: Vec<&'static str>,
    status: Status,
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
    ttl: Duration,
    max_retained_bytes: usize,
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
            ttl,
            max_retained_bytes: c.max_upload_bytes.saturating_mul(4).max(16 * 1024 * 1024),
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
        text: String,
        ends: Vec<usize>,
        encoding: &'static str,
        filename: &str,
        regions: Vec<Region>,
    ) -> Info {
        let id = Uuid::new_v4();
        let info = Info {
            job_id: id,
            regions: regions.iter().map(Region::code).collect(),
            status: Status::Queued,
            total_chunks: ends.len(),
            completed_chunks: 0,
            detected_encoding: encoding,
            output_filename: crate::text::filename(filename, id),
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
            jobs.entries().get_mut(&id).unwrap().info.status = Status::Running;
            let result = masking::mask(&text, &ends, &regions, &jobs.model, || {
                jobs.entries().get_mut(&id).unwrap().info.completed_chunks += 1;
            })
            .await;
            drop(text);
            jobs.complete(id, result);
            drop(admission);
        });
        info
    }

    fn complete(&self, id: Uuid, result: Result<(String, Counts), crate::llm::ExtractError>) {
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
                job.finish();
                true
            }
            other => {
                let error = other
                    .err()
                    .map_or_else(|| "Masked output too large".into(), |e| e.to_string());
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
            "한".into(),
            vec![1],
            "utf-8",
            "a.txt",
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
                "a".into(),
                vec![1],
                "utf-8",
                "a",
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
