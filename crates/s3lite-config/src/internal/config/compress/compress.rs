//! PORT OF go-src/internal/config/compress/compress.go (171 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use crate::pkg::env;

// Config represents the compression settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "enabled")]
    pub Enabled: bool,
    #[serde(rename = "allow_encryption")]
    pub AllowEncrypted: bool,
    #[serde(rename = "extensions")]
    pub Extensions: Vec<String>,
    #[serde(rename = "mime-types")]
    pub MimeTypes: Vec<String>,
}

// Compression environment variables
pub const Extensions: &str = "extensions";
pub const AllowEncrypted: &str = "allow_encryption";
pub const MimeTypes: &str = "mime_types";

pub const EnvCompressState: &str = "S3LITE_COMPRESSION_ENABLE";
pub const EnvCompressAllowEncryption: &str = "S3LITE_COMPRESSION_ALLOW_ENCRYPTION";
pub const EnvCompressExtensions: &str = "S3LITE_COMPRESSION_EXTENSIONS";
pub const EnvCompressMimeTypes: &str = "S3LITE_COMPRESSION_MIME_TYPES";

// Include-list for compression.
pub const DefaultExtensions: &str = ".txt,.log,.csv,.json,.tar,.xml,.bin";
pub const DefaultMimeTypes: &str = "text/*,application/json,application/xml,binary/octet-stream";

// DefaultKVS - default KV config for compression settings
pub static DefaultKVS: std::sync::LazyLock<config::KVS> = std::sync::LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            Key: config::Enable.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: AllowEncrypted.to_string(),
            Value: config::EnableOff.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: Extensions.to_string(),
            Value: DefaultExtensions.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: MimeTypes.to_string(),
            Value: DefaultMimeTypes.to_string(),
            ..Default::default()
        },
    ])
});

// Parses the given compression exclude list `extensions` or `content-types`.
pub fn parseCompressIncludes(include: &str) -> Result<Vec<String>> {
    let includes: Vec<String> = include.split(config::ValueSeparator).map(std::string::ToString::to_string).collect();
    for e in &includes {
        if e.len() == 0 {
            return Err(config::ErrInvalidCompressionIncludesValue(None).Msg("extension/mime-type cannot be empty").into());
        }
        if e == "/" {
            return Err(config::ErrInvalidCompressionIncludesValue(None).Msg("extension/mime-type cannot be '/'").into());
        }
    }
    Ok(includes)
}

// LookupConfig - lookup compression config.
pub fn LookupConfig(kvs: &config::KVS) -> Result<Config> {
    let kvs: config::KVS = kvs.clone();
    let mut cfg = Config::default();
    config::CheckValidKeys(config::CompressionSubSys, &kvs, &DefaultKVS, &[])?;

    match config::ParseBool(&compressState(&kvs)) {
        Ok(b) => cfg.Enabled = b,
        Err(err) => {
            // Parsing failures happen due to empty KVS, ignore it.
            if kvs.Empty() {
                return Ok(cfg);
            }
            return Err(err.into());
        }
    }
    if !cfg.Enabled {
        return Ok(cfg);
    }

    cfg.AllowEncrypted = config::ParseBool(&allowEncrypted(&kvs))?;

    applyIncludeLists(&mut cfg, &kvs)?;

    Ok(cfg)
}

/// The extension and MIME type include lists, from the env vars (current and legacy names) or the KVS.
fn applyIncludeLists(cfg: &mut Config, kvs: &config::KVS) -> Result<()> {
    let extensions = [
        (env::Get(EnvCompressExtensions, &kvs.Get(Extensions)), "S3LITE_COMPRESSION_EXTENSIONS"),
        (env::Get(EnvCompressExtensionsLegacy, ""), "S3LITE_COMPRESS_EXTENSIONS"),
    ];
    let mimeTypes = [
        (env::Get(EnvCompressMimeTypes, &kvs.Get(MimeTypes)), "S3LITE_COMPRESSION_MIME_TYPES"),
        (env::Get(EnvCompressMimeTypesLegacy1, ""), "S3LITE_COMPRESS_MIMETYPES"),
        (env::Get(EnvCompressMimeTypesLegacy2, ""), "S3LITE_COMPRESS_MIME_TYPES"),
    ];
    if let Some(v) = lastIncludes(&extensions)? {
        cfg.Extensions = v;
    }
    if let Some(v) = lastIncludes(&mimeTypes)? {
        cfg.MimeTypes = v;
    }
    Ok(())
}

/// Whether compression of encrypted objects is allowed: the env var, else its legacy name, else the KVS value.
fn allowEncrypted(kvs: &config::KVS) -> String {
    let allowEnc = env::Get(EnvCompressAllowEncryption, "");
    if allowEnc != "" {
        return allowEnc;
    }
    env::Get(EnvCompressAllowEncryptionLegacy, &kvs.Get(AllowEncrypted))
}

/// The compression state: the env var, else its legacy names, else the KVS value.
fn compressState(kvs: &config::KVS) -> String {
    let mut compress = env::Get(EnvCompressState, "");
    if compress == "" {
        compress = env::Get(EnvCompressEnableLegacy, "");
    }
    if compress == "" {
        compress = env::Get(EnvCompress, &kvs.Get(config::Enable));
    }
    compress
}

/// Parses every non-empty (value, env var name) include list in order (a bad one is an error naming its env var);
/// a later list replaces an earlier one, so the last one parsed wins.
fn lastIncludes(lists: &[(String, &str)]) -> Result<Option<Vec<String>>> {
    let mut last = None;
    for (value, envName) in lists.iter().filter(|(value, _)| value != "") {
        let parsed = parseCompressIncludes(value)
            .map_err(|err| anyhow!("{}: Invalid {} value (`{:?}`)", err, envName, Vec::<String>::new()))?;
        last = Some(parsed);
    }
    Ok(last)
}
