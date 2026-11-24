//! Objects that moved to a tier (a live transitioned version, and a free version that a delete left behind) and the cleanup of
//! their remote objects, with the drives lost from the n-th call of one kind on.
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, delete_of};
use crate::warm::{MemoryTier, Removal, TIER, register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::TierRemoteTuple;
use s3lite_testkit::drive_faults::Op;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static ROUND: AtomicUsize = AtomicUsize::new(0);

/// The names of one round: a live transitioned version and one whose delete left a free version, with the remote tuples.
struct Round {
    live: (String, TierRemoteTuple),
    freed: (String, TierRemoteTuple),
}

async fn tuple_of(cluster: &Cluster, pool: usize, object: &str) -> TierRemoteTuple {
    let info = cluster.get_in(pool, object, V1).await.expect("the transitioned version");
    TierRemoteTuple { tier: TIER.to_string(), object: info.transitioned_object.name.clone(), version_id: info.transitioned_object.version_id.clone() }
}

async fn set_up(cluster: &Cluster, tier: &Arc<MemoryTier>) -> Round {
    let number = ROUND.fetch_add(1, Ordering::SeqCst);
    tier.answer_removals(Removal::Removes);
    let (live, freed) = (format!("live-{number}"), format!("freed-{number}"));
    let written = cluster.put_version(0, &live, V1, 300).await;
    transition_in(cluster, 0, &live, &written).await;
    let written = cluster.put_version(1, &freed, V1, 300).await;
    transition_in(cluster, 1, &freed, &written).await;
    let tuples = (tuple_of(cluster, 0, &live).await, tuple_of(cluster, 1, &freed).await);
    let _ = cluster.delete(&freed, delete_of(V1)).await;
    Round { live: (live, tuples.0), freed: (freed, tuples.1) }
}

async fn cleanup(cluster: &Cluster, tier: &Arc<MemoryTier>, round: &Round) {
    let (ctx, pools) = (Ctx::background(), cluster.pools());
    let (live, live_tuple) = &round.live;
    let (freed, freed_tuple) = &round.freed;
    let _ = pools.read_tier_history(&ctx, BUCKET, live).await;
    let _ = pools.tier_ownership(&ctx, BUCKET, live, live_tuple.clone()).await;
    let _ = pools.delete_tier_tuple(&ctx, BUCKET, live, live_tuple.clone()).await;
    let partial = TierRemoteTuple { tier: TIER.to_string(), object: String::new(), version_id: String::new() };
    let _ = pools.tier_ownership(&ctx, BUCKET, live, partial).await;
    let elsewhere = TierRemoteTuple { tier: "OTHER".to_string(), object: "remote".to_string(), version_id: "v".to_string() };
    let _ = pools.tier_ownership(&ctx, BUCKET, live, elsewhere).await;
    let _ = pools.tier_ownership(&ctx, BUCKET, freed, freed_tuple.clone()).await;
    tier.answer_removals(Removal::Refuses);
    let _ = pools.delete_tier_tuple(&ctx, BUCKET, freed, freed_tuple.clone()).await;
    tier.answer_removals(Removal::ObjectGone);
    let _ = pools.delete_tier_tuple(&ctx, BUCKET, freed, freed_tuple.clone()).await;
    tier.answer_removals(Removal::Removes);
    let _ = pools.delete_tier_tuple(&ctx, BUCKET, freed, freed_tuple.clone()).await;
    let _ = pools.delete_tier_tuple_locked(&ctx, BUCKET, freed, freed_tuple.clone()).await;
}

async fn sweep(tag: &str, ops: &[Op]) {
    let cluster = Cluster::start(tag, 2).await;
    let tier = register_tier(&cluster);
    let round = std::sync::Mutex::new(None::<Arc<Round>>);
    for &op in ops {
        for (drives, count) in [(None, None), (Some(0..DRIVES), None), (Some(DRIVES..2 * DRIVES), None), (None, Some(DRIVES))] {
            cluster
                .faults
                .sweep_loss(
                    op,
                    drives,
                    count,
                    1,
                    || async {
                        let fresh = Arc::new(set_up(&cluster, &tier).await);
                        *round.lock().unwrap() = Some(fresh);
                    },
                    || async {
                        let current = round.lock().unwrap().clone().expect("a round");
                        cleanup(&cluster, &tier, &current).await;
                    },
                )
                .await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cleanup_of_a_remote_tuple_survives_the_loss_of_the_drives_at_each_read() {
    sweep("tiered-reads", &[Op::ReadXl, Op::ReadVersion, Op::ReadAll]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cleanup_of_a_remote_tuple_survives_the_loss_of_the_drives_at_each_removal() {
    sweep("tiered-removals", &[Op::DeleteVersion, Op::WriteMetadata, Op::RenameData, Op::UpdateMetadata]).await;
}
