//! PORT OF go-src/cmd/data-usage-utils.go (169 lines)
//! The usage-info data types moved to `s3lite-types` (W3 phase 2); what needs the tier config manager or the metrics
//! descriptors stays here as the extension trait `DataUsageInfoTiers`.
#![warn(unused_must_use)]
use s3lite_admin_types as admin_types;
pub use s3lite_types::cmd::data_usage_utils::*;
