//! The parts of replication that need no running job: how a listed object becomes an object of this cluster, which
//! permissions a pull and a push exercise per version, the Object Lock a pull writes, and the notification of the end.
use crate::common::{Env, Plan, REMOTE_ACCESS};
use s3lite_batch::batch_authz::BatchAuthzRequest;
use s3lite_batch::batch_handlers::{
    CopiedLock, PullWrite, batch_pull_object_lock, notify_endpoint, pull_authz_requests,
    to_object_info,
};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_replicate::{BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BatchJobReplicateV1};
use s3lite_bucket_rules::domain::bucket_rules::versioning;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BucketConfigUpdates, OBJECT_LOCK_CONFIG, document, repl};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::{ObjectInfo, endpoint, env};
use s3lite_types::domain::types::batch_job_common_types::BatchJobNotification;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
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
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_services::s3_client as s3c;
use s3lite_services::cmd::batch_handlers::replication_run::RemoteEndpoint;
use crate::memory_s3::FailRule;
use std::collections::HashMap;

fn actions_of(requests: &[BatchAuthzRequest]) -> Vec<policy::Action> {
    requests.iter().map(|request| request.action).collect()
}

fn listed(key: &str) -> s3c::ObjectInfo {
    s3c::ObjectInfo { key: key.into(), e_tag: "etag".into(), size: 12, content_type: "text/plain".into(), version_id: "v1".into(), is_latest: true, storage_class: "STANDARD".into(), ..Default::default() }
}

#[test]
fn a_listed_object_becomes_an_object_with_its_metadata_tags_and_storage_class() {
    let mut info = listed("dir/key");
    info.metadata.insert("Content-Encoding".into(), vec!["gzip".into()]);
    info.metadata.insert("X-Amz-Meta-Color".into(), vec!["blue".into(), "ignored".into()]);
    info.user_metadata.insert("shape".into(), "round".into());
    info.user_tags = HashMap::from([("team".to_string(), "blue".to_string())]);
    info.replication_status = "COMPLETED".into();
    let object = to_object_info("bucket", "dir/key", info);
    assert_eq!((object.bucket.as_str(), object.name.as_str(), object.size, object.version_id.as_str()), ("bucket", "dir/key", 12, "v1"));
    assert_eq!(object.content_encoding, "gzip");
    assert_eq!(object.user_defined["X-Amz-Meta-Color"], "blue");
    assert_eq!(object.user_defined["shape"], "round");
    assert_eq!(object.user_defined["x-amz-storage-class"], "STANDARD");
    assert_eq!(object.user_tags, "team=blue");
    assert_eq!(object.replication_status_internal, "COMPLETED");
    assert!(object.is_latest && !object.delete_marker);

    let marker = to_object_info("bucket", "gone", s3c::ObjectInfo { key: "gone".into(), is_delete_marker: true, ..Default::default() });
    assert!(marker.delete_marker && marker.content_encoding.is_empty() && marker.user_tags.is_empty());
}

#[test]
fn a_pull_asks_for_the_write_and_for_what_it_copies_along() {
    let plain = HashMap::new();
    let write = PullWrite { bucket: "dest", object: "key", version_id: "", keeps_version: false, user_defined: &plain, copied_lock: CopiedLock::default() };
    let requests = pull_authz_requests(&write);
    assert_eq!(actions_of(&requests), vec![policy::PUT_OBJECT_ACTION]);
    assert!(requests[0].tags_unknown && requests[0].values.is_empty());

    let mut tagged = HashMap::new();
    tagged.insert("X-Amz-Tagging".to_string(), "team=blue&env=prod".to_string());
    tagged.insert("x-amz-object-lock-mode".to_string(), "GOVERNANCE".to_string());
    tagged.insert("x-amz-object-lock-retain-until-date".to_string(), "2099-01-01T00:00:00Z".to_string());
    tagged.insert("x-amz-object-lock-legal-hold".to_string(), "ON".to_string());
    let lock = CopiedLock { retention: true, legal_hold: true };
    let write = PullWrite { bucket: "dest", object: "key", version_id: "v1", keeps_version: true, user_defined: &tagged, copied_lock: lock };
    let requests = pull_authz_requests(&write);
    assert_eq!(
        actions_of(&requests),
        vec![policy::PUT_OBJECT_ACTION, policy::REPLICATE_OBJECT_ACTION, policy::PUT_OBJECT_TAGGING_ACTION, policy::PUT_OBJECT_RETENTION_ACTION, policy::PUT_OBJECT_LEGAL_HOLD_ACTION]
    );
    let values = &requests[0].values;
    assert_eq!(values["object-lock-mode"], vec!["GOVERNANCE".to_string()]);
    assert_eq!(values["object-lock-legal-hold"], vec!["ON".to_string()]);
    assert_eq!(values["RequestObjectTag/team"], vec!["blue".to_string()]);
    assert_eq!(values["RequestObjectTag/env"], vec!["prod".to_string()]);
    assert_eq!(requests[0].version_id, "v1");
}

