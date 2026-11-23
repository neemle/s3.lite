use crate::internal::s3select::message::ProgressSource;
use std::sync::Arc;
use crate::internal::s3select::progress::ProgressReader;
use crate::internal::s3select::select::stats_of;

impl ProgressSource for Option<Arc<ProgressReader>> {
    fn bytes(&self) -> (i64, i64) {
        stats_of(self)
    }
}
