//! The adapters the core reaches the site replication system through: each one must arrive at the system itself.
//! The system here is wired to a process state of its own and joined nothing, which is the answer every adapter
//! must give before a peer is known.
use super::*;
use crate::admin_types;
use crate::{
    ERR_SR_NOT_ENABLED, HealSchedule, MakeBucketOptions, ObjectLayer, SiteIamRevisionMetrics,
    SitePeerCredentialHandlers, SitePeerIamHandlers, SitePeerReplicationOperations, SitePeerRpcOperations,
    SiteReplicationAdministration, SiteReplicationDiagnostics, SiteReplicationHealing, SiteReplicationHooks,
    SiteReplicationStartup, SiteReplicationState, SiteReplicationWiring, SiteResyncControl,
};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn wired() -> Arc<SiteReplicationSys> {
    let app = Box::leak(Box::new(crate::AppState::new()));
    app.cells
        .rt
        .deployment_id_ptr
        .store(Some(Arc::new("local".to_owned())));
    let system = Arc::new(SiteReplicationSys::default());
    SiteReplicationWiring::set_deps(&*system, s3lite_service_core::cmd::SrDeps::of(app));
    system
}

#[tokio::test]
async fn the_state_of_the_site_is_read_through_the_state_adapter() {
    let system = wired();
    let state: &dyn SiteReplicationState = &*system;
    assert!(!state.is_enabled());
    assert_eq!(state.site_name(), "", "a site that joined nothing has no name");
    let info = state.get_cluster_info().await.unwrap();
    assert!(!info.enabled && info.sites.is_empty());
    let (peer, found) = state.get_peer_for_upload("nowhere").await;
    assert!(found && peer.peer_info.deployment_id.is_empty(), "with the site off any peer is uploadable");
    assert_eq!(state.get_depl_id_for_endpoint("").unwrap_err().to_string(), "no deployment id found for endpoint ");
}

#[tokio::test]
async fn the_hooks_of_a_site_that_joined_nothing_have_nothing_to_forward() {
    let system = wired();
    let hooks: &dyn SiteReplicationHooks = &*system;
    assert!(hooks.iam_change_hook(admin_types::SRIAMItem::default()).await.is_ok());
    assert!(hooks.bucket_meta_hook(admin_types::SRBucketMeta::default()).await.is_ok());
    assert!(hooks.make_bucket_hook("photos", MakeBucketOptions::default()).await.is_ok());
    assert!(hooks.delete_bucket_hook("photos", false).await.is_ok());
}

#[tokio::test]
async fn the_diagnostics_of_a_site_that_joined_nothing_answer_without_reaching_a_peer() {
    let system = wired();
    let diagnostics: &dyn SiteReplicationDiagnostics = &*system;
    assert_eq!(diagnostics.deployment_id(), "local");
    let (state, enabled) = diagnostics.state_snapshot();
    assert!(!enabled && state.peers.is_empty());
    assert_eq!(diagnostics.get_site_metrics().await.unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string());
    diagnostics.log_peer_failure("nowhere", "upload", anyhow::anyhow!("the peer did not answer"));
    let perf = SiteReplicationStartup::netperf(&*system, Duration::from_millis(1)).await.unwrap();
    assert!(perf.node_results.is_empty(), "no site to measure");
}

#[tokio::test]
async fn the_administration_of_a_site_that_joined_nothing_is_refused() {
    let system = wired();
    let admin: &dyn SiteReplicationAdministration = &*system;
    let resync: &dyn SiteResyncControl = &*system;
    let objects: Arc<dyn ObjectLayer> = Arc::new(super::state_workflow_tests::ConfigObjects::new());
    let repl = system.deps().repl;
    assert!(admin.add_peer_clusters(repl, Vec::new(), admin_types::SRAddOptions::default()).await.is_err());
    assert_eq!(admin.edit_peer_cluster(repl, admin_types::PeerInfo::default(), admin_types::SREditOptions::default()).await.unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string());
    assert!(admin.remove_peer_cluster(repl, &objects, admin_types::SRRemoveReq::default()).await.is_err());
    let status = admin.site_replication_status(repl, &objects, admin_types::SRStatusOptions::default()).await.unwrap();
    assert!(!status.enabled && status.sites.is_nil(), "a site that joined nothing reports a status with no sites in it");
    assert_eq!(resync.start_resync(repl, &objects, admin_types::PeerInfo::default()).await.unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string());
    assert_eq!(resync.cancel_resync(repl, &objects, admin_types::PeerInfo::default()).await.unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string());
}

