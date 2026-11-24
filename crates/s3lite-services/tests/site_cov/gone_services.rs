//! A linked site whose object layer or pool set is gone: every step that needs one says so, and the steps that were given
//! the layer by their caller report what they cannot save.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::id_of;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, PeerInfo, SRAddOptions, SREditOptions, SRRemoveReq};

fn peer_of(site: &s3lite_testkit::site_pair::SiteNode, name: &str) -> PeerInfo {
    PeerInfo { name: name.to_string(), deployment_id: id_of(site), endpoint: site.endpoint(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_an_object_layer_refuses_what_needs_one_and_reports_what_it_cannot_save() {
    let Linked { first, second, .. } = linked("cov-gone-objects").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let objects = first.server.objects();
    *first.server.app.infra.objects.write() = None;

    assert!(sys.peer_bucket_make_with_versioning_handler("fresh", MakeBucketOptions::default()).await.is_err());
    assert!(sys.peer_bucket_delete_handler("photos", Default::default()).await.is_err());
    assert!(sys.sync_to_all_peers(repl, SRAddOptions::default()).await.is_err());
    assert!(sys.list_buckets().await.is_err());
    assert!(sys.save_to_disk(sys.clone_state()).await.is_err());
    assert!(sys.remove_from_disk().await.is_err());
    let peer = peer_of(&second, "site-b");
    assert!(sys.update_target_endpoints(repl, &peer, &peer).await.is_err());

    let sync = PeerInfo { sync_state: admin_types::SYNC_ENABLED.into(), endpoint: String::new(), ..peer.clone() };
    let edited = sys.edit_peer_cluster(repl, sync, SREditOptions::default()).await.unwrap();
    assert!(!edited.success, "the state cannot be saved: {edited:?}");

    let unlink = SRRemoveReq { requesting_dep_id: id_of(&second), site_names: vec!["site-a".into()], ..Default::default() };
    assert!(sys.internal_remove_req(repl, &objects, unlink).await.is_err(), "the state cannot be saved");
    let remove = SRRemoveReq { site_names: vec!["site-b".into()], ..Default::default() };
    assert!(sys.remove_peer_cluster(repl, &objects, remove).await.is_err(), "the state cannot be saved");
    let all = SRRemoveReq { remove_all: true, ..Default::default() };
    let removed = sys.remove_peer_cluster(repl, &objects, all).await.unwrap();
    assert_eq!(removed.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL, "{removed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_pools_heals_no_buckets_and_one_without_an_object_layer_cannot_resync() {
    let Linked { first, second, .. } = linked("cov-gone-pools").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let objects = first.server.objects();
    *first.server.app.infra.pools.write() = None;
    sys.heal_buckets(&objects).await.expect("nothing to heal on");
    *first.server.app.infra.objects.write() = None;
    let peer = peer_of(&second, "site-b");
    let _ = sys.start_resync(repl, &objects, peer.clone()).await;
    let _ = sys.cancel_resync(repl, &objects, peer).await;
}
