#![warn(unused_must_use)]

mod constants;
mod tier_type;
mod service_principal_auth;
mod b64bytes;
mod tier_creds;
mod tier_azure;
mod tier_gcs;
mod tier_srv;
mod tier_s3;
mod zero_i64;
mod tier_config;
mod tier_stats;
mod daily_tier_stats;
mod tier_info;
mod tier_config_error;

pub use constants::{AZURE, GCS, S3, SRV, TIER_CONFIG_VER, UNSUPPORTED};
pub use tier_type::TierType;
pub use service_principal_auth::ServicePrincipalAuth;
pub use tier_creds::TierCreds;
pub use tier_azure::TierAzure;
pub use tier_gcs::TierGCS;
pub use tier_srv::TierSrv;
pub use tier_s3::TierS3;
pub use tier_config::TierConfig;
#[cfg(test)]
pub(crate) use tier_config::srv_section_key;
pub use tier_stats::TierStats;
pub use daily_tier_stats::DailyTierStats;
pub use tier_info::TierInfo;
pub use tier_config_error::TierConfigError;
