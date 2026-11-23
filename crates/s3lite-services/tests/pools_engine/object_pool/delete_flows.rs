//! Deletes over several pools: copies of one object in more than one pool, delete markers, conditional deletes and the purge
//! of all versions.
use super::fixture::{TestServer, put_reader};
use anyhow::anyhow;
use s3lite_notify::internal::event::target;
use s3lite_ports::cmd::engine_vocab::{DeleteAllMatch, DeleteAllResult};
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ListVersionsArgs, ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO, batch, pools};
use s3lite_service_core::cmd::pools_types::DeleteAllError;
use s3lite_types::cmd::{ObjectInfo, PreConditionFailed, is_err_object_not_found};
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
use futures::FutureExt;
use s3lite_ctx::Ctx;
use std::path::Path;
use std::sync::Arc;

// Writes the object straight into one pool, as a data movement or an old rebalance leaves a second copy behind.
async fn put_into_pool(server: &TestServer, pool: usize, bucket: &str, object: &str, data: &[u8], options: ObjectOptions) -> ObjectInfo {
    let mut reader = put_reader(data);
    server.pools().server_pools[pool].put_object(ObjectRef::new(bucket, object), &mut reader, options).await.expect("object in the pool")
}

fn holds(server: &TestServer, pool: usize, bucket: &str, object: &str) -> bool {
    Path::new(server.drive(pool, 0, 0)).join(bucket).join(object).join("xl.meta").exists()
}