#[tokio::test]
async fn an_iam_change_without_a_change_is_refused_before_the_iam_store_is_asked() {
    let system = wired();
    let handlers: &dyn SitePeerIamHandlers = &*system;
    let credentials: &dyn SitePeerCredentialHandlers = &*system;
    let at = s3lite_time::Timestamp::from_secs_nanos(20, 0);
    assert!(handlers.peer_iam_user_change_handler(None, at).await.is_err());
    assert!(handlers.peer_group_info_change_handler(None, at).await.is_err());
    assert!(handlers.peer_svc_acc_change_handler(None, at).await.is_err());
    assert!(handlers.peer_policy_mapping_handler(None, at).await.is_err());
    assert!(credentials.peer_sts_acc_handler(None, at).await.is_err());
    assert_eq!(SiteIamRevisionMetrics::iam_revision_metrics(&*system).heal_failures.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing was healed, so nothing failed");
}

#[tokio::test]
async fn a_replicated_item_that_names_nothing_is_refused() {
    let system = wired();
    let operations: &dyn SitePeerReplicationOperations = &*system;
    let rpc: &dyn SitePeerRpcOperations = &*system;
    let objects: Arc<dyn ObjectLayer> = Arc::new(super::state_workflow_tests::ConfigObjects::new());
    let repl = system.deps().repl;
    assert!(operations.peer_replicate_iam_item(admin_types::SRIAMItem { type_: "unknown".into(), ..Default::default() }).await.is_err());
    assert!(operations.peer_replicate_bucket_item(admin_types::SRBucketMeta::default()).await.is_err(), "no bucket named");
    let request = s3lite_sitepb::pb::BucketOpRequest { bucket: "photos".into(), operation: "no-such-op".into(), ..Default::default() };
    assert!(operations.peer_bucket_op(&objects, &request).await.is_err());
    assert!(rpc.peer_state_edit_req(admin_types::SRStateEditReq::default()).await.is_ok(), "an update older than the local state changes nothing");
    assert!(rpc.peer_edit_req(admin_types::PeerInfo::default()).await.is_err(), "the peers are rewritten to the drive, which a joined nothing site does not have");
    assert!(rpc.internal_remove_req(repl, &objects, admin_types::SRRemoveReq::default()).await.is_err());
    assert!(rpc.site_replication_meta_info(repl, &objects, admin_types::SRStatusOptions::default()).await.is_ok(), "a site that joined nothing describes nothing rather than failing");
}

fn ended_ctx() -> Ctx {
    let token = tokio_util::sync::CancellationToken::new();
    token.cancel();
    Ctx::from(token)
}

#[tokio::test]
async fn the_healing_adapters_of_a_site_that_joined_nothing_end_without_reaching_a_peer() {
    let system = wired();
    let healing: &dyn SiteReplicationHealing = &*system;
    let ctx = ended_ctx();

    assert!(healing.heal_iam_deletions(&ctx).await.is_ok(), "with no peers there is no revision left to replay");
    let metrics = SiteIamRevisionMetrics::iam_revision_metrics(&*system);
    assert_ne!(metrics.heal_last_success.load(std::sync::atomic::Ordering::SeqCst), 0, "a heal that found nothing to replay is still a heal that succeeded");
    assert_eq!(metrics.heal_failures.load(std::sync::atomic::Ordering::SeqCst), 0, "and it is not counted as a failure");

    healing.heal_with_leadership(system.deps().repl, &ctx, Arc::new(super::state_workflow_tests::ConfigObjects::new()), HealSchedule::default()).await;
    assert!(!system.is_enabled(), "healing a site that joined nothing leaves it joined to nothing");
}

#[tokio::test]
async fn a_site_with_no_state_on_disk_initializes_as_a_site_that_joined_nothing() {
    let system = wired();
    let objects: Arc<dyn ObjectLayer> = Arc::new(super::state_workflow_tests::ConfigObjects::new());
    assert!(SiteReplicationStartup::initialize(system.clone(), &ended_ctx(), objects).await.is_ok(), "no state file is a site that never joined, not a failure");
    assert!(!system.is_enabled());
}

#[tokio::test]
async fn a_join_request_that_does_not_name_this_site_is_refused_as_naming_nothing() {
    let system = wired();
    let rpc: &dyn SitePeerRpcOperations = &*system;
    let dublin = admin_types::PeerInfo { deployment_id: "west".into(), name: "Dublin".into(), ..Default::default() };
    let arg = admin_types::SRPeerJoinReq { peers: HashMap::from([("west".to_string(), dublin)]), ..Default::default() };
    let error = rpc.peer_join_req(system.deps().repl, arg).await.unwrap_err();
    assert_eq!(error.to_string(), "none of the given sites correspond to the current one", "a join request that carries no peer with our deployment id is not meant for us");
}
