//! A pull into a bucket with Object Lock: the lock a pulled version carries, and a locked version a pull must not replace.
use crate::common::{Env, Plan, entry_of, report, run, version};
use s3lite_batch::batch_replicate::{BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BatchJobReplicateResourceType};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BucketConfigUpdates, OBJECT_LOCK_CONFIG, document};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::env;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::memory_s3::ObjectSpec;
use std::collections::HashMap;

const REMOTE_TYPE: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_REMOTE;

async fn locked_pair(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("dest", true, true).await;
    env.remote.make_bucket("src", true);
    env
}

fn retention(mode: &str, until: &str) -> HashMap<String, String> {
    HashMap::from([("x-amz-object-lock-mode".to_string(), mode.to_string()), ("x-amz-object-lock-retain-until-date".to_string(), until.to_string())])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_retention_and_the_hold_of_a_pulled_version_are_kept() {
    let env = locked_pair("locked-copy").await;
    env.remote.put(
        "src",
        "a",
        ObjectSpec::new(b"locked data")
            .version(&version(1))
            .header("x-amz-object-lock-mode", "GOVERNANCE")
            .header("x-amz-object-lock-retain-until-date", "2099-01-01T00:00:00Z")
            .header("x-amz-object-lock-legal-hold", "ON"),
    );
    env.remote.put("src", "plain", ObjectSpec::new(b"plain").version(&version(2)));
    run(&env, "locked-copy", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let outcome = report(&env, "locked-copy");
    assert_eq!((outcome.objects, outcome.objects_failed), (2, 0), "{outcome:?}");
    let copied = env.local_info("dest", "a").await.unwrap();
    assert_eq!(entry_of(&copied, "x-amz-object-lock-mode").as_deref(), Some("GOVERNANCE"));
    assert_eq!(entry_of(&copied, "x-amz-object-lock-legal-hold").as_deref(), Some("ON"));
    assert!(entry_of(&copied, "x-amz-object-lock-retain-until-date").is_some_and(|until| until.starts_with("2099-01-01")));
    let plain = env.local_info("dest", "plain").await.unwrap();
    assert!(entry_of(&plain, "x-amz-object-lock-mode").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_version_of_the_target_is_left_as_it_is_and_counted_as_skipped() {
    let env = locked_pair("locked-skip").await;
    let held = ObjectOptions { version_id: version(1), versioned: true, user_defined: retention("COMPLIANCE", "2099-01-01T00:00:00Z"), ..Default::default() };
    env.server.put_object_with("dest", "a", b"original", held).await;
    env.remote.put("src", "a", ObjectSpec::new(b"replacement").version(&version(1)));
    env.remote.put("src", "b", ObjectSpec::new(b"free").version(&version(2)));
    run(&env, "locked-skip", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let outcome = report(&env, "locked-skip");
    assert_eq!(outcome.versions_skipped_locked, 1, "{outcome:?}");
    assert_eq!(outcome.objects_failed, 0);
    assert!(outcome.complete);
    assert_eq!(env.local_body("dest", "a").await, b"original");
    assert_eq!(env.local_body("dest", "b").await, b"free");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_without_a_lock_takes_the_default_retention_of_the_bucket() {
    let env = locked_pair("locked-default").await;
    let document = "<ObjectLockConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>3</Days></DefaultRetention></Rule></ObjectLockConfiguration>";
    let sys = env.server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&s3lite_ctx::Ctx::background(), "dest", OBJECT_LOCK_CONFIG, document.as_bytes().to_vec()).await.unwrap();
    env.remote.put("src", "a", ObjectSpec::new(b"data").version(&version(1)));
    run(&env, "locked-default", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let copied = env.local_info("dest", "a").await.unwrap();
    assert_eq!(entry_of(&copied, "x-amz-object-lock-mode").as_deref(), Some("GOVERNANCE"));
    assert!(entry_of(&copied, "x-amz-object-lock-retain-until-date").is_some());
}
