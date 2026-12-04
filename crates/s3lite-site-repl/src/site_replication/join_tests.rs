//! Putting sites in one group: the sites an administrator names are surveyed, asked to join, and the group is saved; a site
//! asked to join by another one.
use super::world_tests::peer::{Call, PeerState, PEER_KEY, PEER_SECRET};
use super::world_tests::*;
use crate::admin_types;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn site_at(name: &str, address: &str) -> admin_types::PeerSite {
    admin_types::PeerSite { name: name.into(), endpoint: format!("http://{address}"), access_key: PEER_KEY.into(), secret_key: PEER_SECRET.into() }
}

/// This site as the administrator names it: with the root account of the site, which the listener of the site accepts.
fn this_site(me: &PeerState, address: &str) -> admin_types::PeerSite {
    me.accept(ROOT_KEY, ROOT_SECRET);
    admin_types::PeerSite { name: "London".into(), endpoint: format!("http://{address}"), access_key: ROOT_KEY.into(), secret_key: ROOT_SECRET.into() }
}

const ROOT_SECRET: &str = "unit-root-secret-key";

/// A site that is in no group, a listener that answers as this site does (the administrator names this site by its endpoint,
/// like any other), and one more site that is a peer-to-be.
async fn two_sites() -> (World, Arc<PeerState>, String, Arc<PeerState>, String) {
    let world = World::new().await;
    let (me, my_address) = peer::start(LOCAL_ID).await;
    let (west, west_address) = peer::start("west").await;
    (world, me, my_address, west, west_address)
}

fn joins(peer: &PeerState) -> Vec<s3lite_sitepb::pb::JoinRequest> {
    peer.calls().into_iter().filter_map(|call| if let Call::Join(request) = call { Some(request) } else { None }).collect()
}

async fn add(world: &World, sites: Vec<admin_types::PeerSite>) -> crate::prelude::Result<admin_types::ReplicateAddStatus> {
    world.site.add_peer_clusters(repl_of(world), sites, admin_types::SRAddOptions::default()).await
}

#[tokio::test]
async fn sites_named_by_the_administrator_are_asked_to_join_and_the_group_is_saved() {
    let (world, me, my_address, west, west_address) = two_sites().await;
    let status = add(&world, vec![this_site(&me, &my_address), site_at("Dublin", &west_address)]).await.unwrap();
    assert!(status.success && status.status == admin_types::REPLICATE_ADD_STATUS_SUCCESS && status.initial_sync_error_message.is_empty(), "{status:?}");

    assert!(joins(&me).is_empty(), "this site is not asked to join itself");
    let asked = joins(&west);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].svc_acct_access_key, crate::SITE_REPLICATOR_SVC_ACC);
    assert_eq!(asked[0].svc_acct_parent, PEER_KEY, "the account is created under the account the site is reached with");
    let info = world.site.cluster_info();
    assert!(info.enabled);
    assert_eq!(info.name, "London");
    assert_eq!(info.sites.iter().map(|site| site.name.as_str()).collect::<Vec<_>>(), vec!["Dublin", "London"]);
    assert!(world.iam.get_service_account(&s3lite_ctx::Ctx::background(), crate::SITE_REPLICATOR_SVC_ACC).await.is_ok(), "the replicator account exists here");
}

#[tokio::test]
async fn the_sites_of_a_group_are_checked_before_anything_is_changed() {
    let (world, me, my_address, west, west_address) = two_sites().await;
    let london = this_site(&me, &my_address);
    let dublin = site_at("Dublin", &west_address);

    let error = add(&world, vec![london.clone(), dublin.clone(), dublin.clone()]).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_DUPLICATE_SITES.to_string());
    let error = add(&world, vec![dublin.clone()]).await.unwrap_err();
    assert!(error.to_string().contains("mismatch"), "this site must be one of the sites: {error}");
    let error = add(&world, vec![london.clone(), site_at("Nowhere", "127.0.0.1:1")]).await.unwrap_err();
    assert!(error.to_string().contains("unable to fetch server info for Nowhere"), "{error}");
    let mut broken = dublin.clone();
    broken.endpoint = "not a url".into();
    let error = add(&world, vec![london.clone(), broken]).await.unwrap_err();
    assert!(error.to_string().contains("unable to create site client for Dublin"), "{error}");

    west.idp.lock().ldap.is_ldap_enabled = true;
    let error = add(&world, vec![london.clone(), dublin.clone()]).await.unwrap_err();
    assert!(error.to_string().contains("Dublin") && error.to_string().to_lowercase().contains("idp"), "the sites must share one identity provider: {error}");
    west.idp.lock().ldap.is_ldap_enabled = false;

    west.buckets.lock().push("theirs".into());
    world.objects.add_bucket("ours", Timestamp::from_secs_nanos(1_700_000_000, 0));
    me.buckets.lock().push("ours".into());
    let error = add(&world, vec![london.clone(), dublin.clone()]).await.unwrap_err();
    assert!(error.to_string().contains("only one cluster may have data"), "{error}");
    assert!(joins(&west).is_empty() && !world.site.cluster_info().enabled, "nothing was changed");
}

