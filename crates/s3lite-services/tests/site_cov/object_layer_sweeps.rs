//! Site replication calls on a site whose object layer fails the n-th storage call, for every n: every `?` behind a storage
//! call of the sync, the heal, the status, the removal, the edit, the resync and the handlers of the peers is taken once.
use crate::fixture::{add_sites, system};
use crate::sync_sweeps::site_with_data;
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, PeerInfo, SRAddOptions, SREditOptions, SRRemoveReq, SRStatusOptions};
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;
use std::sync::Arc;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";

/// A linked pair whose first site has data and an object layer that fails on demand.
async fn faulty_pair(tag: &str) -> (SiteNode, SiteNode, Arc<FaultyObjects>) {
    let first = site_with_data(tag).await;
    let second = SiteNode::start(&format!("{tag}-b")).await;
    add_sites(&first, &[&first, &second], SRAddOptions { replicate_ilm_expiry: true }).await;
    let faulty = FaultyObjects::install(first.server.app);
    (first, second, faulty)
}

fn everything() -> SRStatusOptions {
    SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, metrics: true, show_deleted: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sync_the_heal_and_the_status_survive_a_failing_storage_call_each() {
    let (first, _second, faulty) = faulty_pair("cov-sweep-heal").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let objects = first.server.objects();
    faulty.sweep_values(|| async { sys.sync_to_all_peers(repl, SRAddOptions { replicate_ilm_expiry: true }).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.heal_buckets(&objects).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.heal_iam_system(repl, &objects).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.heal_iam_deletions(&Ctx::background()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.compute_site_replication_status(repl, &objects, everything()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.site_replication_meta_info(repl, &objects, everything()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.get_cluster_info().await.is_ok() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_edit_and_the_resync_survive_a_failing_storage_call_each() {
    let (first, second, faulty) = faulty_pair("cov-sweep-edit").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let objects = first.server.objects();
    let peer = PeerInfo { name: "site-b".into(), deployment_id: second.server.app.cells.rt.deployment_id(), endpoint: second.endpoint(), ..Default::default() };
    let ilm = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    faulty.sweep_values(|| async { sys.edit_peer_cluster(repl, PeerInfo::default(), ilm.clone()).await.is_ok() }).await;
    let sync = PeerInfo { sync_state: admin_types::SYNC_ENABLED.into(), ..peer.clone() };
    faulty.sweep_values(|| async { sys.edit_peer_cluster(repl, sync.clone(), SREditOptions::default()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.start_resync(repl, &objects, peer.clone()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.cancel_resync(repl, &objects, peer.clone()).await.is_ok() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handlers_of_the_peers_survive_a_failing_storage_call_each() {
    let (first, _second, faulty) = faulty_pair("cov-sweep-handlers").await;
    let sys = system(&first);
    let now = Timestamp::now();
    let later = Timestamp::from_unix(now.unix() + 60, 0).unwrap();
    let encoded = |document: &str| Some(base64::engine::general_purpose::STANDARD.encode(document));
    let options = s3lite_ports::cmd::MakeBucketOptions { versioning_enabled: true, lock_enabled: true, created_at: now, ..Default::default() };
    faulty.sweep_values(|| async { sys.peer_bucket_make_with_versioning_handler("photos", options.clone()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.peer_bucket_make_with_versioning_handler("fresh", options.clone()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.peer_bucket_tagging_handler("photos", encoded(TAGS), later).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.peer_bucket_versioning_handler("photos", encoded("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"), later).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.peer_bucket_lc_config_handler("photos", None, later).await.is_ok() }).await;
    let item = admin_types::SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.into(), bucket: "photos".into(), tags: encoded(TAGS), updated_at: later, ..Default::default() };
    faulty.sweep_values(|| async { sys.peer_bucket_metadata_update_handler(item.clone()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.make_bucket_hook("photos", options.clone()).await.is_ok() }).await;
    faulty.sweep_values(|| async { sys.delete_bucket_hook("photos", false).await.is_ok() }).await;
    let removal = SRRemoveReq { site_names: vec!["site-b".into()], ..Default::default() };
    faulty.sweep_values(|| async { sys.remove_peer_cluster(&first.server.app.repl, &first.server.objects(), removal.clone()).await.is_ok() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn linking_sites_survives_a_failing_storage_call_each() {
    for nth in 0..45 {
        let first = site_with_data(&format!("cov-link-{nth}")).await;
        let second = SiteNode::start(&format!("cov-link-{nth}-b")).await;
        let faulty = FaultyObjects::install(first.server.app);
        faulty.fail_nth(nth);
        let _ = crate::fixture::try_add_sites(&first, &[&first, &second], SRAddOptions { replicate_ilm_expiry: true }).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_joins_survives_a_failing_storage_call_each() {
    for nth in 0..25 {
        let first = SiteNode::start(&format!("cov-join-{nth}")).await;
        let second = SiteNode::start(&format!("cov-join-{nth}-b")).await;
        let faulty = FaultyObjects::install(second.server.app);
        faulty.fail_nth(nth);
        let _ = crate::fixture::try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    }
}
