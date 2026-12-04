//! What a site does for the buckets, the identity settings and the network checks of a setup: the hooks of the bucket calls, the
//! check that the sites share one identity provider, and the network test between the sites.
use super::peer_site_info::PeerSiteInfo;
use super::world_tests::peer::Call;
use super::world_tests::*;
use crate::sr_deps_ports::SrDepsPorts as _;
use crate::{MakeBucketOptions, RemoteTargetHealth as _, admin_types};
use s3lite_time::Timestamp;
use std::time::Duration;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + seconds, 0)
}

fn bucket_ops(peer: &super::world_tests::peer::PeerState) -> Vec<(String, admin_types::BktOp)> {
    peer.calls().into_iter().filter_map(|call| if let Call::Bucket(request) = call { Some((request.bucket, admin_types::BktOp::from(request.operation))) } else { None }).collect()
}

fn join_request(access_key: &str) -> admin_types::SRPeerJoinReq {
    admin_types::SRPeerJoinReq { svc_acct_access_key: access_key.into(), svc_acct_secret_key: "joined-secret-key".into(), svc_acct_parent: ROOT_KEY.into(), ..Default::default() }
}

#[tokio::test]
async fn the_service_account_of_a_joining_request_is_created_once() {
    let world = World::new().await;
    let created = world.site.ensure_joining_service_account(&join_request("joined-svc")).await.unwrap();
    assert_eq!((created.access_key.as_str(), created.parent_user.as_str(), created.secret_key.as_str()), ("joined-svc", ROOT_KEY, "joined-secret-key"));
    let again = world.site.ensure_joining_service_account(&join_request("joined-svc")).await.unwrap();
    assert_eq!((again.access_key.as_str(), again.parent_user.as_str()), ("joined-svc", ROOT_KEY), "the account that exists is used as it is");

    let replicator = world.site.ensure_joining_service_account(&join_request(crate::SITE_REPLICATOR_SVC_ACC)).await.unwrap();
    assert_eq!(replicator.access_key, crate::SITE_REPLICATOR_SVC_ACC, "the replicator account may be created by a joining request only");
}

#[tokio::test]
async fn the_cluster_info_names_the_sites_in_order_while_the_setup_exists() {
    let world = World::new().await;
    assert!(!world.site.cluster_info().enabled);
    assert!(!world.site.get_cluster_info().await.unwrap().enabled);
    let (peer, address) = peer::start("west").await;
    let _ = peer;
    world.join(&[("Dublin", "west", &format!("http://{address}"))]).await;
    let info = world.site.get_cluster_info().await.unwrap();
    assert!(info.enabled);
    assert_eq!(info.name, "London");
    assert_eq!(info.sites.iter().map(|site| site.name.as_str()).collect::<Vec<_>>(), vec!["Dublin", "London"]);
    assert_eq!(info.service_account_access_key, crate::SITE_REPLICATOR_SVC_ACC);
}

fn peer_site(world_peer_address: &str) -> PeerSiteInfo {
    PeerSiteInfo { peer_site: admin_types::PeerSite { name: "Dublin".into(), endpoint: format!("http://{world_peer_address}"), access_key: peer::PEER_KEY.into(), secret_key: peer::PEER_SECRET.into() }, ..Default::default() }
}

fn this_site() -> PeerSiteInfo {
    PeerSiteInfo { peer_site: admin_types::PeerSite { name: "London".into(), ..Default::default() }, self_site: true, ..Default::default() }
}

#[tokio::test]
async fn the_sites_of_a_setup_must_share_one_identity_provider() {
    let world = World::new().await;
    let (peer, address) = peer::start("west").await;
    let sites = [this_site(), peer_site(&address)];
    assert_eq!(world.site.get_idp_settings().await, admin_types::IDPSettings::default(), "no provider is configured here");
    *peer.idp.lock() = world.site.get_idp_settings().await;
    world.site.validate_idp_settings(&sites).await.unwrap();

    peer.idp.lock().ldap.is_ldap_enabled = true;
    let error = world.site.validate_idp_settings(&sites).await.unwrap_err();
    assert!(error.to_string().contains("Dublin") && error.to_string().contains("London"), "the mismatch names the two sites: {error}");
    peer.idp.lock().ldap.is_ldap_enabled = false;

    peer.refuse("idp");
    let error = world.site.validate_idp_settings(&sites).await.unwrap_err();
    assert!(error.to_string().contains("unable to fetch IDP settings from Dublin"), "{error}");

    let offline = url::Url::parse(&format!("http://{address}")).unwrap();
    world.targets.mark_offline(&offline);
    let error = world.site.validate_idp_settings(&sites).await.unwrap_err();
    assert!(error.to_string().contains("unable to create site client for Dublin"), "{error}");
}

