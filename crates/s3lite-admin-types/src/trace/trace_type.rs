use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;
use crate::trace::constants::{TRACE_BATCH_EXPIRE, TRACE_BATCH_KEY_ROTATION, TRACE_BATCH_REPLICATION, TRACE_BOOTSTRAP, TRACE_DECOMMISSION, TRACE_HEALING, TRACE_ILM, TRACE_INTERNAL, TRACE_KMS, TRACE_OS, TRACE_REBALANCE, TRACE_REPLICATION_RESYNC, TRACE_S3, TRACE_SCANNER, TRACE_STORAGE};

// TraceType indicates the type of the tracing Info
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TraceType(pub u64);

impl std::ops::BitOr for TraceType {
    type Output = TraceType;
    fn bitor(self, rhs: TraceType) -> TraceType {
        TraceType(self.0 | rhs.0)
    }
}

impl std::ops::BitAnd for TraceType {
    type Output = TraceType;
    fn bitand(self, rhs: TraceType) -> TraceType {
        TraceType(self.0 & rhs.0)
    }
}

impl std::ops::BitOrAssign for TraceType {
    fn bitor_assign(&mut self, rhs: TraceType) {
        self.0 |= rhs.0;
    }
}

impl std::ops::Not for TraceType {
    type Output = TraceType;
    fn not(self) -> TraceType {
        TraceType(!self.0)
    }
}

impl Maskable for TraceType {
    fn mask(&self) -> u64 {
        self.0
    }
}

impl TraceType {
// Contains returns whether all flags in other is present in t.
    pub fn includes(&self, other: TraceType) -> bool {
        self.0 & other.0 == other.0
    }

// Overlaps returns whether any flags in t overlaps with other.
    pub fn overlaps(&self, other: TraceType) -> bool {
        self.0 & other.0 != 0
    }

// SingleType returns whether t has a single type set.
    pub fn single_type(&self) -> bool {
        self.0.count_ones() == 1
    }

// FromUint64 will set a mask to the uint64 value.
    pub fn from_uint64(&mut self, bits: u64) {
        self.0 = bits;
    }

// Merge will merge other into t.
    pub fn merge(&mut self, other: TraceType) {
        self.0 |= other.0;
    }

// SetIf will add other if b is true.
    pub fn set_if(&mut self, condition: bool, other: TraceType) {
        if condition {
            self.0 |= other.0;
        }
    }

// Mask returns the trace type as uint64.
    pub fn mask(&self) -> u64 {
        self.0
    }

// String returns the name of a single trace type.
    pub fn string(&self) -> String {
        match *self {
            TRACE_OS => "os",
            TRACE_STORAGE => "storage",
            TRACE_S3 => "s3",
            TRACE_INTERNAL => "internal",
            TRACE_SCANNER => "scanner",
            TRACE_DECOMMISSION => "decommission",
            TRACE_HEALING => "healing",
            TRACE_BATCH_REPLICATION => "batch-replication",
            TRACE_BATCH_KEY_ROTATION => "batch-keyrotation",
            TRACE_BATCH_EXPIRE => "batch-expire",
            TRACE_REBALANCE => "rebalance",
            TRACE_REPLICATION_RESYNC => "replication-resync",
            TRACE_BOOTSTRAP => "bootstrap",
            TRACE_ILM => "ilm",
            TRACE_KMS => "kms",
            _ => "",
        }
        .to_string()
    }
}

impl std::fmt::Display for TraceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