#[test]
fn a_pull_asks_for_no_values_of_tags_that_do_not_parse() {
    // tags that do not parse add the tagging permission but no values; an empty tag header adds neither
    let mut broken = HashMap::new();
    broken.insert("X-Amz-Tagging".to_string(), "%%%".to_string());
    let write = PullWrite { bucket: "dest", object: "key", version_id: "", keeps_version: false, user_defined: &broken, copied_lock: CopiedLock::default() };
    let requests = pull_authz_requests(&write);
    assert_eq!(actions_of(&requests), vec![policy::PUT_OBJECT_ACTION, policy::PUT_OBJECT_TAGGING_ACTION]);
    assert!(!requests[0].values.contains_key("RequestObjectTagKeys"));
    let mut empty = HashMap::new();
    empty.insert("X-Amz-Tagging".to_string(), String::new());
    let write = PullWrite { bucket: "dest", object: "key", version_id: "", keeps_version: false, user_defined: &empty, copied_lock: CopiedLock::default() };
    assert_eq!(actions_of(&pull_authz_requests(&write)), vec![policy::PUT_OBJECT_ACTION]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_asks_for_reads_of_the_version_its_tags_and_its_lock() {
    let env = Env::start("repl-push-authz").await;
    let definition = Plan::push(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "local", "remote").definition(&env);
    let plain = ObjectInfo { name: "key".into(), ..Default::default() };
    let requests = definition.push_authz_requests(&plain);
    assert_eq!(actions_of(&requests), vec![policy::GET_OBJECT_ACTION, policy::GET_OBJECT_VERSION_ACTION]);
    assert_eq!((requests[0].bucket.as_str(), requests[0].object.as_str(), requests[0].version_id.as_str()), ("local", "key", NULL_VERSION_ID));

    let mut locked = ObjectInfo { name: "key".into(), version_id: "v1".into(), user_tags: "a=b".into(), ..Default::default() };
    locked.user_defined.insert("X-Amz-Object-Lock-Mode".into(), "GOVERNANCE".into());
    locked.user_defined.insert("x-amz-object-lock-legal-hold".into(), "ON".into());
    let requests = definition.push_authz_requests(&locked);
    assert_eq!(
        actions_of(&requests),
        vec![
            policy::GET_OBJECT_ACTION,
            policy::GET_OBJECT_VERSION_ACTION,
            policy::GET_OBJECT_TAGGING_ACTION,
            policy::GET_OBJECT_VERSION_TAGGING_ACTION,
            policy::GET_OBJECT_RETENTION_ACTION,
            policy::GET_OBJECT_LEGAL_HOLD_ACTION
        ]
    );
    assert_eq!((requests[0].version_id.as_str(), requests[0].tags.as_str()), ("v1", "a=b"));

    let mut dated = ObjectInfo { name: "key".into(), ..Default::default() };
    dated.user_defined.insert("x-amz-object-lock-retain-until-date".into(), "2099-01-01T00:00:00Z".into());
    assert!(actions_of(&definition.push_authz_requests(&dated)).contains(&policy::GET_OBJECT_RETENTION_ACTION));
}

async fn lock_bucket_with_default_retention(env: &Env, bucket: &str, days: u32) {
    env.local_bucket(bucket, true, true).await;
    let document = format!(
        "<ObjectLockConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>{days}</Days></DefaultRetention></Rule></ObjectLockConfiguration>"
    );
    let sys = env.server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), bucket, OBJECT_LOCK_CONFIG, document.into_bytes()).await.expect("lock configuration");
}

