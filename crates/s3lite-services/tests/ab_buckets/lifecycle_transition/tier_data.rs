use crate::common::*;
use crate::prelude::*;
use crate::common::S3_NAMESPACE;
use futures::TryStreamExt;
use object_store::memory::InMemory;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use crate::lifecycle_transition::object_tier::{audit_of, data, eventually, expire_after_a_day, old_options, read_object, remote_objects, tiered_server, transition_event, transitioned};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restored_copy_of_a_transitioned_object_expires_without_touching_its_tier() {
    let (server, store) = tiered_server("lct-expire-restored").await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    // whether the delete of a restored copy of an object that was never restored succeeds is the object layer's decision; the
    // expiry of a restored copy never reaches for the tier either way
    let _ = expire_transitioned_object(server.app, &ctx(), server.objects(), &info, audit_of(lifecycle::DELETE_RESTORED_ACTION)).await;
    let versioned = ObjectInfo { version_id: "00000000-0000-0000-0000-000000000001".into(), ..info.clone() };
    let _ = expire_transitioned_object(server.app, &ctx(), server.objects(), &versioned, audit_of(lifecycle::DELETE_RESTORED_VERSION_ACTION)).await;
    assert_eq!(remote_objects(&store).await, 1, "the data on the tier is untouched");
}

async fn remove_remote_data(store: &Arc<InMemory>) {
    use object_store::{ObjectStore, ObjectStoreExt};
    let paths: Vec<_> = store.list(None).try_collect::<Vec<_>>().await.unwrap().into_iter().map(|meta| meta.location).collect();
    for path in paths {
        store.delete(&path).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transitioned_object_cannot_be_read_when_the_tier_lost_its_data_or_the_range_is_wrong() {
    let (server, store) = tiered_server("lct-read-fail").await;
    let body = data(100_000);
    transitioned(&server, "cold", &body).await;
    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 10_000_000, end: 10_000_100 };
    assert!(read_object(&server, "cold", Some(beyond)).await.is_err(), "a range beyond the object");
    remove_remote_data(&store).await;
    assert!(read_object(&server, "cold", None).await.is_err(), "the tier no longer has the data");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_expires_a_transitioned_object_with_its_tier_data() {
    let (server, store) = tiered_server("lct-worker-expire").await;
    expire_after_a_day(&server).await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    let state = new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app);
    let event = lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() };
    state.enqueue_by_days(info, event, LC_EVENT_SRC_SCANNER);
    eventually("the object and its data are gone", async || remote_objects(&store).await == 0).await;
    assert!(server.objects().get_object_info(&Ctx::background(), BUCKET, "cold", ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_that_cannot_reach_the_tier_still_succeeds_and_the_free_version_is_cleaned_up_later() {
    let (server, store) = tiered_server("lct-free-version").await;
    expire_after_a_day(&server).await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    let manager = server.app.tiers.tier_config_mgr.concrete_manager();
    let driver = manager.drivercache.write().remove("WARM").unwrap();
    let tier = manager.tiers.write().remove("WARM").unwrap();

    // the local expiry completes; the remote delete fails and is left to the retry of the free version
    expire_transitioned_object(server.app, &Ctx::background(), server.objects(), &info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 1);

    let free = ObjectInfo { bucket: BUCKET.into(), name: "cold".into(), transitioned_object: TransitionedObject { free_version: true, ..info.transitioned_object.clone() }, ..Default::default() };
    let state = new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app);
    state.enqueue_free_version(free.clone());
    eventually("the retry ran", async || state.pending_tasks() == 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(remote_objects(&store).await, 1, "the tier cannot be reached: nothing is removed");

    // the tier is back: the retry removes the data
    manager.drivercache.write().insert("WARM".to_string(), driver);
    manager.tiers.write().insert("WARM".to_string(), tier);
    state.enqueue_free_version(free);
    eventually("the data of the tier is removed", async || remote_objects(&store).await == 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_suspended_bucket_the_remote_data_stays_for_a_numbered_version_and_goes_with_the_null_version() {
    let (server, store) = tiered_server("lct-suspended").await;
    expire_after_a_day(&server).await;
    let numbered = server.put_object_with(BUCKET, "numbered", &data(40_000), old_options(true)).await;
    assert!(!numbered.version_id.is_empty() && numbered.version_id != "null");
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_VERSIONING_CONFIG, versioning_document("Suspended").into_bytes()).await.unwrap();
    let null_version = server.put_object_with(BUCKET, "plain", &data(40_000), ObjectOptions { version_suspended: true, ..old_options(false) }).await;
    for stored in [&numbered, &null_version] {
        transition_object(server.app, &ctx(), server.objects(), stored, new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, transition_event())).await.unwrap();
    }
    assert_eq!(remote_objects(&store).await, 2);
    let info = |name: &'static str, version: &str| {
        let server = &server;
        let version = version.to_string();
        async move { server.objects().get_object_info(&Ctx::background(), BUCKET, name, ObjectOptions { version_id: version, ..Default::default() }).await.unwrap() }
    };
    let numbered_info = info("numbered", &numbered.version_id).await;
    expire_transitioned_object(server.app, &ctx(), server.objects(), &numbered_info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 2, "the numbered version stays behind the delete marker");
    let plain_info = info("plain", "").await;
    expire_transitioned_object(server.app, &ctx(), server.objects(), &plain_info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 1, "the data of the null version is removed");
    let nameless = ObjectInfo { version_id: String::new(), ..numbered_info };
    let _ = expire_transitioned_object(server.app, &ctx(), server.objects(), &nameless, audit_of(lifecycle::DELETE_ACTION)).await;
}
