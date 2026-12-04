//! The edges that are left: a bucket only a peer has, the setup of replication that a peer or this site refuses, a peer whose
//! address cannot be read, a site whose IAM is not ready when it is asked to group, and a site that starts as the leader.
use super::peer_join_plan::PeerJoinPlan;
use super::peer_site_info::PeerSiteInfo;
use super::world_tests::peer::{Call, PEER_KEY, PEER_SECRET};
use super::world_tests::*;
use crate::{LockContext, SiteReplicationSys, SrState, admin_types};
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::{SharedLock, SrDeps};
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn bucket_made_at(created: i64) -> admin_types::SRBucketInfo {
    admin_types::SRBucketInfo { bucket: "photos".into(), created_at: at(created), ..Default::default() }
}

fn bucket_operations(peer: &super::world_tests::peer::PeerState) -> Vec<String> {
    peer.calls().into_iter().filter_map(|call| if let Call::Bucket(request) = call { Some(format!("{}:{}", request.operation, request.bucket)) } else { None }).collect()
}

/// What healing one bucket does, with the status of the sites for that bucket.
async fn heal_one(world: &World) -> crate::prelude::Result<()> {
    let options = admin_types::SRStatusOptions { entity: admin_types::SR_BUCKET_ENTITY, entity_value: "photos".into(), show_deleted: true, ilm_expiry_rules: true, peer_state: true, ..Default::default() };
    let info = world.site.compute_site_replication_status(world.site.deps().repl, &world.layer, options).await?;
    world.site.heal_bucket(&world.layer, "photos", &info).await
}

#[tokio::test]
async fn a_bucket_only_this_site_has_is_made_at_the_peer_with_replication_in_both_directions() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    heal_one(&world).await.unwrap();
    let operations = bucket_operations(&peer);
    assert_eq!(operations.len(), 2, "{operations:?}");
    assert!(operations[0].starts_with(&admin_types::MAKE_WITH_VERSIONING_BKT_OP.to_string()) && operations[1].starts_with(&admin_types::CONFIGURE_REPL_BKT_OP.to_string()), "{operations:?}");
    assert_eq!(world.targets.set_calls().len(), 1, "this site sets up a target towards the peer");
}

#[tokio::test]
async fn a_bucket_only_a_peer_has_is_left_to_the_peer_to_heal() {
    let (world, peer) = world_with_peer().await;
    peer.meta_info.lock().buckets.insert("photos".into(), bucket_made_at(100));
    heal_one(&world).await.unwrap();
    assert!(!world.objects.buckets.lock().unwrap().contains_key("photos"), "only the site that changed the bucket last makes it elsewhere");
    assert!(bucket_operations(&peer).is_empty());
}

#[tokio::test]
async fn a_setup_of_replication_that_this_site_or_the_peer_refuses_fails_the_heal_of_the_bucket() {
    // this site cannot set the target of the replication towards the peer
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    world.targets.refuse_set();
    let error = heal_one(&world).await.unwrap_err();
    assert!(error.to_string().contains("refused"), "{error}");
    assert_eq!(bucket_operations(&peer).len(), 2, "the peer was made to have the bucket first");

    // the peer lacks the bucket, is made to have it, and refuses to set up its replication
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    peer.refuse("bucket_configure");
    let error = heal_one(&world).await.unwrap_err();
    assert!(error.to_string().contains("bucket_configure refused by the peer"), "{error}");
    let operations = bucket_operations(&peer);
    assert_eq!(operations.len(), 2, "{operations:?}");
    assert!(world.targets.set_calls().is_empty(), "this site sets nothing up when the peer refused");
}

#[tokio::test]
async fn a_peer_whose_address_cannot_be_read_has_no_report() {
    let (world, _peer) = world_with_peer().await;
    let state = world.site.clone_state();
    let mut broken = state.peers["west"].clone();
    broken.endpoint = "not a url".into();
    let error = world.site.fetch_peer_report(&state, &broken, &admin_types::SRStatusOptions::default()).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("url"), "{error}");
}

#[tokio::test]
async fn a_site_whose_iam_is_not_ready_cannot_make_or_find_the_account_of_the_group() {
    let world = World::new().await;
    // the IAM system that this process started and never loaded
    *world.app.iam.iam_sys.write() = Some(Arc::new(crate::new_iam_sys_with(crate::AuthCtx::of(world.app))));
    let london = PeerSiteInfo { peer_site: admin_types::PeerSite { name: "London".into(), endpoint: "http://london.example".into(), access_key: PEER_KEY.into(), secret_key: PEER_SECRET.into() }, self_site: true, deployment_id: LOCAL_ID.into(), empty: true };
    let plan = PeerJoinPlan { sites: vec![london], self_index: 0, local_has_buckets: false, non_local_peer_with_buckets: String::new(), current_deployment_ids: crate::s3_client::pkg::set::new_string_set() };
    let error = world.site.ensure_replicator_credentials(&plan).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("not initialized"), "{error}");

    let request = admin_types::SRPeerJoinReq {
        svc_acct_access_key: crate::SITE_REPLICATOR_SVC_ACC.into(),
        svc_acct_secret_key: "joined-secret-key".into(),
        svc_acct_parent: ROOT_KEY.into(),
        peers: [(LOCAL_ID.to_string(), admin_types::PeerInfo { deployment_id: LOCAL_ID.into(), name: "London".into(), endpoint: "http://london.example".into(), ..Default::default() })].into_iter().collect(),
        updated_at: at(0),
    };
    assert!(world.site.ensure_joining_service_account(&request).await.is_err());
    let error = world.site.peer_join_req(world.site.deps().repl, request).await.unwrap_err();
    assert!(error.to_string().contains("unable to create service account on London"), "{error}");
    assert!(!world.site.is_enabled());
}

fn restarted(world: &World) -> Arc<SiteReplicationSys> {
    let site = Arc::new(SiteReplicationSys::default());
    site.set_deps(SrDeps::of(world.app));
    site
}

#[tokio::test]
async fn a_site_that_starts_with_an_empty_setup_is_not_part_of_a_group() {
    let world = World::new().await;
    world.site.save_to_disk(SrState::default()).await.unwrap();
    let site = restarted(&world);
    let ended = Ctx::background().child();
    ended.cancel();
    site.clone().initialize(&ended, world.layer.clone()).await.unwrap();
    assert!(!site.is_enabled(), "the state on the drives names no site");
}

#[tokio::test]
async fn a_site_that_starts_in_a_group_waits_for_the_lease_of_the_leader_and_takes_it() {
    let (world, _peer) = world_with_peer().await;
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let lock = SharedLock { lock_context: sender.clone(), lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)), timeout: s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(1), Duration::from_secs(1)) };
    world.app.infra.leader_lock.svc_set(Some(Arc::new(lock)));

    let site = restarted(&world);
    let running = Ctx::background().child();
    site.clone().initialize(&running, world.layer.clone()).await.unwrap();
    assert!(site.is_enabled());
    // the channel holds one lease: the second one is accepted only after the routine took the first
    let first = Ctx::background().child();
    sender.send(LockContext { ctx: first.clone(), cancel: None }).await.unwrap();
    let second = Ctx::background().child();
    tokio::time::timeout(Duration::from_secs(5), sender.send(LockContext { ctx: second.clone(), cancel: None })).await.expect("the heal routine took the first lease").unwrap();
    first.cancel();
    second.cancel();
    running.cancel();
}
