//! Object locks of the pool layer taken together, and the heal status a node reports.
use s3lite_services::cmd::global_heal::get_local_background_heal_status;
use super::fixture::{PoolShape, TestServer};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_heal::new_bg_heal_sequence;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{AppState, heal};
use s3lite_service_core::cmd::pools_types::BG_HEALING_UUID;
use s3lite_types::reloc::erasure::ObjectLockRequest;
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
use std::time::Duration;

fn request(bucket: &str, object: &str, write: bool) -> ObjectLockRequest {
    ObjectLockRequest { bucket: bucket.to_string(), object: object.to_string(), write }
}

#[tokio::test(flavor = "multi_thread")]
async fn objects_are_locked_together_once_each_and_a_held_write_lock_keeps_others_waiting_until_their_context_ends() {
    for (tag, shapes) in [("locks-one", vec![PoolShape::new(2, 4)]), ("locks-two", vec![PoolShape::new(1, 4), PoolShape::new(1, 4)])] {
        let server = TestServer::start_shaped(tag, &shapes).await;
        let objects = server.objects();
        let ctx = Ctx::background();

        let (_held, unlock) = objects.lock_objects(&ctx, &[request("bucket", "a", false), request("bucket", "b/", true), request("bucket", "a", true), request("other", "a", false)]).await.unwrap();
        let waiting = Ctx::background().with_timeout(Duration::from_millis(600));
        let blocked = objects.lock_objects(&waiting, &[request("bucket", "a", false)]).await;
        assert!(blocked.is_err(), "{tag}: a name locked for writing is not granted to a reader");
        let blocked = objects.lock_objects(&Ctx::background().with_timeout(Duration::from_millis(600)), &[request("bucket", "x", true), request("bucket", "b/", true)]).await;
        assert!(blocked.is_err(), "{tag}: the second lock of a pair is held by someone else");
        unlock();

        let (_second, unlock) = objects.lock_objects(&ctx, &[request("bucket", "a", true), request("bucket", "b/", true)]).await.unwrap();
        unlock();
        let (_none, unlock) = objects.lock_objects(&ctx, &[]).await.unwrap();
        unlock();

        let lock = objects.new_object_ns_lock("bucket", "dir/");
        let held = lock.get_lock(&ctx, &server.pools().deps.operation_timeout).await.unwrap();
        lock.unlock_exclusive(held);
        let upload_lock = server.pools().upload_idns_lock("bucket", "key", "upload-id");
        let held = upload_lock.get_r_lock(&ctx, &server.pools().deps.operation_timeout).await.unwrap();
        upload_lock.r_unlock(held);
        let canceled = Ctx::background();
        canceled.cancel();
        assert!(objects.lock_objects(&canceled, &[request("bucket", "a", true)]).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_background_heal_status_lists_the_sets_and_the_drives_that_heal() {
    let server = TestServer::start_shaped("heal-status", &[PoolShape::new(2, 4)]).await;
    let ctx = Ctx::background();
    let heal = &server.app.heal;
    let (status, found) = get_local_background_heal_status(heal, &ctx, Some(server.objects())).await;
    assert!(found);
    assert_eq!(status.sets.len(), 2);
    assert!(status.sets.iter().all(|set| set.disks.len() == 4));
    assert!(status.sets[0].id < status.sets[1].id, "sorted by id");
    assert_eq!(status.sc_parity[s3lite_services::internal::config::storageclass::STANDARD], 2);
    assert!(status.heal_disks.is_empty());

    let (without_layer, found) = get_local_background_heal_status(heal, &ctx, None).await;
    assert!(found && without_layer.sets.is_empty());

    let own_state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (none, found) = get_local_background_heal_status(&own_state.heal, &ctx, None).await;
    assert!(!found && none.sets.is_empty(), "a node without a background heal sequence has no status");
    let sequence = new_bg_heal_sequence(own_state);
    assert_eq!(sequence.client_token, BG_HEALING_UUID);
    assert!(!sequence.force_started);
}
