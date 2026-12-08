use s3lite_kernel::domain::kernel::vendor;
use serde::{Deserialize, Serialize};
use crate::logger::constants::{LOG_MASK_APPLICATION, LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING};

// ---------------------------------------------------------------------------
// LogKind / LogMask (admin_types root package)
// ---------------------------------------------------------------------------

/// LogMask is a bit mask of log kinds, used to filter console log subscriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogMask(pub u64);

impl LogMask {
/// Contains returns whether all bits in `other` are present in m.
    pub fn includes(&self, other: LogMask) -> bool {
        self.0 & other.0 == other.0
    }

/// Mask returns the mask as uint64.
    pub fn mask(&self) -> u64 {
        self.0
    }

pub fn string(&self) -> String {
        let mut names: Vec<&str> = Vec::new();
        if self.0 & LOG_MASK_SRV.0 != 0 {
            names.push(vendor::active().name());
        }
        if self.0 & LOG_MASK_APPLICATION.0 != 0 {
            names.push("application");
        }
        let levels = [(LOG_MASK_FATAL, "fatal"), (LOG_MASK_WARNING, "warning"), (LOG_MASK_ERROR, "error")];
        for (mask, n) in levels.into_iter().chain([(LOG_MASK_EVENT, "event"), (LOG_MASK_INFO, "info")]) {
            if self.0 & mask.0 != 0 {
                names.push(n);
            }
        }
        names.join(",")
    }
}

impl std::fmt::Display for LogMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// The reference compares `logKind == 0` against an untyped constant.
impl PartialEq<i32> for LogMask {
    fn eq(&self, other: &i32) -> bool {
        self.0 == *other as u64
    }
}

impl PartialEq<i64> for LogMask {
    fn eq(&self, other: &i64) -> bool {
        self.0 == *other as u64
    }
}

impl PartialEq<u64> for LogMask {
    fn eq(&self, other: &u64) -> bool {
        self.0 == *other
    }
}

impl crate::internal::pubsub::Maskable for LogMask {
    fn mask(&self) -> u64 {
        self.0
    }
}
