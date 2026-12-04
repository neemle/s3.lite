//! The status of the site replication setup as a site computes it from its own report and the reports of its peers.
use super::world_tests::*;
use crate::admin_types;

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn everything() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { users: true, policies: true, groups: true, ..Default::default() }
}

async fn status(world: &World, options: admin_types::SRStatusOptions) -> crate::prelude::Result<crate::site_replication::sr_status_info::SrStatusInfo> {
    world.site.compute_site_replication_status(repl_of(world), &world.layer, options).await
}

#[tokio::test]
async fn a_site_that_is_not_part_of_a_setup_has_no_status() {
    let world = World::new().await;
    let info = status(&world, everything()).await.unwrap();
    assert!(!info.enabled && info.sites.is_empty());
}

#[tokio::test]
async fn a_peer_that_does_not_know_the_setup_is_reported_as_missing_everything() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    // a peer that was removed from the setup, or never joined it, answers with an empty report that names no site
    *peer.meta_info.lock() = admin_types::SRInfo::default();

    let info = status(&world, everything()).await.unwrap();
    assert!(info.enabled);
    let alice = &info.user_stats["alice"];
    assert!(alice["local"].has_user);
    assert!(!alice["west"].has_user, "the peer is the one that lacks the user");
    assert!(info.group_stats["devs"]["west"].group_desc_mismatch);
}
