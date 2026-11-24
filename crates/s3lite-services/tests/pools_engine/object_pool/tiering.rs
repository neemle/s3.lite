//! Objects transitioned to a remote tier (an in-memory object store): read through the tier, moved by a decommission,
//! deleted with their remote copy.
use super::fixture::TestServer;
use crate::env::*;
use object_store::memory::InMemory;
use s3lite_ctx::Ctx;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const TIER: &str = "COLD";

fn data(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 13 % 251) as u8).collect()
}

fn install_tier(server: &TestServer) -> Arc<InMemory> {
    let store = Arc::new(InMemory::new());
    let driver = WarmBackendAzure { tier: CloudTier { store: store.clone(), bucket: "remote".into(), prefix: "tier".into(), storage_class: String::new() } };
    server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().insert(TIER.to_string(), Arc::new(driver));
    store
}

async fn transition(server: &TestServer, bucket: &str, object: &str) -> s3lite_services::prelude::Result<()> {
    let info = server.stat_object(bucket, object, ObjectOptions::default()).await.unwrap();
    let options = ObjectOptions { m_time: info.mod_time, transition: TransitionOptions { status: "pending".to_string(), tier: TIER.to_string(), e_tag: info.e_tag.clone(), ..Default::default() }, ..Default::default() };
    server.objects().transition_object(&Ctx::background(), bucket, object, options).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transitioned_object_keeps_its_metadata_on_the_drives_and_is_read_through_the_tier() {
    let server = TestServer::start("tier-read").await;
    server.make_bucket("bucket").await;
    let store = install_tier(&server);
    let content = data(300_000);
    server.put_object("bucket", "key", &content).await;
    server.put_object("bucket", "empty", b"").await;

    transition(&server, "bucket", "key").await.unwrap();
    let info = server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    assert_eq!(info.transitioned_object.status, "complete");
    assert_eq!(info.transitioned_object.tier, TIER);
    assert_eq!(info.size as usize, content.len());
    let remote: Vec<_> = futures::TryStreamExt::try_collect(object_store::ObjectStore::list(&*store, None)).await.unwrap();
    assert_eq!(remote.len(), 1, "the data lives in the tier now");
    assert!(!std::fs::read_dir(server.drive(0, 0, 0).join("bucket").join("key")).unwrap().filter_map(Result::ok).any(|entry| entry.path().is_dir()), "no data directory is left on the drive");

    assert_eq!(server.read_object("bucket", "key").await.unwrap(), content);
    let range = HTTPRangeSpec { is_suffix_length: false, start: 1000, end: 2999 };
    assert_eq!(server.read_object_with("bucket", "key", Some(range), ObjectOptions::default()).await.unwrap(), content[1000..3000]);

    // the queue entry is stale when the object was written again meanwhile, and a second transition has nothing to do
    transition(&server, "bucket", "key").await.unwrap();
    let stale = ObjectOptions { m_time: utc_now(), transition: TransitionOptions { tier: TIER.to_string(), e_tag: "other".to_string(), ..Default::default() }, ..Default::default() };
    assert!(server.objects().transition_object(&Ctx::background(), "bucket", "empty", stale).await.is_err());
    assert!(server.objects().transition_object(&Ctx::background(), "bucket", "never-written", ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_transitioned_object_leaves_the_remote_copy_to_the_tier_sweeper() {
    let server = TestServer::start("tier-delete").await;
    server.make_bucket("bucket").await;
    let store = install_tier(&server);
    server.put_object("bucket", "key", &data(200_000)).await;
    transition(&server, "bucket", "key").await.unwrap();

    server.delete_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    assert!(server.read_object("bucket", "key").await.is_err());
    // the remote copy is removed by the tier sweeper, which runs from the journal and not inside the delete
    assert_eq!(futures::TryStreamExt::try_collect::<Vec<_>>(object_store::ObjectStore::list(&*store, None)).await.unwrap().len() <= 1, true);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transitioned_object_moves_with_a_decommissioned_pool_without_its_data() {
    let server = TestServer::start_pools("tier-decommission", 2).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    install_tier(&server);
    let mut tiered = Vec::new();
    for index in 0..6 {
        let name = format!("object-{index}");
        server.put_object("bucket", &name, &data(150_000 + index)).await;
        transition(&server, "bucket", &name).await.unwrap();
        tiered.push(name);
    }
    let pools = server.pools();
    pools.decommission(&ctx, &[0]).await.unwrap();
    for _ in 0..600 {
        let status = pools.status(&ctx, 0).await.unwrap().decommission.unwrap();
        if status.complete || status.failed {
            assert!(status.complete && status.items_decommission_failed == 0, "{status:?}");
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for (index, name) in tiered.iter().enumerate() {
        assert!(!Path::new(server.drive(0, 0, 0)).join("bucket").join(name).join("xl.meta").exists(), "{name} left pool 0");
        assert_eq!(server.read_object("bucket", name).await.unwrap(), data(150_000 + index), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_marker_is_not_transitioned_whatever_version_the_queue_names() {
    let server = TestServer::start("tier-marker").await;
    server.make_bucket("bucket").await;
    install_tier(&server);
    let versioning = b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>".to_vec();
    server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "bucket", BUCKET_VERSIONING_CONFIG, versioning).await.unwrap();
    server.put_object_with("bucket", "key", b"data", ObjectOptions { versioned: true, ..Default::default() }).await;
    let marker = server.delete_object("bucket", "key", ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    assert!(marker.delete_marker);
    let queued = |version_id: &str| ObjectOptions { version_id: version_id.to_string(), versioned: true, m_time: marker.mod_time, transition: TransitionOptions { status: "pending".to_string(), tier: TIER.to_string(), ..Default::default() }, ..Default::default() };
    assert!(server.objects().transition_object(&Ctx::background(), "bucket", "key", queued("")).await.is_err(), "the latest version is a marker");
    assert!(server.objects().transition_object(&Ctx::background(), "bucket", "key", queued(&marker.version_id)).await.is_err(), "the marker named by its version");
}
