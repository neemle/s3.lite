use super::STORAGE_METRIC_NAMES;
use crate::cmd::StorageMetric;

impl StorageMetric {
pub(crate) fn name(self) -> &'static str {
        STORAGE_METRIC_NAMES[self as usize]
    }
}
