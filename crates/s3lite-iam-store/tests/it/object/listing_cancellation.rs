use s3lite_types::reloc::iam::IAM_CONFIG_PREFIX;
use s3lite_types::reloc::iam::{get_policy_doc_path, new_policy_doc};
use crate::object::{audit_policy, local_objects};
use s3lite_ctx::Ctx;
use s3lite_iam_store::IAMObjectStore;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_iam_store::iam_object_store::config_item_lister::ConfigItemLister;
use s3lite_kernel::domain::kernel::miscutil::ItemOrErr;
use std::future::{Future, poll_fn};
use std::task::Poll;

async fn cancel_blocked_listing(store: IAMObjectStore) {
    let ctx = Ctx::background().child();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    sender.try_send(ItemOrErr { item: "audit/policy.json".into(), err: None })
        .ok().expect("the first result fits in the channel");
    let lister = ConfigItemLister {
        ctx: ctx.clone(),
        obj_api: store.obj_api.unwrap(),
        path_prefix: format!("{IAM_CONFIG_PREFIX}/policies/"),
        sender,
    };
    let mut run = std::pin::pin!(lister.run());
    poll_fn(|cx| {
        assert!(run.as_mut().poll(cx).is_pending(), "the walk is waiting for the consumer");
        Poll::Ready(())
    }).await;

    ctx.cancel();
    run.await;

    let delivered = receiver.try_recv().ok().expect("the first result was already delivered");
    assert_eq!(delivered.item, "audit/policy.json");
    assert!(delivered.err.is_none());
    assert!(receiver.recv().await.is_none());
}

#[tokio::test]
async fn canceling_a_backpressured_listing_discards_the_pending_object_name() {
    let (store, objects) = local_objects();
    let path = get_policy_doc_path("reports");
    let document = serde_json::to_vec(&new_policy_doc(audit_policy())).unwrap();
    let object = objects.insert(&path, document, Timestamp::from_secs_nanos(1_700_000_000, 0));
    objects.queue_walk_item(ItemOrErr { item: object, err: None });

    cancel_blocked_listing(store).await;
}

#[tokio::test]
async fn canceling_a_backpressured_listing_discards_the_pending_walk_error() {
    let (store, objects) = local_objects();
    objects.fail_next_walk_item(StorageError::FaultyDisk);

    cancel_blocked_listing(store).await;
}
