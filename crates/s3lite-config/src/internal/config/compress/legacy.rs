//! PORT OF go-src/internal/config/compress/legacy.go (59 lines)
#![warn(unused_must_use)]
use crate::internal::config::compress::compress::{Config, EXTENSIONS, MIME_TYPES};
use base64::Engine as _;
use crate::internal::config;

// Legacy envs.
pub(crate) const ENV_COMPRESS: &str = "S3LITE_COMPRESS";
pub(crate) const ENV_COMPRESS_MIME_TYPES_LEGACY1: &str = "S3LITE_COMPRESS_MIMETYPES";

// These envs were wrong but we supported them for a long time
// so keep them here to support existing deployments.
pub(crate) const ENV_COMPRESS_ENABLE_LEGACY: &str = "S3LITE_COMPRESS_ENABLE";
pub(crate) const ENV_COMPRESS_ALLOW_ENCRYPTION_LEGACY: &str = "S3LITE_COMPRESS_ALLOW_ENCRYPTION";
pub(crate) const ENV_COMPRESS_EXTENSIONS_LEGACY: &str = "S3LITE_COMPRESS_EXTENSIONS";
pub(crate) const ENV_COMPRESS_MIME_TYPES_LEGACY2: &str = "S3LITE_COMPRESS_MIME_TYPES";

// SetCompressionConfig - One time migration code needed, for migrating from older config to new for Compression.
pub fn set_compression_config(server_config: &mut config::Config, cfg: Config) {
    if !cfg.enabled {
        // No need to save disabled settings in new config.
        return;
    }
    server_config.entry(config::COMPRESSION_SUB_SYS.to_string()).or_default().insert(config::DEFAULT.to_string(), config::KVS(vec![
        config::KV {
            key: config::ENABLE.to_string(),
            value: config::ENABLE_ON.to_string(),
            ..Default::default()
        },
        config::KV {
            key: EXTENSIONS.to_string(),
            value: cfg.extensions.join(config::VALUE_SEPARATOR),
            ..Default::default()
        },
        config::KV {
            key: MIME_TYPES.to_string(),
            value: cfg.mime_types.join(config::VALUE_SEPARATOR),
            ..Default::default()
        },
    ]));
}
