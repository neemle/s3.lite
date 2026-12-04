//! The edges of putting sites in one group: a peer whose bucket listing is refused, a site added to a group that exists, and a
//! group site that cannot be reached by the address the setup holds.
use super::world_tests::peer::{Call, PEER_KEY, PEER_SECRET, PeerState};
use super::world_tests::*;
use crate::{RemoteTargetHealth as _, admin_types};
use std::sync::Arc;

const ROOT_SECRET: &str = "unit-root-secret-key";

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn site_at(name: &str, endpoint: &str) -> admin_types::PeerSite {
    admin_types::PeerSite { name: name.into(), endpoint: endpoint.into(), access_key: PEER_KEY.into(), secret_key: PEER_SECRET.into() }
}

/// The listener that answers as this site does, named by the root account of the site.
async fn this_site() -> (Arc<PeerState>, admin_types::PeerSite) {
    let (me, address) = peer::start(LOCAL_ID).await;
    me.accept(ROOT_KEY, ROOT_SECRET);
    (me, admin_types::PeerSite { name: "London".into(), endpoint: format!("http://{address}"), access_key: ROOT_KEY.into(), secret_key: ROOT_SECRET.into() })
}

async fn add(world: &World, sites: Vec<admin_types::PeerSite>) -> crate::prelude::Result<admin_types::ReplicateAddStatus> {
    world.site.add_peer_clusters(repl_of(world), sites, admin_types::SRAddOptions::default()).await
}

fn joins(peer: &PeerState) -> usize {
    peer.calls().into_iter().filter(|call| matches!(call, Call::Join(_))).count()
}

#[tokio::test]
async fn a_site_whose_buckets_cannot_be_listed_cannot_be_grouped() {
    let world = World::new().await;
    let (_me, london) = this_site().await;
    let (west, address) = peer::start("west").await;
    west.refuse("s3");
    let error = add(&world, vec![london, site_at("Dublin", &format!("http://{address}"))]).await.unwrap_err();
    assert!(error.to_string().contains("unable to list buckets for Dublin"), "{error}");
    assert!(!world.site.cluster_info().enabled);
}

#[tokio::test]
async fn a_site_added_to_a_group_that_exists_reuses_the_account_of_the_group_and_asks_every_other_site() {
    let (world, west) = world_with_peer().await;
    let (_me, london) = this_site().await;
    let dublin_endpoint = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint;
    let before = world.iam.get_service_account_identity(&s3lite_ctx::Ctx::background(), crate::SITE_REPLICATOR_SVC_ACC).await.unwrap().0.credentials.secret_key;
    let (east, east_address) = peer::start("east").await;

    let status = add(&world, vec![london, site_at("Dublin", &dublin_endpoint), site_at("Paris", &format!("http://{east_address}"))]).await.unwrap();
    assert!(status.success, "{status:?}");
    assert_eq!((joins(&west), joins(&east)), (1, 1), "the sites of the group and the new one are all asked");
    let asked = east.calls().into_iter().find_map(|call| if let Call::Join(request) = call { Some(request) } else { None }).unwrap();
    assert_eq!(asked.svc_acct_secret_key, before, "the account of the group is the one the new site gets");
    assert_eq!(world.site.cluster_info().sites.len(), 3);
}

#[tokio::test]
async fn a_site_of_the_group_is_asked_through_the_address_the_group_holds() {
    let (world, _west) = world_with_peer().await;
    let (_me, london) = this_site().await;
    let stored = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint;
    // the administrator reaches Dublin by another name than the one the group holds, and the group's own address is down
    let named = stored.replace("127.0.0.1", "localhost");
    world.targets.mark_offline(&url::Url::parse(&stored).unwrap());
    let (east, east_address) = peer::start("east").await;
    let error = add(&world, vec![london, site_at("Dublin", &named), site_at("Paris", &format!("http://{east_address}"))]).await.unwrap_err();
    assert!(error.to_string().contains("unable to create site client for Dublin"), "{error}");
    assert_eq!(joins(&east), 0, "nobody is asked to join before the sites of the group are reachable");
}

#[tokio::test]
async fn the_account_of_the_group_that_cannot_be_looked_up_stops_the_add() {
    let world = World::new().await;
    let (_me, london) = this_site().await;
    let (_west, address) = peer::start("west").await;
    let plan_sites = vec![london, site_at("Dublin", &format!("http://{address}"))];
    let (sites, outcome) = world.site.get_site_statuses(&plan_sites).await;
    outcome.unwrap();
    let plan = world.site.plan_join(sites, &[]).unwrap();
    world.objects.fail_reads(true);
    let error = world.site.ensure_replicator_credentials(&plan).await.unwrap_err();
    assert!(!error.to_string().is_empty());
    world.objects.fail_reads(false);
    assert!(world.iam.get_service_account(&s3lite_ctx::Ctx::background(), crate::SITE_REPLICATOR_SVC_ACC).await.is_err(), "no account was made");
}
