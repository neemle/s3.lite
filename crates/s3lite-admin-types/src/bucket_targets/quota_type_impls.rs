use crate::QuotaType;
use crate::bucket_targets::HARD_QUOTA;

impl QuotaType {
/// IsValid returns true if quota type is one of Hard
    pub fn is_valid(&self) -> bool {
        *self == HARD_QUOTA
    }
}
