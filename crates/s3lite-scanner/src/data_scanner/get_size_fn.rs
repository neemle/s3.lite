use std::sync::Arc;
use crate::cmd::ScannerItem;
use s3lite_types::reloc::usage_cache::SizeSummary;
use anyhow::Result;

pub type GetSizeFn = Arc<dyn Fn(ScannerItem) -> Result<SizeSummary> + Send + Sync>;
