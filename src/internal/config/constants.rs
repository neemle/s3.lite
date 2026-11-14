//! PORT OF go-src/internal/config/constants.go (95 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Config value separator
pub const ValueSeparator: &str = ",";

// Top level common ENVs
pub const EnvAccessKey: &str = "MINIO_ACCESS_KEY";
pub const EnvSecretKey: &str = "MINIO_SECRET_KEY";
pub const EnvRootUser: &str = "MINIO_ROOT_USER";
pub const EnvRootPassword: &str = "MINIO_ROOT_PASSWORD";

// Legacy files
pub const EnvAccessKeyFile: &str = "MINIO_ACCESS_KEY_FILE";
pub const EnvSecretKeyFile: &str = "MINIO_SECRET_KEY_FILE";

// Current files
pub const EnvRootUserFile: &str = "MINIO_ROOT_USER_FILE";
pub const EnvRootPasswordFile: &str = "MINIO_ROOT_PASSWORD_FILE";

// Set all config environment variables from 'config.env'
// if necessary. Overrides all previous settings and also
// overrides all environment values passed from
// 'podman run -e ENV=value'
pub const EnvConfigEnvFile: &str = "MINIO_CONFIG_ENV_FILE";

pub const EnvBrowser: &str = "MINIO_BROWSER";
pub const EnvDomain: &str = "MINIO_DOMAIN";
pub const EnvPublicIPs: &str = "MINIO_PUBLIC_IPS";
pub const EnvFSOSync: &str = "MINIO_FS_OSYNC";
pub const EnvArgs: &str = "MINIO_ARGS";
pub const EnvVolumes: &str = "MINIO_VOLUMES";
pub const EnvDNSWebhook: &str = "MINIO_DNS_WEBHOOK_ENDPOINT";

pub const EnvSiteName: &str = "MINIO_SITE_NAME";
pub const EnvSiteRegion: &str = "MINIO_SITE_REGION";

pub const EnvMinIOSubnetLicense: &str = "MINIO_SUBNET_LICENSE"; // Deprecated Dec 2021
pub const EnvMinIOSubnetAPIKey: &str = "MINIO_SUBNET_API_KEY";
pub const EnvMinIOSubnetProxy: &str = "MINIO_SUBNET_PROXY";

pub const EnvMinIOCallhomeEnable: &str = "MINIO_CALLHOME_ENABLE";
pub const EnvMinIOCallhomeFrequency: &str = "MINIO_CALLHOME_FREQUENCY";

pub const EnvMinIOServerURL: &str = "MINIO_SERVER_URL";
pub const EnvBrowserRedirect: &str = "MINIO_BROWSER_REDIRECT"; // On by default
pub const EnvBrowserRedirectURL: &str = "MINIO_BROWSER_REDIRECT_URL";
pub const EnvRootDriveThresholdSize: &str = "MINIO_ROOTDRIVE_THRESHOLD_SIZE";
pub const EnvRootDiskThresholdSize: &str = "MINIO_ROOTDISK_THRESHOLD_SIZE"; // Deprecated Sep 2023
pub const EnvBrowserLoginAnimation: &str = "MINIO_BROWSER_LOGIN_ANIMATION";
pub const EnvBrowserSessionDuration: &str = "MINIO_BROWSER_SESSION_DURATION"; // Deprecated after November 2023
pub const EnvMinioStsDuration: &str = "MINIO_STS_DURATION";
pub const EnvMinIOLogQueryURL: &str = "MINIO_LOG_QUERY_URL";
pub const EnvMinIOLogQueryAuthToken: &str = "MINIO_LOG_QUERY_AUTH_TOKEN";
pub const EnvMinIOPrometheusURL: &str = "MINIO_PROMETHEUS_URL";
pub const EnvMinIOPrometheusJobID: &str = "MINIO_PROMETHEUS_JOB_ID";
pub const EnvMinIOPrometheusExtraLabels: &str = "MINIO_PROMETHEUS_EXTRA_LABELS";
pub const EnvMinIOPrometheusAuthToken: &str = "MINIO_PROMETHEUS_AUTH_TOKEN";
pub const EnvConsoleDebugLogLevel: &str = "MINIO_CONSOLE_DEBUG_LOGLEVEL";

pub const EnvUpdate: &str = "MINIO_UPDATE";

pub const EnvEndpoints: &str = "MINIO_ENDPOINTS"; // legacy
pub const EnvWorm: &str = "MINIO_WORM"; // legacy
pub const EnvRegion: &str = "MINIO_REGION"; // legacy
pub const EnvRegionName: &str = "MINIO_REGION_NAME"; // legacy

// Expiration Token durations
// These values are used to validate the expiration time range from
// either the exp claim or MINI_STS_DURATION value
pub const MinExpiration: i64 = 900;
pub const MaxExpiration: i64 = 31536000;