fn lock_metadata(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn outside_a_bucket_with_object_lock_the_lock_headers_of_the_source_are_dropped() {
    let env = Env::start("repl-lock-none").await;
    env.local_bucket("plain", false, false).await;
    let mut metadata = lock_metadata(&[("X-Amz-Object-Lock-Mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2099-01-01T00:00:00Z"), ("content-type", "text/plain")]);
    let copied = batch_pull_object_lock(&env.server.app.buckets, "plain", &mut metadata).await.unwrap();
    assert!(!copied.retention && !copied.legal_hold);
    assert_eq!(metadata.len(), 1, "only the other metadata stays: {metadata:?}");
    let copied = batch_pull_object_lock(&env.server.app.buckets, "missing", &mut lock_metadata(&[])).await.unwrap();
    assert!(!copied.retention && !copied.legal_hold, "a bucket that does not exist has no lock to copy into");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_bucket_with_object_lock_the_copied_retention_and_hold_are_written_in_the_destination_form() {
    let env = Env::start("repl-lock-copy").await;
    env.local_bucket("locked", true, true).await;
    let mut metadata = lock_metadata(&[
        ("X-Amz-Object-Lock-Mode", "GOVERNANCE"),
        ("x-amz-object-lock-retain-until-date", "2099-01-01T00:00:00Z"),
        ("X-Amz-Object-Lock-Legal-Hold", "ON"),
    ]);
    let copied = batch_pull_object_lock(&env.server.app.buckets, "locked", &mut metadata).await.unwrap();
    assert!(copied.retention && copied.legal_hold);
    assert_eq!(metadata["x-amz-object-lock-mode"], "GOVERNANCE");
    assert!(metadata["x-amz-object-lock-retain-until-date"].starts_with("2099-01-01T00:00:00"));
    assert_eq!(metadata["x-amz-object-lock-legal-hold"], "ON");

    let mut expired = lock_metadata(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2001-01-01T00:00:00Z")]);
    let copied = batch_pull_object_lock(&env.server.app.buckets, "locked", &mut expired).await.unwrap();
    assert!(copied.retention, "a retention that has expired is copied as it is");

    let mut invalid_mode = lock_metadata(&[("x-amz-object-lock-mode", "SIDEWAYS"), ("x-amz-object-lock-retain-until-date", "2099-01-01T00:00:00Z")]);
    assert!(batch_pull_object_lock(&env.server.app.buckets, "locked", &mut invalid_mode).await.is_err());
    let mut invalid_hold = lock_metadata(&[("x-amz-object-lock-legal-hold", "MAYBE")]);
    assert!(batch_pull_object_lock(&env.server.app.buckets, "locked", &mut invalid_hold).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_without_retention_takes_the_default_retention_of_the_bucket() {
    let env = Env::start("repl-lock-default").await;
    lock_bucket_with_default_retention(&env, "with-default", 2).await;
    env.local_bucket("without-default", true, true).await;
    let mut metadata = lock_metadata(&[]);
    let copied = batch_pull_object_lock(&env.server.app.buckets, "with-default", &mut metadata).await.unwrap();
    assert!(!copied.retention && !copied.legal_hold);
    assert_eq!(metadata["x-amz-object-lock-mode"], "GOVERNANCE");
    assert!(metadata.contains_key("x-amz-object-lock-retain-until-date"));

    let mut untouched = lock_metadata(&[]);
    batch_pull_object_lock(&env.server.app.buckets, "without-default", &mut untouched).await.unwrap();
    assert!(untouched.is_empty());
}

async fn hook_env() -> (Env, String) {
    let env = Env::start("repl-notify").await;
    env.remote.make_bucket("hooks", false);
    let endpoint = format!("{}/hooks/job", env.remote.endpoint());
    (env, endpoint)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_end_of_a_job_is_posted_to_the_notification_endpoint_with_its_token() {
    let (env, endpoint) = hook_env().await;
    let repl = &env.server.app.repl;
    let info = BatchJobInfo { job_id: "job-1".into(), objects: 3, bucket: "hidden".into(), ..Default::default() };
    notify_endpoint(repl, &Ctx::background(), &info, &endpoint, "secret-token").await.unwrap();
    notify_endpoint(repl, &Ctx::background(), &info, &endpoint, "").await.unwrap();
    let posts = env.remote.requests_of("POST", "hooks/job");
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].header("authorization"), Some("secret-token"));
    assert_eq!(posts[0].header("content-type"), Some("application/json"));
    assert_eq!(posts[1].header("authorization"), None);
    let body: serde_json::Value = serde_json::from_slice(&posts[0].body).unwrap();
    assert_eq!(body["jobID"], "job-1");
    assert_eq!(body["objects"], 3);
    assert!(body.get("Bucket").is_none(), "the cursor is not part of the notification");

    let mut definition = BatchJobReplicateV1::default();
    definition.flags.notify = BatchJobNotification { endpoint: endpoint.clone(), token: "t".into(), ..Default::default() };
    definition.notify(repl, &Ctx::background(), &info).await.unwrap();
    assert_eq!(env.remote.requests_of("POST", "hooks/job").len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notification_that_nobody_takes_is_an_error_and_an_empty_endpoint_sends_nothing() {
    let (env, endpoint) = hook_env().await;
    let repl = &env.server.app.repl;
    let info = BatchJobInfo::default();
    notify_endpoint(repl, &Ctx::background(), &info, "", "token").await.unwrap();
    assert!(env.remote.requests().is_empty());
    env.remote.fail(FailRule::new("POST", "hooks/job", 500, "InternalError"));
    let refused = notify_endpoint(repl, &Ctx::background(), &info, &endpoint, "").await.unwrap_err();
    assert!(refused.to_string().contains("500"), "{refused}");
    let unreachable = notify_endpoint(repl, &Ctx::background(), &info, "http://127.0.0.1:1/hook", "").await;
    assert!(unreachable.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_for_the_remote_end_signs_with_the_credentials_of_the_job() {
    let env = Env::start("repl-connect").await;
    env.remote.make_bucket("remote", true);
    let definition = Plan::pull(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "remote", "local").definition(&env);
    let core = definition.connect(RemoteEndpoint::of_source(&definition.source), &env.server.app.repl, "job-7").unwrap();
    core.get_bucket_versioning(&Ctx::background(), "remote").await.unwrap();
    // the client looks up the region of the bucket first, then asks for the versioning
    let requests = env.remote.requests_of("GET", "remote");
    let versioning = requests.iter().find(|request| request.has_query("versioning")).expect("the versioning request");
    assert!(versioning.header("authorization").unwrap().contains(REMOTE_ACCESS));

    let mut bad = definition.clone();
    bad.source.endpoint = "http://remote.example:notaport/".into();
    assert!(bad.connect(RemoteEndpoint::of_source(&bad.source), &env.server.app.repl, "job-8").is_err());
}
