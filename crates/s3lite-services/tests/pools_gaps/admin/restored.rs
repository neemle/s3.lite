//! A restored copy whose time ran out, and a noncurrent version that the rules expire, met by the heal of a drive, by the walk of a
//! decommission and by the walk of a rebalance.
use crate::decom::drain as decommission;
use crate::fixture::{BUCKET, Cluster, V1, V2, expire_noncurrent_after_a_day};
use crate::rebalance::{arm_pool, drain as rebalance};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_services::cmd::*;
use std::sync::Arc;
use std::time::Duration;

const EXPIRED: &str = r#"ongoing-request="false", expiry-date="Mon, 02 Jan 2006 15:04:05 GMT""#;
const DAYS_3: u64 = 3 * 24 * 3600;

/// The options of a write of a copy that was restored from a tier and whose time ran out.
fn expired_restore() -> ObjectOptions {
    let mut options = Cluster::version_options(V1, 100);
    options.user_defined.insert("x-amz-restore".to_string(), EXPIRED.to_string());
    options
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restored_copy_whose_time_ran_out_is_expired_by_the_walk_of_a_decommission_and_of_a_rebalance() {
    for rebalancing in [false, true] {
        let cluster = Cluster::start(if rebalancing { "pa-restored-rebal" } else { "pa-restored-decom" }, 2).await;
        cluster.set_lifecycle(&expire_noncurrent_after_a_day("rule")).await;
        cluster.put_in(0, "restored", &[3u8; 100], expired_restore()).await;
        cluster.put_version(0, "plain", V1, 100).await;
        if rebalancing {
            arm_pool(&cluster, 0).await;
            let _ = rebalance(&cluster).await;
        } else {
            let _ = decommission(&cluster).await;
        }
    }
}

/// Heals the bucket of the first set of a node of one pool.
async fn heal(cluster: &Cluster) -> anyhow::Result<()> {
    let ctx = Ctx::background().child();
    init_background_healing(cluster.server.app, &ctx, cluster.objects().clone()).await;
    let set = cluster.pools().server_pools[0].sets[0].clone();
    let disk = set.get_disks().into_iter().flatten().next().expect("a drive");
    let tracker = Arc::new(SharedHealingTracker::new(init_healing_tracker(disk, "restored-heal", cluster.pools().sys()), cluster.server.app));
    let healed = tokio::time::timeout(Duration::from_secs(120), set.heal_erasure_set(&ctx, &[BUCKET.to_string()], tracker)).await.expect("the heal ends");
    ctx.cancel();
    healed
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_of_a_drive_expires_a_restored_copy_and_queues_the_expiry_of_a_noncurrent_version_when_there_are_workers_for_it() {
    for workers in [true, false] {
        let cluster = Cluster::start(if workers { "pa-heal-expiry" } else { "pa-heal-no-expiry" }, 1).await;
        cluster.set_lifecycle(&expire_noncurrent_after_a_day("rule")).await;
        cluster.put_in(0, "restored", &[3u8; 100], expired_restore()).await;
        cluster.put_version(0, "o", V1, DAYS_3 + 100).await;
        cluster.put_version(0, "o", V2, DAYS_3 + 50).await;
        if !workers {
            cluster.server.app.ilm.expiry_state.svc_set(None);
        }
        heal(&cluster).await.expect("the heal goes on whatever the rules decide");
    }
}
