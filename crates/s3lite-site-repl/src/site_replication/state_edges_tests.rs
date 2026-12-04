//! The state of the setup on the drives: loading it at start with retries, saving and removing it while the peers of this
//! process are told, the peer that handles an upload, and the metrics the peers report.
use super::world_tests::*;
use crate::{ERR_SR_NOT_ENABLED, SiteReplicationSys};
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::SrDeps;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// A second system over the same process: what a restart finds on the drives.
fn restarted(world: &World) -> Arc<SiteReplicationSys> {
    let site = Arc::new(SiteReplicationSys::default());
    site.set_deps(SrDeps::of(world.app));
    site
}

#[tokio::test]
async fn a_site_that_starts_with_a_setup_on_its_drives_is_part_of_it_and_one_without_is_not() {
    let world = World::new().await;
    let ended = Ctx::background().child();
    ended.cancel();
    let alone = restarted(&world);
    alone.clone().initialize(&ended, world.layer.clone()).await.unwrap();
    assert!(!alone.is_enabled(), "there is no setup on the drives");

    world.join(&[("Dublin", "west", "https://dublin.example")]).await;
    let site = restarted(&world);
    assert!(!site.is_enabled());
    site.clone().initialize(&ended, world.layer.clone()).await.unwrap();
    assert!(site.is_enabled());
    let mut names: Vec<String> = site.cluster_info().sites.into_iter().map(|peer| peer.name).collect();
    names.sort();
    assert_eq!(names, vec!["Dublin".to_string(), "London".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn the_state_is_read_again_after_a_pause_until_the_drives_answer() {
    let world = World::new().await;
    world.join(&[("Dublin", "west", "https://dublin.example")]).await;
    let site = restarted(&world);
    world.objects.fail_reads(true);
    let loading = {
        let (site, layer) = (site.clone(), world.layer.clone());
        tokio::spawn(async move { site.load_state_until_ready(&layer).await })
    };
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert!(!loading.is_finished(), "the drives do not answer: it waits");
    assert!(!site.is_enabled());
    world.objects.fail_reads(false);
    tokio::time::advance(Duration::from_secs(61)).await;
    assert!(loading.await.unwrap(), "the state was found");
    assert!(site.is_enabled());
}

#[tokio::test]
async fn the_peers_of_this_process_are_told_when_the_state_changes_and_what_they_answer_is_only_logged() {
    let world = World::new().await;
    let peers = world.install_notifications();
    peers.reload_errors.lock().push("the node is down".into());
    let state = world.join(&[("Dublin", "west", "https://dublin.example")]).await;
    assert_eq!(peers.reloads.load(Ordering::SeqCst), 1, "told once when the state was saved");
    assert!(world.site.is_enabled(), "an error of a peer does not undo the save");

    world.site.remove_from_disk().await.unwrap();
    assert_eq!(peers.reloads.load(Ordering::SeqCst), 2);
    assert!(!world.site.is_enabled());
    assert_eq!(world.site.cluster_info().sites.len(), 0);
    drop(state);
}

#[tokio::test]
async fn the_peer_that_handles_an_upload_is_known_only_inside_the_setup() {
    let world = World::new().await;
    let (peer, local) = world.site.get_peer_for_upload("west").await;
    assert!(local && peer.peer_info.deployment_id.is_empty(), "outside a setup everything is local");

    world.join(&[("Dublin", "west", "https://dublin.example")]).await;
    let (peer, local) = world.site.get_peer_for_upload("west").await;
    assert_eq!((peer.peer_info.name.as_str(), peer.endpoint_url.as_ref().map(|url| url.host_str().unwrap().to_string()), local), ("Dublin", Some("dublin.example".to_string()), false));
    let (peer, local) = world.site.get_peer_for_upload(LOCAL_ID).await;
    assert_eq!((peer.peer_info.name.as_str(), local), ("London", true));
    let (peer, local) = world.site.get_peer_for_upload("nowhere").await;
    assert!(local && peer.peer_info.deployment_id.is_empty(), "a site that is not in the setup is handled here");
}

#[tokio::test]
async fn the_metrics_of_the_peers_are_added_up_and_a_site_in_no_setup_has_none() {
    let world = World::new().await;
    assert_eq!(world.site.get_site_metrics().await.unwrap_err().to_string(), ERR_SR_NOT_ENABLED.to_string());

    let peers = world.install_notifications();
    world.join(&[("Dublin", "west", "https://dublin.example")]).await;
    *peers.metrics.lock() = vec![(3, 30), (4, 5)];
    let summary = world.site.get_site_metrics().await.unwrap();
    assert_eq!((summary.replica_count, summary.replica_size), (7, 35));
    assert!(summary.uptime >= 0);
}
