//! The failed objects a node saved are healed from the file, and a resync decides per target whether a version is replicated
//! again.
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::replication::target_reset_header;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::cmd::mod_time;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_erasure::cmd::TIME_SENTINEL;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_replication::bucket_replication::{MustReplicateOptions, must_replicate, resync_target, schedule_replication};
use s3lite_replication::bucket_replication_utils::MRFReplicateEntry;
use s3lite_replication::replication_ports::ReplicationSlots;
use super::repl_bed::{Replication, SOURCE};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

const ARN: &str = "arn:minio:replication::target-id:dst";

fn version(mod_time: Timestamp, user_defined: &[(String, &str)]) -> ObjectInfo {
    ObjectInfo { bucket: SOURCE.to_string(), name: "object".to_string(), mod_time, user_defined: user_defined.iter().map(|(key, value)| (key.clone(), value.to_string())).collect(), ..Default::default() }
}

#[test]
fn a_resync_replicates_a_version_the_target_lacks_or_one_that_a_new_reset_covers_and_nothing_else() {
    let now = Timestamp::now();
    let (before, after) = (now + Duration::from_secs(3600), now - Duration::from_secs(3600));
    let status = |text: &str| replication::StatusType(text.to_string());
    let replicate = |oi: &ObjectInfo, reset_id: &str, reset_before: Timestamp, tgt: &str| resync_target(oi, ARN, reset_id, reset_before, &status(tgt)).replicate;

    // the version was never replicated
    let fresh = version(now, &[]);
    assert!(replicate(&fresh, "", before, ""), "nothing is known of the target: replicate");
    assert!(!replicate(&fresh, "", before, "PENDING"), "a status is known: left alone");
    assert!(replicate(&fresh, "reset-1", before, "FAILED"), "a reset that covers the version replicates it");
    assert!(!replicate(&fresh, "reset-1", after, "FAILED"), "a version newer than the reset is left alone");

    // the version carries the reset it was replicated by, under the name of its target or the old name
    let stamp = |reset_id: &str| format!("Mon, 02 Jan 2006 15:04:05 GMT;{reset_id}");
    for name in [target_reset_header(ARN), xhttp::SRV_REPLICATION_RESET_STATUS.to_string()] {
        let replicated = version(now, &[(name.clone(), stamp("reset-1").as_str())]);
        assert!(!replicate(&replicated, "", before, ""), "{name}: no reset in progress");
        assert!(!replicate(&replicated, "reset-1", *TIME_SENTINEL, ""), "{name}: a reset without a date");
        assert!(!replicate(&replicated, "reset-1", before, "COMPLETED"), "{name}: the same reset, replicated already");
        assert!(!replicate(&replicated, "reset-1", before, "FAILED"), "{name}: the same reset, not completed: left to the heal");
        assert!(replicate(&replicated, "reset-2", before, "COMPLETED"), "{name}: a new reset covers the version");
        assert!(!replicate(&replicated, "reset-2", after, "COMPLETED"), "{name}: a new reset that is older than the version");
    }
    let malformed = version(now, &[(target_reset_header(ARN), "no separator")]);
    assert!(!replicate(&malformed, "reset-1", before, ""), "a stamp that does not parse is left alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_failed_objects_a_node_saved_are_healed_from_its_file_and_an_object_that_is_gone_is_skipped() {
    let bed = Replication::start("repl-mrf-heal").await;
    bed.remote.fail_always("PUT", "/dst/failed", 403, "AccessDenied");
    let info = bed.put("failed", b"data").await;
    let options = MustReplicateOptions { op_type: replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    let decision = must_replicate(bed.server.app, &Ctx::background(), SOURCE, "failed", options).await;
    schedule_replication(bed.server.app, &Ctx::background(), info.clone(), decision, replication::OBJECT_REPLICATION_TYPE).await;
    bed.wait_for_status("failed", "FAILED").await;
    bed.remote.clear_failures();
    let pool = bed.server.app.repl.pool_now().expect("the replication pool");
    let ctx = Ctx::background();
    let entry = |object: &str, version_id: &str| (version_id.to_string(), MRFReplicateEntry { bucket: SOURCE.to_string(), object: object.to_string(), sz: 4, ..Default::default() });
    let entries: HashMap<String, MRFReplicateEntry> = HashMap::from([entry("failed", &info.version_id), entry("gone", "00000000-0000-4000-8000-0000000000aa")]);

    pool.save_mrf_entries(&ctx, &entries).await;
    pool.queue_mrf_heal().await.expect("the file is read");
    for _ in 0..400 {
        if bed.remote.latest("failed").is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(bed.remote.latest("failed").expect("the object was healed").data, b"data");
    assert!(bed.remote.latest("gone").is_none(), "an object that is not there is not replicated");
    assert!(pool.load_mrf().await.expect("no file is no failure").entries.is_empty(), "the file is deleted once it is read");
}
