use std::sync::Arc;
use anyhow::Result;
use crate::cmd::ScannerItem;



pub use s3lite_types::reloc::usage_cache::{ReplTargetSizeSummary, SizeSummary};

pub type GetSizeFn = Arc<dyn Fn(ScannerItem) -> Result<SizeSummary> + Send + Sync>;








