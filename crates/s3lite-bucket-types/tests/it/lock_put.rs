use s3lite_bucket_types::{ObjectLockStateOps, compare_lock_revision, older_than};
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::{GetObjectInfoFn, ObjectLockState, TransitionOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{MethodNotAllowed, ObjectInfo, ObjectLocked, ObjectNotFound, StorageError, VersionNotFound};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

mod lock_value_ordering;
mod version_overwrite_holds;
mod replica_writes_and_lock_reads;

const OLD_REVISION: &str = "2025-01-01T00:00:00Z";
const CURRENT_REVISION: &str = "2025-02-01T00:00:00Z";
const NEW_REVISION: &str = "2025-03-01T00:00:00Z";
const CURRENT_DEADLINE: &str = "2027-01-01T00:00:00Z";
const INCOMING_DEADLINE: &str = "2028-01-01T00:00:00Z";

fn lock_metadata(state: ObjectLockState) -> HashMap<String, String> {
    let mut metadata = to_pool_obj_info(state).obj_info.user_defined;
    metadata.retain(|_, value| !value.is_empty());
    metadata.insert("x-amz-meta-unrelated".to_string(), "preserve this".to_string());
    metadata
}

struct BucketLock(bool);

#[async_trait::async_trait]
impl s3lite_bucket_types::BucketObjectLockQueries for BucketLock {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<objectlock::Retention> {
        assert_eq!(bucket, "bucket");
        Ok(objectlock::Retention { lock_enabled: self.0, ..Default::default() })
    }
}

fn lock_state(
    mode: &str,
    retain_until: &str,
    retention_timestamp: &str,
    legal_hold: &str,
    legal_hold_timestamp: &str,
) -> s3lite_ports::cmd::engine_vocab::ObjectLockState {
    s3lite_ports::cmd::engine_vocab::ObjectLockState {
        mode: mode.into(),
        retain_until: retain_until.into(),
        retention_timestamp: retention_timestamp.into(),
        legal_hold: legal_hold.into(),
        legal_hold_timestamp: legal_hold_timestamp.into(),
    }
}

fn to_pool_obj_info(state: s3lite_ports::cmd::engine_vocab::ObjectLockState) -> s3lite_bucket_types::PoolObjInfo {
    let user_defined = HashMap::from([
        (s3lite_bucket_types::mode_key(), state.mode),
        (s3lite_bucket_types::retain_until_key(), state.retain_until),
        (s3lite_bucket_types::retention_timestamp_key(), state.retention_timestamp),
        (s3lite_bucket_types::legal_hold_key(), state.legal_hold),
        (s3lite_bucket_types::legal_hold_timestamp_key(), state.legal_hold_timestamp),
    ]);
    s3lite_bucket_types::PoolObjInfo {
        obj_info: ObjectInfo {
            user_defined,
            ..Default::default()
        },
        ..Default::default()
    }
}


/// Whether this process is the child that has the unusable clock address; the parent runs the named test in one.
fn in_child_with_an_unusable_clock(test: &str) -> bool {
    const CHILD: &str = "S3LITE_BUCKET_TYPES_CLOCK_CASE";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .env("S3LITE_NTP_SERVER", "127.0.0.1:invalid-port")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    false
}

#[test]
fn retention_is_conservative_when_configured_clock_address_cannot_be_parsed() {
    if !in_child_with_an_unusable_clock("lock_put::retention_is_conservative_when_configured_clock_address_cannot_be_parsed") {
        return;
    }

    let ctx = Ctx::background();
    assert!(s3lite_bucket_types::clock_now(&ctx).is_none());
    let retention = objectlock::ObjectRetention {
        mode: objectlock::RET_COMPLIANCE.clone(),
        retain_until_date: objectlock::RetentionDate { time: Some(s3lite_bucket_types::wire_zero_time()) },
        ..Default::default()
    };
    assert!(s3lite_bucket_types::retention_protects(&ctx, &retention));
    let stored = lock_state("COMPLIANCE", "2000-01-01T00:00:00Z", "", "", "");
    assert!(stored.compliance_would_weaken(&ObjectLockState::default()));
    let current = to_pool_obj_info(stored);
    let removal = to_pool_obj_info(lock_state("", "", "2025-01-01T00:00:00Z", "", ""));
    let selected = s3lite_bucket_types::reduce_pool_lock_state(&[removal, current], &s3lite_bucket_types::stored_object_lock_state);
    assert_eq!(selected.mode, "COMPLIANCE");
}
