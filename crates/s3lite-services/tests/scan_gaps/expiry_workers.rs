//! What an expiry worker does with the expiry of all versions of a key: it removes them, it reports what it could not remove,
//! and it leaves a key with a version in a tier alone.
use s3lite_config::internal::config;
use s3lite_config::internal::config::drive;
use s3lite_ilm::ExpiryState;
use s3lite_ilm::bucket_lifecycle::new_expiry_state;
use s3lite_logger::internal::logger::message::audit;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{BucketConfigRules, ILM_INCOMPLETE_TIER_UNSUPPORTED};
use s3lite_service_core::cmd::hub_ports::TransitionStateHandle;
use s3lite_service_core::internal::event;
use s3lite_types::cmd::{ObjectInfo, TransitionedObject};
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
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
use crate::support::{
    BUCKET, audited_until, enable_versioning, eventually, metadata_of, put_at, set_lifecycle,
    transition_to_warm, warm_tier,
};
use s3lite_logger::internal::logger::LogSink;
use s3lite_ctx::Ctx;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

const DELETE_ALL: &str = "<Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule>";

async fn versioned_bucket(server: &TestServer) {
    server.make_bucket(BUCKET).await;
    enable_versioning(server, BUCKET).await;
}

fn workers_of(server: &TestServer) -> Arc<ExpiryState> {
    new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app)
}

/// The expiry of all versions the lifecycle of the bucket decides on for the latest version of the key.
async fn delete_all_task(server: &TestServer, object: &str) -> (ObjectInfo, lifecycle::Event) {
    let info = server.objects().get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("the latest version");
    let (config, _) = metadata_of(server).get_lifecycle_config(BUCKET).await.expect("lifecycle");
    let event = config.evaluate(&info.to_lifecycle_opts());
    assert_eq!(event.action, lifecycle::DELETE_ALL_VERSIONS_ACTION, "the latest version is old enough");
    (info, event)
}

async fn version_exists(server: &TestServer, object: &str, version: &str) -> bool {
    server.objects().get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions { version_id: version.to_string(), ..Default::default() }).await.is_ok()
}

fn incomplete(server: &TestServer) -> i64 {
    server.app.ilm.ilm_incomplete.snapshot().values().sum()
}