#[tokio::test]
async fn a_group_that_only_some_sites_joined_is_reported_as_partial() {
    let world = World::new().await;
    let (me, my_address) = peer::start(LOCAL_ID).await;
    let (_west, west_address) = peer::start("west").await;
    let (east, east_address) = peer::start("east").await;
    east.refuse("join");
    let sites = vec![this_site(&me, &my_address), site_at("Dublin", &west_address), site_at("Oslo", &east_address)];
    let status = add(&world, sites).await.unwrap();
    assert!(!status.success && status.status == admin_types::REPLICATE_ADD_STATUS_PARTIAL, "{status:?}");
    assert!(status.err_detail.contains("unable to link with peer Oslo"), "{status:?}");
    assert!(!world.site.cluster_info().enabled, "the group is not saved");

    let world = World::new().await;
    let (me, my_address) = peer::start(LOCAL_ID).await;
    let (east, east_address) = peer::start("east").await;
    east.refuse("join");
    let error = add(&world, vec![this_site(&me, &my_address), site_at("Oslo", &east_address)]).await.unwrap_err();
    assert!(error.to_string().contains("unable to link with peer Oslo"), "no site joined: {error}");
}

#[tokio::test]
async fn the_group_is_saved_with_what_went_wrong_afterwards() {
    // a drive that fails at the save of the group, after this site created its account
    let mut saw_failure = false;
    for writes_before_failure in 0..24 {
        let (world, me, my_address, _west, west_address) = two_sites().await;
        world.objects.fail_after("put", writes_before_failure);
        let Ok(status) = add(&world, vec![this_site(&me, &my_address), site_at("Dublin", &west_address)]).await else { continue };
        if status.err_detail.contains("unable to save cluster-replication state on local") {
            assert_eq!(status.status, admin_types::REPLICATE_ADD_STATUS_PARTIAL);
            assert!(!world.site.cluster_info().enabled);
            saw_failure = true;
            break;
        }
    }
    assert!(saw_failure, "a failing save of the group is reported as a partial status");

    let (world, me, my_address, west, west_address) = two_sites().await;
    world.objects.add_bucket("photos", Timestamp::from_secs_nanos(1_700_000_000, 0));
    // the initial sync of the buckets is refused by the peer: the group still exists
    west.refuse("bucket");
    let status = add(&world, vec![this_site(&me, &my_address), site_at("Dublin", &west_address)]).await.unwrap();
    assert!(status.success && !status.initial_sync_error_message.is_empty(), "{status:?}");
    assert!(world.site.cluster_info().enabled);
}

#[tokio::test]
async fn a_site_asked_to_join_creates_the_account_and_saves_the_group() {
    let world = World::new().await;
    let request = |peers: &[(&str, &str)]| admin_types::SRPeerJoinReq {
        svc_acct_access_key: crate::SITE_REPLICATOR_SVC_ACC.into(),
        svc_acct_secret_key: "joined-secret-key".into(),
        svc_acct_parent: ROOT_KEY.into(),
        peers: peers.iter().map(|(id, name)| (id.to_string(), admin_types::PeerInfo { deployment_id: id.to_string(), name: name.to_string(), endpoint: format!("http://{name}.example"), ..Default::default() })).collect(),
        updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0),
    };
    let error = world.site.peer_join_req(repl_of(&world), request(&[("west", "Dublin")])).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_SELF_NOT_FOUND.to_string(), "a request that does not name this site is refused");
    let error = world.site.peer_join_req(repl_of(&world), request(&[(LOCAL_ID, ""), ("west", "Dublin")])).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_SELF_NOT_FOUND.to_string(), "this site must have a name in it");

    world.site.peer_join_req(repl_of(&world), request(&[(LOCAL_ID, "London"), ("west", "Dublin")])).await.unwrap();
    let info = world.site.cluster_info();
    assert!(info.enabled && info.name == "London" && info.sites.len() == 2, "{info:?}");
    assert!(world.iam.get_service_account(&s3lite_ctx::Ctx::background(), crate::SITE_REPLICATOR_SVC_ACC).await.is_ok());

    // a site that replicates expiry rules keeps doing so when the request does not say so
    let mut state = world.site.clone_state();
    state.peers.get_mut("west").unwrap().replicate_ilm_expiry = true;
    world.site.save_to_disk(state).await.unwrap();
    world.site.peer_join_req(repl_of(&world), request(&[(LOCAL_ID, "London"), ("west", "Dublin")])).await.unwrap();
    assert!(world.site.clone_state().peers["west"].replicate_ilm_expiry);

    world.objects.fail("put");
    let error = world.site.peer_join_req(repl_of(&world), request(&[(LOCAL_ID, "London"), ("west", "Dublin")])).await.unwrap_err();
    assert!(error.to_string().contains("unable to save cluster-replication state to drive on London"), "{error}");
}
