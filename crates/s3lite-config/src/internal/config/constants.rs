//! PORT OF go-src/internal/config/constants.go (95 lines)
#![warn(unused_must_use)]

// Config value separator
pub const VALUE_SEPARATOR: &str = ",";

// Top level common ENVs
pub const ENV_ACCESS_KEY: &str = "S3LITE_ACCESS_KEY";
pub const ENV_SECRET_KEY: &str = "S3LITE_SECRET_KEY";
pub const ENV_ROOT_USER: &str = "S3LITE_ROOT_USER";
pub const ENV_ROOT_PASSWORD: &str = "S3LITE_ROOT_PASSWORD";

// Legacy files
pub const ENV_ACCESS_KEY_FILE: &str = "S3LITE_ACCESS_KEY_FILE";
pub const ENV_SECRET_KEY_FILE: &str = "S3LITE_SECRET_KEY_FILE";

// Current files
pub const ENV_ROOT_USER_FILE: &str = "S3LITE_ROOT_USER_FILE";
pub const ENV_ROOT_PASSWORD_FILE: &str = "S3LITE_ROOT_PASSWORD_FILE";

// Set all config environment variables from 'config.env'
// if necessary. Overrides all previous settings and also
// overrides all environment values passed from
// 'podman run -e ENV=value'
pub const ENV_CONFIG_ENV_FILE: &str = "S3LITE_CONFIG_ENV_FILE";

pub const ENV_DOMAIN: &str = "S3LITE_DOMAIN";
pub const ENV_PUBLIC_I_PS: &str = "S3LITE_PUBLIC_IPS";
pub const ENV_FSO_SYNC: &str = "S3LITE_FS_OSYNC";
pub const ENV_ARGS: &str = "S3LITE_ARGS";
pub const ENV_VOLUMES: &str = "S3LITE_VOLUMES";
pub const ENV_DNS_WEBHOOK: &str = "S3LITE_DNS_WEBHOOK_ENDPOINT";

pub(crate) const ENV_SITE_NAME: &str = "S3LITE_SITE_NAME";
pub(crate) const ENV_SITE_REGION: &str = "S3LITE_SITE_REGION";

pub const ENV_SRV_SERVER_URL: &str = "S3LITE_SERVER_URL";
pub const ENV_ROOT_DRIVE_THRESHOLD_SIZE: &str = "S3LITE_ROOTDRIVE_THRESHOLD_SIZE";
pub const ENV_ROOT_DISK_THRESHOLD_SIZE: &str = "S3LITE_ROOTDISK_THRESHOLD_SIZE"; // Deprecated Sep 2023
pub const ENV_SRV_STS_DURATION: &str = "S3LITE_STS_DURATION";

pub const ENV_UPDATE: &str = "S3LITE_UPDATE";

pub const ENV_ENDPOINTS: &str = "S3LITE_ENDPOINTS"; // legacy
pub(crate) const ENV_WORM: &str = "S3LITE_WORM"; // legacy
pub(crate) const ENV_REGION: &str = "S3LITE_REGION"; // legacy
pub(crate) const ENV_REGION_NAME: &str = "S3LITE_REGION_NAME"; // legacy

// Expiration Token durations
// These values are used to validate the expiration time range from
// either the exp claim or MINI_STS_DURATION value
pub const MIN_EXPIRATION: i64 = 900;
pub const MAX_EXPIRATION: i64 = 31536000;
