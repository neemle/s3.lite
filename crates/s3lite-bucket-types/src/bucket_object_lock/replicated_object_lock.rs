use s3lite_time::Timestamp;
use chrono::SecondsFormat;
use s3lite_ports::cmd::{GetObjectInfoFn, ObjectLockState};
use anyhow::Result;
use crate::cmd::{
    PutObjectLock, legal_hold_key, legal_hold_timestamp_key, mode_key, replica_stored_object_info,
    retain_until_key, retention_timestamp_key, stored_object_lock_state,
};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::engine_vocab::ObjectLockState;
use crate::object_lock_overwrite::go_zero_time;
use crate::object_lock_put::ObjectLockStateOps;
use std::collections::HashMap;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::amztime;
use crate::bucket_object_lock::format_rfc3339::format_rfc3339_nano;

/// The Object Lock a PUT, CopyObject, or multipart-initiation request carries, with what orders it against the stored
/// state of the addressed version.
pub struct ReplicatedObjectLock {
    /// The state stored on the addressed version; meaningful only for a replica, callers pass an empty state otherwise.
    pub stored: ObjectLockState,
    pub replica_trusted: bool,
    pub lock: PutObjectLock,
    pub source_retention_timestamp: Timestamp,
    pub source_legal_hold_timestamp: Timestamp,
}

impl ReplicatedObjectLock {
// applyReplicatedObjectLock writes the retention and legal-hold decision into
    // metadata. A request that is not an actual trusted replica -- a normal user write, or a trusted
    // peer that carried the replication marker without REPLICA status -- takes
    // ordinary write semantics: a validated value is applied and stamped now, and a
    // missing value is left as is. Only an actual replica update is ordered against
    // the state already stored on the addressed version, so a stale value cannot
    // overwrite a newer one and a full retransmit cannot roll a destination back.
    // Only the two Object Lock keys and their reserved ordering
    // timestamps are touched; any encryption-metadata reconciliation stays with the
    // caller.
    pub fn apply_to(&self, metadata: &mut HashMap<String, String>) {
        self.apply_retention(metadata);
        self.apply_legal_hold(metadata);
    }

fn apply_retention(&self, metadata: &mut HashMap<String, String>) {
        if !self.replica_trusted {
            // Ordinary write semantics: apply a validated retention and stamp it now;
            // a missing value carries no instruction, so leave the metadata as it is.
            if self.lock.mode.valid() {
                self.put_retention(metadata);
                metadata.insert(retention_timestamp_key(), format_rfc3339_nano(&utc_now()));
            }
        } else if !self.stored.retention_is_older_than(self.source_retention_timestamp) {
            // The stored update is at least as new as this replica's, or the replica
            // carries no ordering timestamp: keep what is stored. This is also how a
            // stale retransmit is rejected.
            self.stored.restore_retention(metadata);
        } else {
            // The replica update wins. A removal carries no value but still records
            // the source timestamp that orders it.
            if self.lock.mode.valid() {
                self.put_retention(metadata);
            }
            metadata.insert(retention_timestamp_key(), format_rfc3339_nano(&self.source_retention_timestamp));
        }
    }

fn put_retention(&self, metadata: &mut HashMap<String, String>) {
        metadata.insert(mode_key(), self.lock.mode.to_string());
        metadata.insert(retain_until_key(), amztime::iso8601_format(self.lock.retain_until.time.unwrap_or_else(go_zero_time)));
    }

// Legal hold has no removal in S3: an explicitly empty header is already
    // rejected as an invalid status, so the only value-less shape that gets here
    // is an absent one, which conveys no legal-hold change. Only a valid status
    // can win.
    fn apply_legal_hold(&self, metadata: &mut HashMap<String, String>) {
        let status = &self.lock.legal_hold.status;
        if !self.replica_trusted {
            if status.valid() {
                metadata.insert(legal_hold_key(), status.to_string());
                metadata.insert(legal_hold_timestamp_key(), format_rfc3339_nano(&utc_now()));
            }
        } else if status.valid() && self.stored.legal_hold_is_older_than(self.source_legal_hold_timestamp) {
            metadata.insert(legal_hold_key(), status.to_string());
            metadata.insert(legal_hold_timestamp_key(), format_rfc3339_nano(&self.source_legal_hold_timestamp));
        } else {
            self.stored.restore_legal_hold(metadata);
        }
    }
}
