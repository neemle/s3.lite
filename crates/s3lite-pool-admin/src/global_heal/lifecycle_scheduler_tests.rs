use super::*;
use crate::pool_admin_test_support::{
    EXPIRE_ARCHIVE, MOVING_BUCKET, TIERED_ID, TIERED_OBJECT, in_memory_pools, set_lifecycle, write_expired_restore,
};
use s3lite_ilm::{ExpiryTask, IlmSlots, new_expiry_state};
use s3lite_time::Timestamp;
use s3lite_types::cmd::VolInfo;

#[tokio::test]
async fn a_due_version_found_during_healing_is_dispatched_to_expiry() {
    let (scheduler, pool, ctx) = scheduler(EXPIRE_ARCHIVE).await;
    let expiry = new_expiry_state(ctx, pool.clone(), -1, pool.deps.app);
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    *expiry.workers.write() = Some(Arc::new(vec![sender]));
    pool.deps.ilm.set_expiry_state(expiry);
    let older = version(Timestamp::from_secs_nanos(1_700_000_000, 0));
    let fresh = version(Timestamp::now());

    scheduler.schedule("photos", &fresh.name, &fresh).await;
    assert!(receiver.try_recv().is_err());
    scheduler.schedule("photos", &older.name, &older).await;

    let operation = receiver.try_recv().unwrap().unwrap();
    let task = operation.as_any().downcast_ref::<ExpiryTask>().unwrap();
    assert_eq!(task.obj_info.name, "archive/image.jpg");
    assert_eq!(task.obj_info.mod_time, older.mod_time);
    assert_eq!(task.event.action, crate::internal::bucket::lifecycle::DELETE_ACTION);
    assert_eq!(task.src, LC_EVENT_SRC_HEAL);
}

#[tokio::test]
async fn a_heal_can_continue_when_no_expiry_worker_has_started() {
    let (scheduler, pool, _) = scheduler(EXPIRE_ARCHIVE).await;
    let due = version(Timestamp::from_secs_nanos(1_700_000_000, 0));
    scheduler.schedule("photos", &due.name, &due).await;
    assert!(pool.deps.ilm.expiry_state_now().is_none());
}

#[tokio::test]
async fn healing_removes_an_expired_restore_header_but_keeps_the_remote_reference() {
    let unrelated_expiry = EXPIRE_ARCHIVE.replace("<Prefix>archive/</Prefix>", "<Prefix>ordinary/</Prefix>");
    let (scheduler, pools, ctx) = scheduler(&unrelated_expiry).await;
    let restored = write_expired_restore(&pools, &ctx).await;
    let header = crate::internal::http::AMZ_RESTORE;
    let expiry = Timestamp::from_secs_nanos(1_700_086_400, 0);

    let options = ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let before = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(before.restore_expires, expiry);
    scheduler.schedule(MOVING_BUCKET, TIERED_OBJECT, &restored).await;

    let stored = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap();
    assert!(!stored.user_defined.contains_key(header));
    assert_eq!(stored.transitioned_object.name, restored.transitioned_obj_name);
    assert_eq!(stored.transitioned_object.version_id, restored.transition_version_id);
}

async fn scheduler(xml: &str) -> (LifecycleScheduler, Arc<ErasureServerPools>, Ctx) {
    let pools = in_memory_pools(
        1,
        &[VolInfo {
            name: "photos".into(),
            ..Default::default()
        }],
    );
    set_lifecycle(&pools, "photos", xml);
    let ctx = Ctx::background();
    let rules = BucketRules::load(&pools.server_pools[0].sets[0], &ctx, "photos")
        .await
        .unwrap();
    let scheduler = LifecycleScheduler {
        deps: pools.deps.clone(),
        ctx: ctx.clone(),
        rules: Arc::new(rules),
        object_layer: pools.clone(),
    };
    (scheduler, pools, ctx)
}

fn version(mod_time: Timestamp) -> FileInfo {
    FileInfo {
        name: "archive/image.jpg".into(),
        version_id: "c3aea852-cece-4690-a65b-f7047990e11e".into(),
        is_latest: true,
        mod_time,
        size: 256,
        ..Default::default()
    }
}
