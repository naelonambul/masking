use crate::detector::Region;
use std::{env, net::SocketAddr, path::PathBuf, str::FromStr};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LlmApiMode {
    #[default]
    Chat,
    Responses,
}

impl FromStr for LlmApiMode {
    type Err = ConfigError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("chat") {
            Ok(Self::Chat)
        } else if value.eq_ignore_ascii_case("responses") {
            Ok(Self::Responses)
        } else {
            Err(ConfigError("LLM_API_MODE"))
        }
    }
}

#[derive(Clone)]
pub struct Config {
    pub default_regions: Vec<Region>,
    pub bind_addr: SocketAddr,
    pub access_token: Option<String>,
    pub llm_base_url: String,
    pub llm_api_mode: LlmApiMode,
    pub allow_remote_llm: bool,
    pub llm_model: String,
    pub llm_api_key: Option<String>,
    pub llm_timeout_secs: u64,
    pub chunk_max_chars: usize,
    pub pdf_worker_bin: Option<PathBuf>,
    pub pdf_worker_timeout_secs: u64,
    pub max_upload_bytes: usize,
    pub job_ttl_secs: u64,
    pub max_concurrent_jobs: usize,
}

#[derive(Debug, Error)]
#[error("Invalid configuration for {0}")]
pub struct ConfigError(pub &'static str);

impl Default for Config {
    fn default() -> Self {
        Self {
            default_regions: vec![Region::Kr],
            bind_addr: ([127, 0, 0, 1], 8080).into(),
            access_token: None,
            llm_base_url: "http://127.0.0.1:11434/v1".into(),
            llm_api_mode: LlmApiMode::default(),
            allow_remote_llm: false,
            llm_model: "qwen2.5:14b".into(),
            llm_api_key: None,
            llm_timeout_secs: 120,
            chunk_max_chars: 3000,
            pdf_worker_bin: None,
            pdf_worker_timeout_secs: 15,
            max_upload_bytes: 10485760,
            job_ttl_secs: 1800,
            max_concurrent_jobs: 2,
        }
    }
}

fn optional(key: &'static str) -> Result<Option<String>, ConfigError> {
    match env::var(key) {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        _ => Err(ConfigError(key)),
    }
}
fn parse_regions(value: &str) -> Result<Vec<Region>, ConfigError> {
    Region::parse_list(value).map_err(|_| ConfigError("MASKING_REGIONS"))
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let mut c = Self::default();
        macro_rules! load {
            ($field:ident,$key:literal) => {
                if let Some(value) = optional($key)? {
                    c.$field = value.parse().map_err(|_| ConfigError($key))?;
                }
            };
        }
        if let Some(value) = optional("MASKING_REGIONS")? {
            c.default_regions = parse_regions(&value)?;
        }
        load!(bind_addr, "MASKING_BIND_ADDR");
        c.access_token = optional("MASKING_ACCESS_TOKEN")?;
        load!(llm_base_url, "LLM_BASE_URL");
        load!(llm_api_mode, "LLM_API_MODE");
        load!(allow_remote_llm, "ALLOW_REMOTE_LLM");
        load!(llm_model, "LLM_MODEL");
        c.llm_api_key = optional("LLM_API_KEY")?;
        load!(llm_timeout_secs, "LLM_TIMEOUT_SECS");
        load!(chunk_max_chars, "CHUNK_MAX_CHARS");
        load!(max_upload_bytes, "MAX_UPLOAD_BYTES");
        load!(job_ttl_secs, "JOB_TTL_SECS");
        load!(max_concurrent_jobs, "MAX_CONCURRENT_JOBS");
        c.validate()?;
        Ok(c)
    }
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        let url =
            reqwest::Url::parse(&self.llm_base_url).map_err(|_| ConfigError("LLM_BASE_URL"))?;
        let local = url.host_str() == Some("localhost")
            || url.host_str().is_some_and(|host| {
                host.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
            });
        if (!local && !self.allow_remote_llm)
            || !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(ConfigError("LLM_BASE_URL"));
        }
        for (invalid, key) in [
            (self.llm_timeout_secs == 0, "LLM_TIMEOUT_SECS"),
            (self.chunk_max_chars == 0, "CHUNK_MAX_CHARS"),
            (self.max_upload_bytes == 0, "MAX_UPLOAD_BYTES"),
            (self.job_ttl_secs == 0, "JOB_TTL_SECS"),
            (
                !(1..=tokio::sync::Semaphore::MAX_PERMITS).contains(&self.max_concurrent_jobs),
                "MAX_CONCURRENT_JOBS",
            ),
            (
                self.access_token
                    .as_ref()
                    .is_some_and(|s| s.trim().is_empty()),
                "MASKING_ACCESS_TOKEN",
            ),
        ] {
            if invalid {
                return Err(ConfigError(key));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llm_api_mode_from_env() {
        if let Ok(expected) = env::var("MASKING_TEST_CHILD") {
            let config = Config::from_env();
            match expected.as_str() {
                "chat" => assert_eq!(config.unwrap().llm_api_mode, LlmApiMode::Chat),
                "responses" => assert_eq!(config.unwrap().llm_api_mode, LlmApiMode::Responses),
                _ => assert!(matches!(config, Err(ConfigError("LLM_API_MODE")))),
            }
            return;
        }
        for value in ["chat", "responses", "ReSpOnSeS", "invalid"] {
            assert!(
                std::process::Command::new(env::current_exe().unwrap())
                    .env_clear()
                    .env("MASKING_TEST_CHILD", value.to_ascii_lowercase())
                    .env("LLM_API_MODE", value)
                    .args(["--exact", "config::tests::llm_api_mode_from_env"])
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }

    #[test]
    fn regions_from_env() {
        // Isolate environment changes from concurrent tests.
        if env::var_os("MASKING_TEST_CHILD").is_some() {
            assert_eq!(
                Config::from_env().unwrap().default_regions,
                [Region::Uk, Region::Sea]
            );
            return;
        }
        assert!(
            std::process::Command::new(env::current_exe().unwrap())
                .env_clear()
                .env("MASKING_TEST_CHILD", "1")
                .env("MASKING_REGIONS", "gb,SEA")
                .args(["--exact", "config::tests::regions_from_env"])
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn masking_regions() {
        assert_eq!(Config::default().default_regions, [Region::Kr]);
        assert_eq!(
            parse_regions(" us, Kr, US, jp, CN, eu, gb, UK, Sea ").unwrap(),
            [
                Region::Us,
                Region::Kr,
                Region::Jp,
                Region::Cn,
                Region::Eu,
                Region::Uk,
                Region::Sea
            ]
        );
        assert!(parse_regions(" None ").unwrap().is_empty());
        for value in ["KR,XX", "none,US", "KR,", ""] {
            assert!(matches!(
                parse_regions(value),
                Err(ConfigError("MASKING_REGIONS"))
            ));
        }
    }

    #[test]
    fn remote_model_requires_opt_in() {
        for host in ["localhost", "127.0.0.1", "127.1.2.3", "[::1]"] {
            let config = Config {
                llm_base_url: format!("http://{host}:8080/v1"),
                ..Config::default()
            };
            assert!(config.validate().is_ok(), "{host}");
        }
        for host in ["localhost.example.org", "192.168.1.1", "[::]", "0.0.0.0"] {
            let mut config = Config {
                llm_base_url: format!("https://{host}/v1"),
                ..Config::default()
            };
            assert!(
                matches!(config.validate(), Err(ConfigError("LLM_BASE_URL"))),
                "{host}"
            );
            config.allow_remote_llm = true;
            assert!(config.validate().is_ok(), "{host}");
        }
    }
}
