use crate::prelude::*;
use crate::*;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{BG_HEALING_UUID, sort_disks};
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_config::internal::config::storageclass;
use s3lite_time::Timestamp;
use futures::FutureExt;
use tokio::sync::mpsc;
use crate::global_heal::heal_in_pool::HealInPool;

// getLocalBackgroundHealStatus will return the heal status of the local node
pub async fn get_local_background_heal_status(heal: &HealState, ctx: &Ctx, object_layer: Option<Arc<dyn ObjectLayer>>) -> (admin_types::BgHealState, bool) {
    let Some(sequence) = heal.background_heal_state().get_heal_sequence_by_token(BG_HEALING_UUID).0 else {
        return (admin_types::BgHealState::default(), false);
    };

    let mut status = admin_types::BgHealState {
        scanned_items_count: sequence.get_scanned_items_count(),
        ..Default::default()
    };

    let Some(object_layer) = object_layer else {
        let healing = heal.background_heal_state().get_local_healing_disks();
        status.heal_disks.extend(healing.values().map(|disk| disk.endpoint.clone()));
        return (status, true);
    };

    let storage_info = object_layer.local_storage_info(ctx, true).await;

    let mut disks_by_set: HashMap<String, Vec<admin_types::Disk>> = HashMap::new();
    for disk in &storage_info.disks {
        let set_id = format!("{}-{}", disk.pool_index, disk.set_index);
        disks_by_set.entry(set_id).or_default().push(disk.clone());
    }

    for (set_id, disks) in &disks_by_set {
        status.heal_disks.extend(disks.iter().filter(|disk| disk.healing).map(|disk| disk.endpoint.clone()));
        status.sets.push(set_status(set_id, disks));
    }
    status.sets.sort_by(|left, right| left.id.cmp(&right.id));

    let backend_info = object_layer.backend_info();
    status.sc_parity = HashMap::new();
    status.sc_parity.insert(storageclass::STANDARD.to_string(), backend_info.standard_sc_parity as usize);
    status.sc_parity.insert(storageclass::RRS.to_string(), backend_info.rrsc_parity as usize);

    (status, true)
}

// The status of one erasure set from its drives, which are never empty.
fn set_status(set_id: &str, disks: &[admin_types::Disk]) -> admin_types::SetStatus {
    let mut status = admin_types::SetStatus {
        id: set_id.to_string(),
        set_index: disks[0].set_index,
        pool_index: disks[0].pool_index,
        ..Default::default()
    };
    for disk in disks {
        status.disks.push(disk.clone());
        if disk.healing {
            status.heal_status = "Healing".to_string();
            status.heal_priority = "high".to_string();
        }
    }
    sort_disks(&mut status.disks);
    status
}

// The function that heals objects in the pool of the erasure set: the set itself, or, with several pools, the pools
// that look the object up in all of them.
pub(super) fn heal_in_pool(erasure_objects: &ErasureObjects, object_layer: Arc<dyn ObjectLayer>) -> HealInPool {
    let erasure_objects = erasure_objects.clone();
    let several_pools = object_layer.as_any().downcast_ref::<ErasureServerPools>().is_some_and(|pools| !pools.single_pool());
    if !several_pools {
        return Arc::new(move |ctx: Ctx, bucket: String, object: String, version_id: String, options: admin_types::HealOpts| {
            let erasure_objects = erasure_objects.clone();
            async move {
                let (healed, error) = erasure_objects.heal_object(&ctx, ObjectRef::new(&bucket, &object), &version_id, options).await;
                error.map_or(Ok(healed), Err)
            }.boxed()
        });
    }
    // erasureServerPools is not Clone: keep the owning object layer handle and downcast per call.
    Arc::new(move |ctx: Ctx, bucket: String, object: String, version_id: String, options: admin_types::HealOpts| {
        let erasure_objects = erasure_objects.clone();
        let object_layer = object_layer.clone();
        async move {
            let Some(pools) = object_layer.as_any().downcast_ref::<ErasureServerPools>() else {
                return Err(anyhow!("object layer is not erasureServerPools"));
            };
            // only the success result is used here (as in Go, where the result of a failed heal is ignored)
            match pools.heal_object_in_pool(&ctx, &erasure_objects, HealTarget { object: ObjectRef::new(&bucket, &object), version_id: &version_id }, options).await {
                (_, Some(error)) => Err(error),
                (healed, None) => Ok(healed),
            }
        }.boxed()
    })
}

// Collects the updates to the tracker from the concurrent heal entries.
pub(super) async fn collect_results(tracker: Arc<SharedHealingTracker>, ctx: Ctx, mut results: mpsc::Receiver<HealEntryResult>) {
    while let Some(result) = results.recv().await {
        if result.entry_done {
            tracker.set_object(&result.name);
            if (Timestamp::now() - tracker.get_last_update()).to_std().unwrap_or_default() > Duration::from_secs(60) {
                healing_log_if(&ctx, tracker.update(&ctx).await.err().as_ref(), &[]);
            }
            continue;
        }

        tracker.update_progress(result.success, result.skipped, result.bytes);
    }

    healing_log_if(&ctx, tracker.update(&ctx).await.err().as_ref(), &[]);
}
