//! PORT OF go-src/internal/config/compress/legacy.go (59 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Legacy envs.
pub const EnvCompress: &str = "S3LITE_COMPRESS";
pub const EnvCompressMimeTypesLegacy1: &str = "S3LITE_COMPRESS_MIMETYPES";

// These envs were wrong but we supported them for a long time
// so keep them here to support existing deployments.
pub const EnvCompressEnableLegacy: &str = "S3LITE_COMPRESS_ENABLE";
pub const EnvCompressAllowEncryptionLegacy: &str = "S3LITE_COMPRESS_ALLOW_ENCRYPTION";
pub const EnvCompressExtensionsLegacy: &str = "S3LITE_COMPRESS_EXTENSIONS";
pub const EnvCompressMimeTypesLegacy2: &str = "S3LITE_COMPRESS_MIME_TYPES";

// SetCompressionConfig - One time migration code needed, for migrating from older config to new for Compression.
pub fn SetCompressionConfig(s: &mut config::Config, cfg: Config) {
    if !cfg.Enabled {
        // No need to save disabled settings in new config.
        return;
    }
    s.entry(config::CompressionSubSys.to_string()).or_default().insert(config::Default.to_string(), config::KVS(vec![
        config::KV {
            Key: config::Enable.to_string(),
            Value: config::EnableOn.to_string(),
            ..Default::default()
        },
        config::KV {
            Key: Extensions.to_string(),
            Value: cfg.Extensions.join(config::ValueSeparator),
            ..Default::default()
        },
        config::KV {
            Key: MimeTypes.to_string(),
            Value: cfg.MimeTypes.join(config::ValueSeparator),
            ..Default::default()
        },
    ]));
}
