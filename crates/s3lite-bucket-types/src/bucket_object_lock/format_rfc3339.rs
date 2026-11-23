use s3lite_time::Timestamp;
use chrono::SecondsFormat;
use s3lite_ports::cmd::{GetObjectInfoFn, ObjectLockState};
use anyhow::Result;
use crate::cmd::{
    replica_stored_object_info, stored_object_lock_state,
};
use s3lite_ctx::Ctx;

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
