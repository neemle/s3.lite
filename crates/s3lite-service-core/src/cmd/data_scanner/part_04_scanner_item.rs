use super::super::*;
use crate::prelude::*;
use super::*;
use std::sync::Arc;
use anyhow::Result;
use crate::cmd::ScannerItem;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_kernel::domain::kernel::color;
use crate::internal::event;
use s3lite_config::pkg::console;



pub use s3lite_types::reloc::usage_cache::{ReplTargetSizeSummary, SizeSummary};

pub type GetSizeFn = Arc<dyn Fn(ScannerItem) -> Result<SizeSummary> + Send + Sync>;








