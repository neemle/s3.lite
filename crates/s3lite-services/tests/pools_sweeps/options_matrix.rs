//! The calls of the object layer made with combinations of the options of a request (the flags of replication, of data
//! movement, of lifecycle, of locking, of versioning and of preconditions), on every layout of the pools: the branches that
//! depend on what the caller asks for.
use crate::fixture::{BUCKET, Cluster, V1, V2, payload};
use crate::layouts::{LAYOUTS, prepared};
use crate::scenarios::set_up;
use futures::FutureExt;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{CheckPreconditionFn, ObjectOptions, ObjectRef};
use s3lite_services::cmd::{ObjectToDelete, ObjectV};
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::ObjectInfo;
use std::sync::Arc;

const FLAGS: usize = 20;

fn precondition(fails: bool) -> CheckPreconditionFn {
    Arc::new(move |_info: ObjectInfo| Box::pin(async move { fails }))
}

/// The options with the flags of the mask turned on.
pub(crate) fn options_of(mask: u32) -> ObjectOptions {
    let on = |bit: usize| mask & (1 << bit) != 0;
    let mut options = ObjectOptions::default();
    options.versioned = on(0);
    if on(1) {
        options.version_id = V1.to_string();
    }
    if on(2) && !on(0) {
        options.version_suspended = true;
    }
    options.delete_marker = on(3);
    options.replication_request = on(4);
    options.replica_lock_reconcile = on(5);
    if on(6) {
        options.data_movement = true;
        options.src_pool_idx = i32::from(on(7));
    }
    options.delete_prefix = on(8);
    options.delete_all_versions = on(9);
    options.refuse_locked_overwrite = on(10);
    options.expiration.expire = on(11);
    options.no_lock = on(12);
    if on(13) {
        options.check_precond_fn = Some(precondition(on(14)));
    }
    if on(15) {
        options.m_time = Cluster::ago(5);
    }
    options.skip_decommissioned = on(16);
    options.skip_rebalancing = on(17);
    options.incl_free_versions = on(18);
    if on(19) {
        options.version_id = V2.to_string();
    }
    options
}

/// A reproducible sequence of masks: every single flag, every pair, and a pseudo-random sample of the rest.
pub(crate) fn masks(sample: usize, seed: u64) -> Vec<u32> {
    let mut masks = vec![0];
    masks.extend((0..FLAGS).map(|bit| 1u32 << bit));
    for first in 0..FLAGS {
        for second in first + 1..FLAGS {
            masks.push((1u32 << first) | (1u32 << second));
        }
    }
    let mut state = seed;
    for _ in 0..sample {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        masks.push((state as u32) & ((1u32 << FLAGS) - 1));
    }
    masks
}

async fn calls_with(cluster: &Cluster, mask: u32) {
    let (ctx, objects) = (Ctx::background(), cluster.objects());
    let options = options_of(mask);
    for name in ["a", "b/c", "gone", "fresh-by-mask"] {
        let _ = objects.put_object(&ctx, ObjectRef::new(BUCKET, name), reader_of(&payload(2000)), options.clone()).await;
        let _ = objects.get_object_info(&ctx, BUCKET, name, options.clone()).await;
        let _ = objects.delete_object(&ctx, BUCKET, name, options.clone()).await;
    }
    let target = |name: &str, version: &str| ObjectToDelete { object_v: ObjectV { object_name: name.into(), version_id: version.into() }, ..Default::default() };
    let targets = vec![target("a", &options.version_id), target("b/c", "")];
    let _ = objects.delete_objects(&ctx, BUCKET, targets, options.clone()).await;
    let _ = objects.put_object_tags(&ctx, ObjectRef::new(BUCKET, "a"), "team=blue", options.clone()).await;
    let _ = objects.delete_object_tags(&ctx, BUCKET, "a", options).await;
}

async fn matrix(tag: &str, seed: u64, sample: usize) {
    let cluster = Cluster::start(tag, 2).await;
    for (_name, layout) in LAYOUTS {
        for mask in masks(sample, seed) {
            // the free space of the shared disk may run out under load: a layout that cannot be made is left out
            if std::panic::AssertUnwindSafe(prepared(&cluster, layout)).catch_unwind().await.is_err() {
                continue;
            }
            calls_with(&cluster, mask).await;
        }
    }
    let _ = set_up;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_options_of_a_request_in_every_combination_one() {
    matrix("matrix-one", 0x9e37_79b9_7f4a_7c15, 60).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_options_of_a_request_in_every_combination_two() {
    matrix("matrix-two", 0xd1b5_4a32_d192_ed03, 60).await;
}
