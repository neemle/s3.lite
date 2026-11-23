//! PORT OF go-src/internal/config/compress/compress.go (171 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::config::compress::compress;
use crate::internal::config::compress::legacy::{
    ENV_COMPRESS, ENV_COMPRESS_ALLOW_ENCRYPTION_LEGACY, ENV_COMPRESS_ENABLE_LEGACY,
    ENV_COMPRESS_EXTENSIONS_LEGACY, ENV_COMPRESS_MIME_TYPES_LEGACY1,
    ENV_COMPRESS_MIME_TYPES_LEGACY2,
};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use crate::internal::config;
use crate::pkg::env;

// Config represents the compression settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "allow_encryption")]
    pub allow_encrypted: bool,
    #[serde(rename = "extensions")]
    pub extensions: Vec<String>,
    #[serde(rename = "mime-types")]
    pub mime_types: Vec<String>,
}

// Compression environment variables
pub(crate) const EXTENSIONS: &str = "extensions";
pub(crate) const ALLOW_ENCRYPTED: &str = "allow_encryption";
pub(crate) const MIME_TYPES: &str = "mime_types";

pub(crate) const ENV_COMPRESS_STATE: &str = "S3LITE_COMPRESSION_ENABLE";
pub(crate) const ENV_COMPRESS_ALLOW_ENCRYPTION: &str = "S3LITE_COMPRESSION_ALLOW_ENCRYPTION";
pub(crate) const ENV_COMPRESS_EXTENSIONS: &str = "S3LITE_COMPRESSION_EXTENSIONS";
pub(crate) const ENV_COMPRESS_MIME_TYPES: &str = "S3LITE_COMPRESSION_MIME_TYPES";

// Include-list for compression.
pub const DEFAULT_EXTENSIONS: &str = ".txt,.log,.csv,.json,.tar,.xml,.bin";
pub const DEFAULT_MIME_TYPES: &str = "text/*,application/json,application/xml,binary/octet-stream";

// DefaultKVS - default KV config for compression settings
pub static DEFAULT_KVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: config::ENABLE.to_string(),
            value: config::ENABLE_OFF.to_string(),
            ..Default::default()
        },
        config::KV {
            key: ALLOW_ENCRYPTED.to_string(),
            value: config::ENABLE_OFF.to_string(),
            ..Default::default()
        },
        config::KV {
            key: EXTENSIONS.to_string(),
            value: DEFAULT_EXTENSIONS.to_string(),
            ..Default::default()
        },
        config::KV {
            key: MIME_TYPES.to_string(),
            value: DEFAULT_MIME_TYPES.to_string(),
            ..Default::default()
        },
    ])
});

// Parses the given compression exclude list `extensions` or `content-types`.
pub fn parse_compress_includes(include: &str) -> Result<Vec<String>> {
    let includes: Vec<String> = include.split(config::VALUE_SEPARATOR).map(std::string::ToString::to_string).collect();
    for extension in &includes {
        if extension.len() == 0 {
            return Err(config::err_invalid_compression_includes_value(None).msg("extension/mime-type cannot be empty").into());
        }
        if extension == "/" {
            return Err(config::err_invalid_compression_includes_value(None).msg("extension/mime-type cannot be '/'").into());
        }
    }
    Ok(includes)
}

// LookupConfig - lookup compression config.
pub fn lookup_config(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::check_valid_keys(config::COMPRESSION_SUB_SYS, &kvs, &DEFAULT_KVS, &[])?;

    match config::parse_bool(&compress_state(&kvs)) {
        Ok(enabled) => cfg.enabled = enabled,
        Err(error) => {
            // Parsing failures happen due to empty KVS, ignore it.
            if kvs.empty() {
                return Ok(cfg);
            }
            return Err(error.into());
        }
    }
    if !cfg.enabled {
        return Ok(cfg);
    }

    cfg.allow_encrypted = config::parse_bool(&allow_encrypted(&kvs))?;

    apply_include_lists(&mut cfg, &kvs)?;

    Ok(cfg)
}

/// The extension and MIME type include lists, from the env vars (current and legacy names) or the KVS.
fn apply_include_lists(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    let extensions = [
        (env::get_value(ENV_COMPRESS_EXTENSIONS, &kvs.get_value(EXTENSIONS)), "S3LITE_COMPRESSION_EXTENSIONS"),
        (env::get_value(ENV_COMPRESS_EXTENSIONS_LEGACY, ""), "S3LITE_COMPRESS_EXTENSIONS"),
    ];
    let mime_types = [
        (env::get_value(ENV_COMPRESS_MIME_TYPES, &kvs.get_value(MIME_TYPES)), "S3LITE_COMPRESSION_MIME_TYPES"),
        (env::get_value(ENV_COMPRESS_MIME_TYPES_LEGACY1, ""), "S3LITE_COMPRESS_MIMETYPES"),
        (env::get_value(ENV_COMPRESS_MIME_TYPES_LEGACY2, ""), "S3LITE_COMPRESS_MIME_TYPES"),
    ];
    if let Some(last) = last_includes(&extensions)? {
        cfg.extensions = last;
    }
    if let Some(last) = last_includes(&mime_types)? {
        cfg.mime_types = last;
    }
    Ok(())
}

/// Whether compression of encrypted objects is allowed: the env var, else its legacy name, else the KVS value.
fn allow_encrypted(kvs: &config::KVS) -> String {
    let allow_enc = env::get_value(ENV_COMPRESS_ALLOW_ENCRYPTION, "");
    if allow_enc != "" {
        return allow_enc;
    }
    env::get_value(ENV_COMPRESS_ALLOW_ENCRYPTION_LEGACY, &kvs.get_value(ALLOW_ENCRYPTED))
}

/// The compression state: the env var, else its legacy names, else the KVS value.
fn compress_state(kvs: &config::KVS) -> String {
    let mut compress = env::get_value(ENV_COMPRESS_STATE, "");
    if compress == "" {
        compress = env::get_value(ENV_COMPRESS_ENABLE_LEGACY, "");
    }
    if compress == "" {
        compress = env::get_value(ENV_COMPRESS, &kvs.get_value(config::ENABLE));
    }
    compress
}

/// Parses every non-empty (value, env var name) include list in order (a bad one is an error naming its env var);
/// a later list replaces an earlier one, so the last one parsed wins.
fn last_includes(lists: &[(String, &str)]) -> Result<Option<Vec<String>>> {
    let mut last = None;
    for (value, env_name) in lists.iter().filter(|(value, _)| value != "") {
        let parsed = parse_compress_includes(value)
            .map_err(|error| anyhow!("{}: Invalid {} value (`{:?}`)", error, env_name, Vec::<String>::new()))?;
        last = Some(parsed);
    }
    Ok(last)
}
