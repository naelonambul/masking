use crate::detector::Region;
use std::{env, path::PathBuf};
use thiserror::Error;

#[derive(Clone)]
pub struct Config {
    pub default_regions: Vec<Region>,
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
        Self::from_env_with_regions(None)
    }

    pub fn from_env_with_regions(regions: Option<Vec<Region>>) -> Result<Self, ConfigError> {
        let mut c = Self::default();
        if let Some(regions) = regions {
            c.default_regions = regions;
        } else if let Some(value) = optional("MASKING_REGIONS")? {
            c.default_regions = parse_regions(&value)?;
        }
        if let Some(value) = optional("PDF_WORKER_TIMEOUT_SECS")? {
            c.pdf_worker_timeout_secs = value
                .parse()
                .map_err(|_| ConfigError("PDF_WORKER_TIMEOUT_SECS"))?;
        }
        let key = if env::var_os("MAX_INPUT_BYTES").is_some() {
            "MAX_INPUT_BYTES"
        } else {
            "MAX_UPLOAD_BYTES"
        };
        if let Some(value) = optional(key)? {
            c.max_input_bytes = value.parse().map_err(|_| ConfigError(key))?;
        }
        c.validate()?;
        Ok(c)
    }

    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        if self.max_input_bytes == 0 {
            return Err(ConfigError("MAX_INPUT_BYTES"));
        }
        if self.pdf_worker_timeout_secs == 0 {
            return Err(ConfigError("PDF_WORKER_TIMEOUT_SECS"));
        }
        Ok(())
    }
}
