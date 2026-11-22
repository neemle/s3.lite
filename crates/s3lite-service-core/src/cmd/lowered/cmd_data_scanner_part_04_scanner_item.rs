//! Items lowered out of `cmd/data_scanner/part_04_scanner_item` so that the crates form a DAG (services split, phase A).

use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_kernel::domain::kernel::color;
use crate::internal::event;
use s3lite_config::pkg::console;
pub use s3lite_types::reloc::usage_cache::{ReplTargetSizeSummary, SizeSummary};

pub static APPLY_ACTIONS_LOG_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| color::green("applyActions:"));
