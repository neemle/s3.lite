use super::*;
use crate::cmd::memory_objects_tests::MemoryObjects;

#[tokio::test]
async fn an_unconfigured_site_refuses_membership_removal_status_and_resync() {
    let sr = DisabledSiteReplication;
    let app = AppState::new();
    let objects: Arc<dyn ObjectLayer> = Arc::new(MemoryObjects::new("records"));
    let peer = admin_types::PeerInfo {
        deployment_id: "storage-east".into(),
        endpoint: "https://storage-east.example.test".into(),
        ..Default::default()
    };

    let removal = sr
        .remove_peer_cluster(&app.repl, &objects, admin_types::SRRemoveReq::default())
        .await;
    let status = sr
        .site_replication_status(&app.repl, &objects, admin_types::SRStatusOptions::default())
        .await;
    let meta = sr
        .site_replication_meta_info(&app.repl, &objects, admin_types::SRStatusOptions::default())
        .await;
    let start = sr.start_resync(&app.repl, &objects, peer.clone()).await;
    let cancel = sr.cancel_resync(&app.repl, &objects, peer).await;
    for error in [removal.err(), status.err(), meta.err(), start.err(), cancel.err()] {
        assert_eq!(error.unwrap().to_string(), "site replication is not configured");
    }
}

#[tokio::test]
async fn an_unconfigured_site_leaves_objects_alone_during_startup_and_peer_operations() {
    let app = AppState::new();
    let sr = Arc::new(DisabledSiteReplication);
    let storage = Arc::new(MemoryObjects::new("records"));
    let objects: Arc<dyn ObjectLayer> = storage.clone();
    let ctx = Ctx::background();
    sr.clone().initialize(&ctx, objects.clone()).await.unwrap();
    sr.heal_buckets(&objects).await.unwrap();
    sr.heal_with_leadership(&app.repl, &ctx, objects.clone(), HealSchedule::default())
        .await;
    sr.internal_remove_req(&app.repl, &objects, admin_types::SRRemoveReq::default())
        .await
        .unwrap();
    sr.peer_bucket_op(&objects, &pb::BucketOpRequest::default())
        .await
        .unwrap();

    assert!(storage.lock_paths.lock().is_empty());
    assert!(!sr.is_enabled());
}

#[tokio::test]
async fn a_deployment_without_site_replication_has_no_site_group_to_name_in_a_bucket_delete() {
    let sr = DisabledSiteReplication;
    assert!(sr.bucket_delete_scope().await.unwrap().is_empty());
}
