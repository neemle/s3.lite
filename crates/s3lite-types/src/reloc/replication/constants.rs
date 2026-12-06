use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_kernel::domain::kernel::units;

/// ReplicationReset has reset id and timestamp of last reset operation
pub const REPLICATION_RESET: &str = "replication-reset";

/// ReplicationStatus has internal replication status - stringified representation of target's replication status for all replication
/// activity initiated from this cluster
pub const REPLICATION_STATUS: &str = "replication-status";

/// ReplicationTimestamp - the last time replication was initiated on this cluster for this object version
pub const REPLICATION_TIMESTAMP: &str = "replication-timestamp";

/// ReplicaStatus - this header is present if a replica was received by this cluster for this object version
pub const REPLICA_STATUS: &str = "replica-status";

/// ReplicaTimestamp - the last time a replica was received by this cluster for this object version
pub const REPLICA_TIMESTAMP: &str = "replica-timestamp";

/// TaggingTimestamp - the last time a tag metadata modification happened on this cluster for this object version
pub const TAGGING_TIMESTAMP: &str = "tagging-timestamp";

/// ObjectLockRetentionTimestamp - the last time a object lock metadata modification happened on this cluster for this object version
pub const OBJECT_LOCK_RETENTION_TIMESTAMP: &str = "objectlock-retention-timestamp";

/// ObjectLockLegalHoldTimestamp - the last time a legal hold metadata modification happened on this cluster for this object version
pub const OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP: &str = "objectlock-legalhold-timestamp";

/// ReplicationSsecChecksumHeader - the encrypted checksum of the SSE-C encrypted object.
pub static REPLICATION_SSEC_CHECKSUM_HEADER: Ident = Ident::header_canonical("Replication-Ssec-Crc");

pub const MIN_LARGE_OBJ_SIZE: i64 = 128 * units::MIB as i64;

// 128MiB

pub static REPL_STATUS_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([^=].*?)=([^,].*?);").unwrap());

// beta is the weight used to calculate exponential moving average
pub const BETA: f64 = 0.1;

// The number of samples the average rate of a transfer statistic covers.
pub(super) const XFER_RATE_WINDOW: i64 = 50;

pub const DEFAULT_WINDOW_SIZE: usize = 10;
