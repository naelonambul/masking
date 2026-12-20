pub mod config;
pub mod detector;
pub mod format;
mod jobs;
pub mod llm;
mod masking;
mod ocr;
pub mod server;
mod text;

fn model_client(timeout_secs: u64) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
}