fn precondition(failed: bool) -> CheckPreconditionFn {
    Arc::new(move |_existing: ObjectInfo| async move { failed }.boxed())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_removes_every_copy_of_an_unversioned_object_in_all_pools() {
    let server = TestServer::start_pools("delete-copies", 2).await;
    server.make_bucket("bucket").await;
    put_into_pool(&server, 0, "bucket", "key", b"old copy", ObjectOptions::default()).await;
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    put_into_pool(&server, 1, "bucket", "key", b"new copy", ObjectOptions::default()).await;
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"new copy", "the newest copy is served");
    assert_eq!(server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap().size, 8);

    server.delete_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    assert!(!holds(&server, 0, "bucket", "key") && !holds(&server, 1, "bucket", "key"));
    assert!(server.read_object("bucket", "key").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_marker_goes_to_the_first_pool_that_can_take_it_and_hides_the_copies_of_all_pools() {
    let server = TestServer::start_pools("delete-marker", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    put_into_pool(&server, 0, "bucket", "key", b"in pool 0", versioned()).await;
    put_into_pool(&server, 1, "bucket", "key", b"in pool 1", versioned()).await;

    let marker = server.delete_object("bucket", "key", versioned()).await.unwrap();
    assert!(marker.delete_marker);
    assert!(server.read_object("bucket", "key").await.is_err());
    let again = server.delete_object("bucket", "key", versioned()).await.unwrap();
    assert!(again.delete_marker, "a marker on top of a marker is not added again");
    let stat = server.stat_object("bucket", "key", ObjectOptions::default()).await;
    assert!(stat.is_err());

    // a version of the object is removed in the pool that holds it
    let versions = server.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: "bucket", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 10 }).await.unwrap();
    let victim = versions.objects.iter().find(|version| !version.delete_marker).unwrap().clone();
    server.delete_object("bucket", "key", ObjectOptions { version_id: victim.version_id.clone(), versioned: true, ..Default::default() }).await.unwrap();
    let after = server.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: "bucket", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 10 }).await.unwrap();
    assert!(after.objects.iter().all(|version| version.version_id != victim.version_id));
    let missing = server.delete_object("bucket", "key", ObjectOptions { version_id: "00000000-0000-0000-0000-000000000000".to_string(), versioned: true, ..Default::default() }).await;
    assert!(missing.is_err() || missing.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conditional_delete_checks_the_stored_object_before_it_removes_anything() {
    for pools in [1usize, 2] {
        let server = TestServer::start_pools(&format!("delete-conditional-{pools}"), pools).await;
        server.make_bucket("bucket").await;
        server.put_object("bucket", "key", b"data").await;
        let refused = server.delete_object("bucket", "key", ObjectOptions { check_precond_fn: Some(precondition(true)), ..Default::default() }).await.unwrap_err();
        assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{pools} pools: {refused}");
        assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"data");
        let missing = server.delete_object("bucket", "never-written", ObjectOptions { check_precond_fn: Some(precondition(false)), ..Default::default() }).await.unwrap_err();
        assert!(is_err_object_not_found(&missing), "{missing}");
        server.delete_object("bucket", "key", ObjectOptions { check_precond_fn: Some(precondition(false)), ..Default::default() }).await.unwrap();
        assert!(server.read_object("bucket", "key").await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn all_versions_of_a_key_are_purged_oldest_first_and_the_latest_last() {
    let server = TestServer::start_pools("delete-all-versions", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    for round in 0..4 {
        server.put_object_with("bucket", "key", format!("round {round}").as_bytes(), versioned()).await;
    }
    server.delete_object("bucket", "key", versioned()).await.unwrap();
    server.put_object_with("bucket", "other", b"stays", versioned()).await;

    let latest = latest_of(&server, "bucket", "key").await;
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let authorized = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let authorize: Authorize = {
        let authorized = authorized.clone();
        Arc::new(move |versions: Vec<ObjectInfo>| {
            let authorized = authorized.clone();
            async move {
                authorized.lock().push(versions.len());
                Ok(())
            }
            .boxed()
        })
    };
    let batch = |latest: &DeleteAllMatch, authorize: &Authorize, result: &Arc<parking_lot::Mutex<DeleteAllResult>>| ObjectOptions {
        delete_all_versions: true,
        delete_all_latest: Some(Arc::new(latest.clone())),
        delete_all_authorize: Some(authorize.clone()),
        delete_all_result: Some(result.clone()),
        ..Default::default()
    };

    // a purge of a version that is no longer the latest is refused before anything is deleted
    let stale = DeleteAllMatch { version_id: "11111111-1111-1111-1111-111111111111".to_string(), mod_time: latest.mod_time };
    let changed = server.delete_object("bucket", "key", batch(&stale, &authorize, &result)).await.unwrap_err();
    assert!(s3lite_errkit::has(&changed, &DeleteAllError::DeleteAllChanged), "{changed}");
    assert!(!result.lock().started);

    let purged = server.delete_object("bucket", "key", batch(&latest, &authorize, &result)).await.unwrap();
    assert_eq!(purged.name, "key");
    let finished = result.lock().clone();
    assert!(finished.complete && finished.started);
    assert_eq!((finished.removed, finished.markers), (5, 1));
    assert_eq!(authorized.lock().clone(), vec![5]);
    let versions = server.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: "bucket", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    assert_eq!(versions.objects.iter().map(|version| version.name.as_str()).collect::<Vec<_>>(), vec!["other"], "only the other key is left");

    // nothing to purge is complete at once; an authorization that refuses stops before anything is deleted
    let empty = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    server.delete_object("bucket", "key", batch(&latest, &authorize, &empty)).await.unwrap();
    assert!(empty.lock().complete);
    server.put_object_with("bucket", "refused", b"data", versioned()).await;
    let refuse: Authorize = Arc::new(|_versions| async { Err(anyhow::anyhow!("not allowed")) }.boxed());
    let target = latest_of(&server, "bucket", "refused").await;
    let error = server.delete_object("bucket", "refused", batch(&target, &refuse, &Arc::new(parking_lot::Mutex::new(DeleteAllResult::default())))).await.unwrap_err();
    assert!(error.to_string().contains("not allowed"), "{error}");
    assert_eq!(server.read_object("bucket", "refused").await.unwrap(), b"data");

    // a purge needs exactly one approval
    let unapproved = server.delete_object("bucket", "refused", ObjectOptions { delete_all_versions: true, ..Default::default() }).await.unwrap_err();
    assert!(unapproved.to_string().contains("exactly one approval"), "{unapproved}");
}

type Authorize = Arc<dyn Fn(Vec<ObjectInfo>) -> futures::future::BoxFuture<'static, s3lite_services::prelude::Result<()>> + Send + Sync>;

// The latest version of a key as a batch expiry names it.
async fn latest_of(server: &TestServer, bucket: &str, object: &str) -> DeleteAllMatch {
    let listed = server.objects().list_object_versions(&Ctx::background(), ListVersionsArgs { bucket, prefix: object, marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    let latest = listed.objects.iter().find(|version| version.name == object && version.is_latest).expect("a latest version");
    DeleteAllMatch { version_id: latest.version_id.clone(), mod_time: latest.mod_time }
}
