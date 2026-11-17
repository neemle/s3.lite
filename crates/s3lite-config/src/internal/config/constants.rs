//! PORT OF go-src/internal/config/constants.go (95 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Config value separator
pub const ValueSeparator: &str = ",";

// Top level common ENVs
pub const EnvAccessKey: &str = "S3LITE_ACCESS_KEY";
pub const EnvSecretKey: &str = "S3LITE_SECRET_KEY";
pub const EnvRootUser: &str = "S3LITE_ROOT_USER";
pub const EnvRootPassword: &str = "S3LITE_ROOT_PASSWORD";

// Legacy files
pub const EnvAccessKeyFile: &str = "S3LITE_ACCESS_KEY_FILE";
pub const EnvSecretKeyFile: &str = "S3LITE_SECRET_KEY_FILE";

// Current files
pub const EnvRootUserFile: &str = "S3LITE_ROOT_USER_FILE";
pub const EnvRootPasswordFile: &str = "S3LITE_ROOT_PASSWORD_FILE";

// Set all config environment variables from 'config.env'
// if necessary. Overrides all previous settings and also
// overrides all environment values passed from
// 'podman run -e ENV=value'
pub const EnvConfigEnvFile: &str = "S3LITE_CONFIG_ENV_FILE";

pub const EnvBrowser: &str = "S3LITE_BROWSER";
pub const EnvDomain: &str = "S3LITE_DOMAIN";
pub const EnvPublicIPs: &str = "S3LITE_PUBLIC_IPS";
pub const EnvFSOSync: &str = "S3LITE_FS_OSYNC";
pub const EnvArgs: &str = "S3LITE_ARGS";
pub const EnvVolumes: &str = "S3LITE_VOLUMES";
pub const EnvDNSWebhook: &str = "S3LITE_DNS_WEBHOOK_ENDPOINT";

pub const EnvSiteName: &str = "S3LITE_SITE_NAME";
pub const EnvSiteRegion: &str = "S3LITE_SITE_REGION";

pub const EnvSrvSubnetLicense: &str = "S3LITE_SUBNET_LICENSE"; // Deprecated Dec 2021
pub const EnvSrvSubnetAPIKey: &str = "S3LITE_SUBNET_API_KEY";
pub const EnvSrvSubnetProxy: &str = "S3LITE_SUBNET_PROXY";

pub const EnvSrvCallhomeEnable: &str = "S3LITE_CALLHOME_ENABLE";
pub const EnvSrvCallhomeFrequency: &str = "S3LITE_CALLHOME_FREQUENCY";

pub const EnvSrvServerURL: &str = "S3LITE_SERVER_URL";
pub const EnvBrowserRedirect: &str = "S3LITE_BROWSER_REDIRECT"; // On by default
pub const EnvBrowserRedirectURL: &str = "S3LITE_BROWSER_REDIRECT_URL";
pub const EnvRootDriveThresholdSize: &str = "S3LITE_ROOTDRIVE_THRESHOLD_SIZE";
pub const EnvRootDiskThresholdSize: &str = "S3LITE_ROOTDISK_THRESHOLD_SIZE"; // Deprecated Sep 2023
pub const EnvBrowserLoginAnimation: &str = "S3LITE_BROWSER_LOGIN_ANIMATION";
pub const EnvBrowserSessionDuration: &str = "S3LITE_BROWSER_SESSION_DURATION"; // Deprecated after November 2023
pub const EnvSrvStsDuration: &str = "S3LITE_STS_DURATION";
pub const EnvSrvLogQueryURL: &str = "S3LITE_LOG_QUERY_URL";
pub const EnvSrvLogQueryAuthToken: &str = "S3LITE_LOG_QUERY_AUTH_TOKEN";
pub const EnvSrvPrometheusURL: &str = "S3LITE_PROMETHEUS_URL";
pub const EnvSrvPrometheusJobID: &str = "S3LITE_PROMETHEUS_JOB_ID";
pub const EnvSrvPrometheusExtraLabels: &str = "S3LITE_PROMETHEUS_EXTRA_LABELS";
pub const EnvSrvPrometheusAuthToken: &str = "S3LITE_PROMETHEUS_AUTH_TOKEN";
pub const EnvConsoleDebugLogLevel: &str = "S3LITE_CONSOLE_DEBUG_LOGLEVEL";

pub const EnvUpdate: &str = "S3LITE_UPDATE";

pub const EnvEndpoints: &str = "S3LITE_ENDPOINTS"; // legacy
pub const EnvWorm: &str = "S3LITE_WORM"; // legacy
pub const EnvRegion: &str = "S3LITE_REGION"; // legacy
pub const EnvRegionName: &str = "S3LITE_REGION_NAME"; // legacy

// Expiration Token durations
// These values are used to validate the expiration time range from
// either the exp claim or MINI_STS_DURATION value
pub const MinExpiration: i64 = 900;
pub const MaxExpiration: i64 = 31536000;