#[tokio::test]
async fn an_openid_provider_makes_the_sites_agree_on_it_and_on_the_region() {
    let world = World::new().await;
    let (peer, address) = peer::start("west").await;
    let sites = [this_site(), peer_site(&address)];
    world.app.cells.cfg.site.write().region = "eu-west-1".into();

    // this site has one OpenID provider, loaded as the server does from its configuration
    let idp = s3lite_testkit::oidc_provider::Idp::start();
    let mut server_config = crate::internal::config::new();
    let defaults = crate::internal::config::DEFAULT_KVS.read().clone();
    let line = format!("identity_openid config_url={} client_id=console client_secret=console-secret", idp.config_url());
    server_config.set_kvs(&line, &defaults).unwrap();
    let provider = crate::internal::config::identity::openid::lookup_config(&mut server_config, None, None, "eu-west-1").await.unwrap();
    *world.site.deps().iam_sys().open_id_config().write() = provider;

    let here = world.site.get_idp_settings().await;
    assert!(here.open_id.enabled, "this site has OpenID");
    assert_eq!(here.open_id.region, "eu-west-1", "the region is the one of the site, which the openid package does not know");
    assert_eq!(here.open_id.claim_provider.client_id, "console");

    let error = world.site.validate_idp_settings(&sites).await.unwrap_err();
    assert!(error.to_string().contains("Dublin") && error.to_string().contains("London"), "a peer without OpenID does not agree: {error}");

    *peer.idp.lock() = here.clone();
    world.site.validate_idp_settings(&sites).await.unwrap();

    peer.idp.lock().open_id.region = "us-east-1".into();
    let error = world.site.validate_idp_settings(&sites).await.unwrap_err();
    assert!(error.to_string().contains("Dublin") && error.to_string().contains("London"), "a peer in another region does not agree: {error}");
}

#[tokio::test]
async fn the_network_test_measures_every_site_and_reports_the_ones_it_cannot_reach() {
    let (world, peer) = world_with_peer().await;
    let result = world.site.netperf(Duration::from_millis(200)).await.unwrap();
    assert_eq!(result.node_results.len(), 2);
    let remote = result.node_results.iter().find(|node| node.endpoint.contains("127.0.0.1")).expect("the peer is measured");
    assert_eq!((remote.tx, remote.rx, remote.total_conn, remote.error.as_str()), (128, 64, 4, ""));
    assert!(peer.calls().contains(&Call::NetPerf));

    peer.refuse("net_perf");
    let result = world.site.netperf(Duration::from_millis(100)).await.unwrap();
    let remote = result.node_results.iter().find(|node| node.endpoint.contains("127.0.0.1")).unwrap();
    assert!(remote.error.contains("net_perf refused"), "{remote:?}");

    let offline = url::Url::parse(&world.site.cluster_info().sites[0].endpoint).unwrap();
    world.targets.mark_offline(&offline);
    let result = world.site.netperf(Duration::from_millis(100)).await.unwrap();
    assert!(result.node_results.iter().any(|node| !node.error.is_empty() && node.endpoint.is_empty()), "a site that cannot be dialed reports why: {result:?}");
}

#[tokio::test]
async fn a_bucket_made_on_a_site_is_made_on_the_peers_with_replication_towards_them() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(0));
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(0);
    world.meta.store(metadata);
    world.site.make_bucket_hook("photos", MakeBucketOptions::default()).await.unwrap();
    assert_eq!(bucket_ops(&peer), vec![("photos".to_string(), admin_types::MAKE_WITH_VERSIONING_BKT_OP), ("photos".to_string(), admin_types::CONFIGURE_REPL_BKT_OP)]);

    peer.refuse("bucket");
    assert!(world.site.make_bucket_hook("photos", MakeBucketOptions::default()).await.is_err());
}

#[tokio::test]
async fn a_site_that_is_not_in_a_setup_leaves_its_buckets_alone() {
    let world = World::new().await;
    world.site.make_bucket_hook("photos", MakeBucketOptions::default()).await.unwrap();
    world.site.delete_bucket_hook("photos", true).await.unwrap();
}

#[tokio::test]
async fn the_creation_time_sent_with_a_bucket_is_the_one_the_site_knows_first() {
    let world = World::new().await;
    let options = MakeBucketOptions { created_at: at(7), ..Default::default() };
    let mut metadata = crate::new_bucket_metadata("known");
    metadata.created = at(3);
    world.meta.store(metadata);
    assert_eq!(world.site.bucket_creation_time("known", &options).await, at(3), "the stored creation time wins");
    assert_eq!(world.site.bucket_creation_time("asked", &options).await, at(7), "the time of the request comes next");
    let now = world.site.bucket_creation_time("unknown", &MakeBucketOptions::default()).await;
    assert!((Timestamp::now() - now).num_seconds().abs() < 60, "a bucket is never sent without a time");
}

#[tokio::test]
async fn a_deleted_bucket_is_deleted_on_the_peers_with_the_kind_of_deletion_it_had() {
    let (world, peer) = world_with_peer().await;
    world.site.delete_bucket_hook("photos", false).await.unwrap();
    world.site.delete_bucket_hook("photos", true).await.unwrap();
    assert_eq!(bucket_ops(&peer), vec![("photos".to_string(), admin_types::DELETE_BUCKET_BKT_OP), ("photos".to_string(), admin_types::FORCE_DELETE_BUCKET_BKT_OP)]);

    peer.refuse("bucket");
    assert!(world.site.delete_bucket_hook("photos", false).await.is_err());
    let offline = url::Url::parse(&world.site.cluster_info().sites[0].endpoint).unwrap();
    world.targets.mark_offline(&offline);
    assert!(world.site.delete_bucket_hook("photos", false).await.is_err(), "a peer that cannot be dialed fails the deletion");
}
