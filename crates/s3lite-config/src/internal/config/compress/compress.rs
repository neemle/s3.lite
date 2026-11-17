//! PORT OF go-src/internal/config/compress/compress.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
pub static DefaultKVS: once_cell::sync::Lazy<config::KVS> = once_cell::sync::Lazy::new(|| {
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
    let includes: Vec<String> = include.split(config::ValueSeparator).map(|s| s.to_string()).collect();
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

    let mut compress = env::Get(EnvCompressState, "");
    if compress == "" {
        compress = env::Get(EnvCompressEnableLegacy, "");
        if compress == "" {
            compress = env::Get(EnvCompress, &kvs.Get(config::Enable));
        }
    }
    match config::ParseBool(&compress) {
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

    let mut allowEnc = env::Get(EnvCompressAllowEncryption, "");
    if allowEnc == "" {
        allowEnc = env::Get(EnvCompressAllowEncryptionLegacy, &kvs.Get(AllowEncrypted));
    }

    cfg.AllowEncrypted = config::ParseBool(&allowEnc)?;

    let compressExtensions = env::Get(EnvCompressExtensions, &kvs.Get(Extensions));
    let compressExtensionsLegacy = env::Get(EnvCompressExtensionsLegacy, "");
    let compressMimeTypes = env::Get(EnvCompressMimeTypes, &kvs.Get(MimeTypes));
    let compressMimeTypesLegacy1 = env::Get(EnvCompressMimeTypesLegacy1, "");
    let compressMimeTypesLegacy2 = env::Get(EnvCompressMimeTypesLegacy2, "");
    if compressExtensions != "" {
        let extensions = match parseCompressIncludes(&compressExtensions) {
            Ok(v) => v,
            Err(err) => return Err(anyhow!("{}: Invalid S3LITE_COMPRESSION_EXTENSIONS value (`{:?}`)", err, Vec::<String>::new())),
        };
        cfg.Extensions = extensions;
    }

    if compressExtensionsLegacy != "" {
        let extensions = match parseCompressIncludes(&compressExtensionsLegacy) {
            Ok(v) => v,
            Err(err) => return Err(anyhow!("{}: Invalid S3LITE_COMPRESS_EXTENSIONS value (`{:?}`)", err, Vec::<String>::new())),
        };
        cfg.Extensions = extensions;
    }

    if compressMimeTypes != "" {
        let mimeTypes = match parseCompressIncludes(&compressMimeTypes) {
            Ok(v) => v,
            Err(err) => return Err(anyhow!("{}: Invalid S3LITE_COMPRESSION_MIME_TYPES value (`{:?}`)", err, Vec::<String>::new())),
        };
        cfg.MimeTypes = mimeTypes;
    }

    if compressMimeTypesLegacy1 != "" {
        let mimeTypes = match parseCompressIncludes(&compressMimeTypesLegacy1) {
            Ok(v) => v,
            Err(err) => return Err(anyhow!("{}: Invalid S3LITE_COMPRESS_MIMETYPES value (`{:?}`)", err, Vec::<String>::new())),
        };
        cfg.MimeTypes = mimeTypes;
    }

    if compressMimeTypesLegacy2 != "" {
        let mimeTypes = match parseCompressIncludes(&compressMimeTypesLegacy2) {
            Ok(v) => v,
            Err(err) => return Err(anyhow!("{}: Invalid S3LITE_COMPRESS_MIME_TYPES value (`{:?}`)", err, Vec::<String>::new())),
        };
        cfg.MimeTypes = mimeTypes;
    }

    Ok(cfg)
}
