use std::sync::Arc;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage_cache::SizeSummary;

pub(crate) type ActionsAccountingFn = Arc<dyn Fn(ObjectInfo, i64, i64, &mut SizeSummary) + Send + Sync>;
