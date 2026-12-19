use anyhow::anyhow;
use crate::prelude::Error;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_logger::internal::logger;
use crate::reloc::replication::{
    REPLICATION_RESET, REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS,
    REPLICA_TIMESTAMP, ReplicationState, equals, replication_statuses_map,
    version_purge_statuses_map,
};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::cmd::storage_datatypes::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use crate::cmd::storage_errors::StorageError;
use s3lite_kernel::domain::kernel::miscutil::unwrap_all;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_kernel::domain::kernel::amztime;
use std::collections::HashMap;
use crate::reloc::erasure::constants::{BITROT_ALGORITHMS, VERSION_PURGE_STATUS_KEY};
use crate::reloc::erasure::BitrotAlgorithm;
use crate::reloc::erasure::BitrotVerifier;

// 1970 used for special cases when xlmeta.version == 0

// getInternalReplicationState fetches internal replication state from the map m
pub fn parse_internal_replication_state(map: &HashMap<String, String>) -> ReplicationState {
    let mut replication_state = ReplicationState::default();
    for (k, value) in map.iter() {
        if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_TIMESTAMP)]) {
            replication_state.replication_time_stamp = amztime::parse_replication_ts(value).unwrap_or_default();
        } else if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_TIMESTAMP)]) {
            replication_state.replica_time_stamp = amztime::parse_replication_ts(value).unwrap_or_default();
        } else if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_STATUS)]) {
            replication_state.replica_status = replication::StatusType(value.clone());
        } else if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_STATUS)]) {
            replication_state.replication_status_internal = value.clone();
            replication_state.targets = replication_statuses_map(value);
        } else if equals(k, &[VERSION_PURGE_STATUS_KEY]) {
            replication_state.version_purge_status_internal = value.clone();
            replication_state.purge_targets = version_purge_statuses_map(value);
        } else if k.starts_with(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET)) {
            let arn = k.strip_prefix(&format!("{}-", format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET))).unwrap_or(k);
            replication_state.reset_statuses_map.insert(arn.to_string(), value.clone());
        }
    }
    replication_state
}

// Only the four algorithms of BITROT_ALGORITHMS exist; any other number comes from a corrupt xl.meta or a bug and fails
// the task like `logger.CriticalIf` (the error is logged, then ErrCritical is raised).
pub(super) fn unsupported_bitrot_algorithm() -> ! {
    logger::log_if(&GLOBAL_CONTEXT, "", anyhow!("Unsupported bitrot algorithm"), &[]);
    std::panic::panic_any(logger::ERR_CRITICAL)
}

// NewBitrotVerifier returns a new BitrotVerifier implementing the given algorithm.
pub fn new_bitrot_verifier(algorithm: BitrotAlgorithm, checksum: Vec<u8>) -> BitrotVerifier {
    BitrotVerifier { algorithm: algorithm, sum: checksum }
}

// BitrotAlgorithmFromString returns a bitrot algorithm from the given string representation.
// It returns 0 if the string representation does not match any supported algorithm.
// The zero value of a bitrot algorithm is never supported.
pub fn bitrot_algorithm_from_string(text: &str) -> BitrotAlgorithm {
    let bitrot_algorithm = BitrotAlgorithm::default();
    for (alg, name) in BITROT_ALGORITHMS.iter() {
        if *name == text {
            return *alg;
        }
    }
    bitrot_algorithm
}

// Convert verify or check parts returned error to integer representation
pub fn conv_part_err_to_int(err: Option<&Error>) -> i32 {
    let err = err.map(unwrap_all);
    match err {
        None => CHECK_PART_SUCCESS,
        Some(err) => {
            let text = err.to_string();
            if text == StorageError::FileNotFound.to_string() || text == StorageError::FileVersionNotFound.to_string() {
                CHECK_PART_FILE_NOT_FOUND
            } else if text == StorageError::FileCorrupt.to_string() {
                CHECK_PART_FILE_CORRUPT
            } else if text == StorageError::VolumeNotFound.to_string() {
                CHECK_PART_VOLUME_NOT_FOUND
            } else if text == StorageError::DiskNotFound.to_string() {
                CHECK_PART_DISK_NOT_FOUND
            } else {
                CHECK_PART_UNKNOWN
            }
        }
    }
}
