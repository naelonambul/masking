use crate::detector::Region;
use std::{collections::HashMap, env, path::PathBuf, str::FromStr};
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
    pub llm_base_url: String,
    pub llm_api_mode: LlmApiMode,
    pub allow_remote_llm: bool,
    pub allow_container_net: bool,
    pub llm_model: String,
    pub llm_api_key: Option<String>,
    pub llm_timeout_secs: u64,
    pub ocr_enabled: bool,
    pub ocr_base_url: String,
    pub ocr_timeout_secs: u64,
    pub chunk_max_chars: usize,
    pub pdf_worker_bin: Option<PathBuf>,
    pub pdf_worker_timeout_secs: u64,
    pub max_input_bytes: usize,
}

#[derive(Debug, Error)]
#[error("Invalid configuration for {0}")]
pub struct ConfigError(pub &'static str);

impl Default for Config {
    fn default() -> Self {
        Self {
            default_regions: vec![Region::Kr],
            llm_base_url: "http://127.0.0.1:11434/v1".into(),
            llm_api_mode: LlmApiMode::default(),
            allow_remote_llm: false,
            allow_container_net: false,
            llm_model: "qwen2.5:14b".into(),
            llm_api_key: None,
            llm_timeout_secs: 120,
            ocr_enabled: false,
            ocr_base_url: "http://127.0.0.1:8083".into(),
            ocr_timeout_secs: 600,
            chunk_max_chars: 3000,
            pdf_worker_bin: None,
            pdf_worker_timeout_secs: 15,
            max_input_bytes: 10485760,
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
        Self::from_env_with(true, &HashMap::new())
    }

    pub fn from_env_with(
        mask: bool,
        overrides: &HashMap<&str, String>,
    ) -> Result<Self, ConfigError> {
        let mut c = Self::default();
        let setting = |key: &'static str| match overrides.get(key) {
            Some(value) => Ok(Some(value.clone())),
            None => optional(key),
        };
        macro_rules! load {
            ($field:ident,$key:literal) => {
                if let Some(value) = setting($key)? {
                    c.$field = value.parse().map_err(|_| ConfigError($key))?;
                }
            };
        }
        if let Some(value) = setting("MASKING_REGIONS")? {
            c.default_regions = parse_regions(&value)?;
        }
        if mask {
            load!(llm_base_url, "LLM_BASE_URL");
            load!(llm_api_mode, "LLM_API_MODE");
            load!(allow_remote_llm, "ALLOW_REMOTE_LLM");
            load!(llm_model, "LLM_MODEL");
            c.llm_api_key = match optional("LLM_API_KEY")? {
                Some(value) => Some(value),
                None => optional("LLM_API_KEY_FILE")?
                    .map(|file| {
                        std::fs::read_to_string(file).map_err(|_| ConfigError("LLM_API_KEY_FILE"))
                    })
                    .transpose()?,
            };
            if let Some(key) = &mut c.llm_api_key {
                key.truncate(key.trim_end_matches(['\r', '\n']).len());
                if key.trim().is_empty() || key.contains(['\r', '\n']) {
                    return Err(ConfigError("LLM_API_KEY"));
                }
            }
            load!(llm_timeout_secs, "LLM_TIMEOUT_SECS");
        }
        load!(allow_container_net, "ALLOW_CONTAINER_NET");
        load!(ocr_enabled, "OCR_ENABLED");
        load!(ocr_base_url, "OCR_BASE_URL");
        load!(ocr_timeout_secs, "OCR_TIMEOUT_SECS");
        load!(chunk_max_chars, "CHUNK_MAX_CHARS");
        load!(pdf_worker_timeout_secs, "PDF_WORKER_TIMEOUT_SECS");
        if env::var_os("MAX_INPUT_BYTES").is_some() {
            load!(max_input_bytes, "MAX_INPUT_BYTES");
        } else {
            load!(max_input_bytes, "MAX_UPLOAD_BYTES");
        }
        c.validate()?;
        Ok(c)
    }
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        static SERVICE_NAME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"^[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?$").unwrap()
        });
        let validate_url = |base: &str, key: &'static str, allow_remote: bool| {
            let url = reqwest::Url::parse(base).map_err(|_| ConfigError(key))?;
            // HTTP(S) URLs normalize DNS names to lowercase.
            let local = url.host_str().is_some_and(|host| {
                host == "localhost"
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
                    || (self.allow_container_net
                        && (host == "host.docker.internal" || SERVICE_NAME.is_match(host)))
            });
            if (!local && !allow_remote)
                || !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(ConfigError(key));
            }
            Ok(())
        };
        validate_url(
            &self.llm_base_url,
            "LLM_BASE_URL",
            self.allow_remote_llm && !self.ocr_enabled,
        )?;
        if self.ocr_enabled {
            validate_url(&self.ocr_base_url, "OCR_BASE_URL", false)?;
            if self.ocr_timeout_secs == 0 {
                return Err(ConfigError("OCR_TIMEOUT_SECS"));
            }
        }
        for (invalid, key) in [
            (self.llm_timeout_secs == 0, "LLM_TIMEOUT_SECS"),
            (self.chunk_max_chars == 0, "CHUNK_MAX_CHARS"),
            (self.max_input_bytes == 0, "MAX_INPUT_BYTES"),
            (self.pdf_worker_timeout_secs == 0, "PDF_WORKER_TIMEOUT_SECS"),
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

    // Isolate environment changes from concurrent tests.
    fn check_env(test: &str, key: &str, value: &str) {
        assert!(
            std::process::Command::new(env::current_exe().unwrap())
                .env_clear()
                .env("MASKING_TEST_CHILD", value.to_ascii_lowercase())
                .env(key, value)
                .arg("--exact")
                .arg(format!("config::tests::{test}"))
                .status()
                .unwrap()
                .success()
        );
    }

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
            check_env("llm_api_mode_from_env", "LLM_API_MODE", value);
        }
    }

    #[test]
    fn regions_from_env() {
        if env::var_os("MASKING_TEST_CHILD").is_some() {
            assert_eq!(
                Config::from_env().unwrap().default_regions,
                [Region::Uk, Region::Sea]
            );
            return;
        }
        check_env("regions_from_env", "MASKING_REGIONS", "gb,SEA");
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
    fn container_hosts_require_opt_in() {
        for host in [
            "a",
            "ocr-bridge",
            "LLAMA-LLM",
            "ollama",
            "host.docker.internal",
        ] {
            let mut c = Config {
                llm_base_url: format!("http://{host}:11434/v1"),
                ..Config::default()
            };
            assert!(matches!(c.validate(), Err(ConfigError("LLM_BASE_URL"))));
            c.allow_container_net = true;
            assert!(c.validate().is_ok(), "{host}");
            c.ocr_enabled = true;
            c.ocr_base_url = format!("http://{host}:8083");
            assert!(c.validate().is_ok(), "{host}");
            c.llm_base_url = Config::default().llm_base_url;
            c.allow_container_net = false;
            assert!(matches!(c.validate(), Err(ConfigError("OCR_BASE_URL"))));
        }
    }

    #[test]
    fn container_net_rejects_external_hosts_and_invalid_labels() {
        for host in [
            "example.com",
            "api.openai.com",
            "192.168.1.10",
            "8.8.8.8",
            "[2001:db8::1]",
            "1bridge",
            "ocr-",
            "ocr_bridge",
            &"a".repeat(64),
        ] {
            let mut c = Config {
                allow_container_net: true,
                llm_base_url: format!("http://{host}/v1"),
                ..Config::default()
            };
            assert!(
                matches!(c.validate(), Err(ConfigError("LLM_BASE_URL"))),
                "{host}"
            );
            c.allow_remote_llm = true;
            c.ocr_enabled = true;
            assert!(
                matches!(c.validate(), Err(ConfigError("LLM_BASE_URL"))),
                "{host}"
            );
            c.llm_base_url = Config::default().llm_base_url;
            c.ocr_base_url = format!("http://{host}");
            assert!(
                matches!(c.validate(), Err(ConfigError("OCR_BASE_URL"))),
                "{host}"
            );
        }
    }

    #[test]
    fn ocr_requires_local_services() {
        let mut c = Config {
            ocr_enabled: true,
            allow_remote_llm: true,
            ..Config::default()
        };
        assert!(c.validate().is_ok());
        c.ocr_timeout_secs = 0;
        assert!(matches!(c.validate(), Err(ConfigError("OCR_TIMEOUT_SECS"))));
        c.ocr_timeout_secs = 1;
        c.ocr_base_url = "http://localhost.example.org".into();
        assert!(matches!(c.validate(), Err(ConfigError("OCR_BASE_URL"))));
        c.ocr_base_url = "http://[::1]:8083".into();
        c.llm_base_url = "http://192.168.0.1".into();
        assert!(matches!(c.validate(), Err(ConfigError("LLM_BASE_URL"))));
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
