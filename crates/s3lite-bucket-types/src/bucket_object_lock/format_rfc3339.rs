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

// t.Format(time.RFC3339Nano)
pub fn format_rfc3339_nano(timestamp: &Timestamp) -> String {
    timestamp.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

// replicaStoredLock reads the Object Lock state stored on the addressed version
// so a trusted replica write can order its update against it. A missing object
// or version yields an empty state, which is correct for the first write of a
// version; any other read error is returned so the caller fails the write rather
// than ordering an incoming update against lock state it merely failed to read
// (an older incoming value must not win over a newer stored one just because the
// read timed out).
pub async fn replica_stored_lock(ctx: &Ctx, get_object_info: &GetObjectInfoFn, bucket: &str, object: &str, version_id: &str) -> Result<ObjectLockState> {
    let object_info = replica_stored_object_info(ctx, get_object_info, bucket, object, version_id).await?;
    Ok(stored_object_lock_state(&object_info.user_defined))
}