/// Whether none of the versions is left under the key.
async fn none_left(server: &TestServer, key: &str, versions: &[ObjectInfo]) -> bool {
    for version in versions {
        if version_exists(server, key, &version.version_id).await {
            return false;
        }
    }
    true
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_all_versions_removes_every_version_of_the_key_and_no_other_key() {
    let server = TestServer::start("gaps-expire-all").await;
    versioned_bucket(&server).await;
    let versions = [put_at(&server, BUCKET, "doc", 20, b"first").await, put_at(&server, BUCKET, "doc", 15, b"second").await, put_at(&server, BUCKET, "doc", 10, b"third").await];
    let neighbour = put_at(&server, BUCKET, "doc2", 10, b"neighbour").await;
    set_lifecycle(&server, BUCKET, DELETE_ALL).await;
    let (info, event) = delete_all_task(&server, "doc").await;
    let state = workers_of(&server);

    state.enqueue_by_days(info, event, LC_EVENT_SRC_SCANNER);

    eventually("every version of the key is gone", async || none_left(&server, "doc", &versions).await).await;
    assert!(version_exists(&server, "doc2", &neighbour.version_id).await, "the key next to it is another key");
    assert_eq!(incomplete(&server), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_all_versions_of_a_key_that_is_gone_removes_nothing_and_reports_nothing() {
    let server = TestServer::start("gaps-expire-all-gone").await;
    versioned_bucket(&server).await;
    set_lifecycle(&server, BUCKET, DELETE_ALL).await;
    let state = workers_of(&server);
    let gone = ObjectInfo { bucket: BUCKET.into(), name: "never-existed".into(), ..Default::default() };

    state.enqueue_by_days(gone, lifecycle::Event { action: lifecycle::DELETE_ALL_VERSIONS_ACTION, ..Default::default() }, LC_EVENT_SRC_SCANNER);

    eventually("the queue drained", async || state.pending_tasks() == 0).await;
    assert_eq!(state.stats.missed_tasks(), 0);
    assert_eq!(incomplete(&server), 0, "a key without versions is no failure");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_all_versions_of_a_key_with_a_version_in_a_tier_is_refused_and_counted() {
    let server = TestServer::start("gaps-expire-all-tier").await;
    versioned_bucket(&server).await;
    let _store = warm_tier(&server);
    let tiered = put_at(&server, BUCKET, "mixed", 20, b"tiered first").await;
    transition_to_warm(&server, &tiered).await;
    let latest = put_at(&server, BUCKET, "mixed", 15, b"latest").await;
    set_lifecycle(&server, BUCKET, DELETE_ALL).await;
    let (info, event) = delete_all_task(&server, "mixed").await;
    let state = workers_of(&server);
    let refused_before = server.app.ilm.ilm_incomplete.snapshot()[ILM_INCOMPLETE_TIER_UNSUPPORTED];

    state.enqueue_by_days(info, event, LC_EVENT_SRC_SCANNER);

    eventually("the refusal is counted", async || server.app.ilm.ilm_incomplete.snapshot()[ILM_INCOMPLETE_TIER_UNSUPPORTED] > refused_before).await;
    assert!(version_exists(&server, "mixed", &tiered.version_id).await && version_exists(&server, "mixed", &latest.version_id).await, "nothing was removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_all_versions_that_stops_after_it_removed_some_is_audited_as_partial() {
    let (server, faults) = TestServer::start_faulty("gaps-expire-all-partial").await;
    versioned_bucket(&server).await;
    let versions = [put_at(&server, BUCKET, "long", 20, b"first").await, put_at(&server, BUCKET, "long", 15, b"second").await, put_at(&server, BUCKET, "long", 10, b"third").await];
    set_lifecycle(&server, BUCKET, DELETE_ALL).await;
    let (info, event) = delete_all_task(&server, "long").await;
    let state = workers_of(&server);
    // the first version goes, the drives refuse the next one
    for drive in 0..4 {
        faults.inject(Rule::failing(Op::DeleteVersion, drive).after(1));
    }
    let before = incomplete(&server);

    let is_partial = |entry: &s3lite_services::admin_types::logger::audit::Entry| entry.tags.get("ilm-partial").is_some_and(|tag| tag == &serde_json::json!("true"));
    let ((), audit) = audited_until(
        async {
            state.enqueue_by_days(info, event, LC_EVENT_SRC_SCANNER);
            eventually("the partial expiry is counted", async || incomplete(&server) > before).await;
        },
        |entries| entries.iter().any(is_partial),
    )
    .await;

    let partial = audit.iter().find(|entry| is_partial(entry)).expect("a partial expiry is audited");
    assert_eq!(partial.tags["ilm-versions-removed"], serde_json::json!("1"));
    assert_eq!(partial.api.bucket, BUCKET);
    assert!(!partial.error.is_empty());
    faults.clear();
    let mut left = 0;
    for version in &versions {
        left += usize::from(version_exists(&server, "long", &version.version_id).await);
    }
    assert_eq!(left, 2, "one version is removed, the key is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_a_transitioned_object_that_is_not_there_is_dropped_and_is_no_failure() {
    let server = TestServer::start("gaps-expire-tiered-gone").await;
    versioned_bucket(&server).await;
    let state = workers_of(&server);
    let gone = ObjectInfo {
        bucket: BUCKET.into(),
        name: "moved-and-gone".into(),
        transitioned_object: TransitionedObject { status: lifecycle::TRANSITION_COMPLETE.to_string(), tier: "NOSUCH".into(), name: "remote".into(), ..Default::default() },
        ..Default::default()
    };

    state.enqueue_by_days(gone, lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() }, LC_EVENT_SRC_SCANNER);

    eventually("the queue drained", async || state.pending_tasks() == 0).await;
    assert_eq!(state.stats.missed_tasks(), 0);
}
