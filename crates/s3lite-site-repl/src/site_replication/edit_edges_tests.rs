//! The edges of editing a setup: edit requests that combine a mode or a bandwidth with an endpoint, the replication targets that
//! follow a changed endpoint only when they lead to the endpoint it had, and a peer that cannot be told.
use super::world_tests::*;
use crate::{RemoteTargetHealth as _, admin_types};

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn endpoint_of(world: &World, deployment_id: &str) -> String {
    world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == deployment_id).unwrap().endpoint
}

fn bandwidth(limit: u64) -> admin_types::BucketBandwidth {
    admin_types::BucketBandwidth { limit, is_set: true, ..Default::default() }
}

fn target(bucket: &str, host: &str) -> admin_types::BucketTarget {
    admin_types::BucketTarget { source_bucket: bucket.into(), target_bucket: bucket.into(), endpoint: host.into(), secure: false, type_: admin_types::REPLICATION_SERVICE, arn: format!("arn:s3lite:replication::west:{bucket}:{host}"), deployment_id: "west".into(), ..Default::default() }
}

#[tokio::test]
async fn an_edit_that_sets_a_mode_or_a_bandwidth_may_name_the_endpoint_the_peer_already_has() {
    let (world, _peer) = world_with_peer().await;
    let sites = world.site.cluster_info().sites;
    let stored = endpoint_of(&world, "west");
    let check = |peer: admin_types::PeerInfo| {
        let (site, sites) = (world.site.clone(), sites.clone());
        async move { site.check_edit_target(&sites, &peer).await }
    };
    let peer = |endpoint: &str| admin_types::PeerInfo { deployment_id: "west".into(), endpoint: endpoint.into(), name: "Dublin".into(), ..Default::default() };

    // this site with both a mode and a bandwidth is the setting of a bandwidth: not refused here
    let local = admin_types::PeerInfo { deployment_id: LOCAL_ID.into(), sync_state: admin_types::SYNC_ENABLED, default_bandwidth: bandwidth(10), ..Default::default() };
    assert!(check(local).await.unwrap());
    // only a bandwidth, no endpoint: the endpoint is not looked at
    assert!(check(admin_types::PeerInfo { default_bandwidth: bandwidth(10), ..peer("") }).await.unwrap());
    // the endpoint the peer has, with a bandwidth or with a mode: the peer is asked at that endpoint and answers
    assert!(check(admin_types::PeerInfo { default_bandwidth: bandwidth(10), ..peer(&stored) }).await.unwrap());
    assert!(check(admin_types::PeerInfo { sync_state: admin_types::SYNC_ENABLED, ..peer(&stored) }).await.unwrap());
    // the endpoint the peer has and nothing else changes: nothing to do
    assert!(check(peer(&stored)).await.unwrap_err().to_string().contains("already configured in site replication"));
}

#[tokio::test]
async fn only_the_targets_that_lead_to_the_old_endpoint_of_the_peer_follow_it() {
    let (world, _peer) = world_with_peer().await;
    let old = endpoint_of(&world, "west");
    let old_host = old.trim_start_matches("http://").to_string();
    let (_moved, address) = peer::start("west").await;
    let previous = admin_types::PeerInfo { deployment_id: "west".into(), endpoint: old.clone(), ..Default::default() };
    let moved = admin_types::PeerInfo { deployment_id: "west".into(), endpoint: format!("http://{address}"), name: "Dublin".into(), default_bandwidth: bandwidth(500), ..Default::default() };

    let mut elsewhere_host = target("photos", "other.example:9000");
    elsewhere_host.arn = "arn:other-host".into();
    let mut other_bucket = target("photos", &old_host);
    other_bucket.target_bucket = "somewhere-else".into();
    other_bucket.arn = "arn:other-bucket".into();
    let mut secure = target("photos", &old_host);
    secure.secure = true;
    secure.arn = "arn:secure".into();
    let mut other_type = target("photos", &old_host);
    other_type.type_ = admin_types::ServiceType::from_static("other");
    other_type.arn = "arn:other-type".into();
    let mut limited = target("photos", &old_host);
    limited.bandwidth_limit = 100;
    limited.arn = "arn:limited".into();
    for held in [elsewhere_host, other_bucket, secure, other_type, limited] {
        world.targets.hold("photos", held);
    }

    world.site.update_bucket_target_endpoints(repl_of(&world), "photos", &previous, &moved).await;
    let set = world.targets.set_calls();
    assert_eq!(set.len(), 1, "{set:?}");
    assert_eq!((set[0].1.arn.as_str(), set[0].1.endpoint.as_str(), set[0].1.bandwidth_limit), ("arn:limited", address.as_str(), 100), "a limit the target has is kept");
    assert!(world.meta.writes().iter().any(|write| matches!(write, Write::Update { bucket, .. } if bucket == "photos")));

    // the targets cannot be stored in the bucket metadata: the failure is logged and nothing else changes
    world.meta.refuse("update");
    let writes_before = world.meta.writes().len();
    world.site.persist_bucket_targets(repl_of(&world), "photos").await;
    assert_eq!(world.meta.writes().len(), writes_before);
}

#[tokio::test]
async fn a_peer_that_cannot_be_reached_by_its_address_does_not_hold_back_the_edit_of_another() {
    let (world, west, east) = world_with_two_peers().await;
    let dublin = url::Url::parse(&endpoint_of(&world, "west")).unwrap();
    world.targets.mark_offline(&dublin);
    let sync = admin_types::PeerInfo { deployment_id: "east".into(), sync_state: admin_types::SYNC_ENABLED, name: "Paris".into(), ..Default::default() };
    let status = world.site.edit_peer_cluster(repl_of(&world), sync, Default::default()).await.unwrap();
    assert!(status.success && status.status.contains("partially failed for few remote sites"), "{status:?}");
    assert_eq!(east.calls().iter().filter(|call| matches!(call, peer::Call::Edit(_))).count(), 1, "Paris was told");
    assert!(west.calls().iter().all(|call| !matches!(call, peer::Call::Edit(_))), "Dublin could not be reached");
    assert_eq!(world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "east").unwrap().sync_state, admin_types::SYNC_ENABLED);
}
