//! PORT OF go-src/cmd/data-usage-utils.go (169 lines)
//! The usage-info data types moved to `s3lite-types` (W3 phase 2); what needs the tier config manager or the metrics
//! descriptors stays here as the extension trait `DataUsageInfoTiers`.
#![warn(unused_must_use)]
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
pub use s3lite_types::cmd::data_usage_utils::*;
