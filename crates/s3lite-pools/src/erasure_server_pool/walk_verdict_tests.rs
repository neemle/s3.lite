//! The verdict of the walk that proves a bucket empty, in every state its two inputs can be in together. The verdict waits on
//! the end of the context and on the results at once and takes whichever is ready first; when both are ready, which of them
//! is polled first is random, so each state is asked many times and the verdict has to be the same every time.
use crate::erasure_server_pool::pool_fixture_tests::{WRITABLE_BUCKET, writable_pools};
use crate::{BucketNotEmpty, ErasureServerPools, ItemOrErr, ObjectInfo};
use anyhow::Result;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc::{Receiver, channel};

const ASKED: usize = 256;

/// The results of a walk that sent `found` and then ended.
fn results_of(found: Option<ItemOrErr<ObjectInfo>>) -> Receiver<ItemOrErr<ObjectInfo>> {
    let (results, received) = channel::<ItemOrErr<ObjectInfo>>(1);
    if let Some(found) = found {
        results.try_send(found).expect("the results hold one item");
    }
    received
}

fn an_object() -> ItemOrErr<ObjectInfo> {
    ItemOrErr { item: ObjectInfo { name: "kept".to_string(), ..Default::default() }, err: None }
}

async fn verdict(pools: &ErasureServerPools, ctx: &Ctx, found: Option<ItemOrErr<ObjectInfo>>) -> Result<()> {
    pools.walk_verdict(ctx, WRITABLE_BUCKET, results_of(found)).await
}

#[tokio::test]
async fn a_walk_that_ended_without_a_name_in_a_live_context_proves_the_bucket_empty() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();

    for _ in 0..ASKED {
        verdict(&pools, &ctx, None).await.expect("the walk ran to its end and sent nothing");
    }
}

#[tokio::test]
async fn a_walk_that_sent_a_name_in_a_live_context_refuses_the_delete_of_the_bucket() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();

    for _ in 0..ASKED {
        let error = verdict(&pools, &ctx, Some(an_object())).await.expect_err("the bucket holds a name");
        assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error:#}");
    }
}

#[tokio::test]
async fn a_walk_whose_context_was_cancelled_never_proves_the_bucket_empty_whichever_input_is_read_first() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();
    ctx.cancel();

    for _ in 0..ASKED {
        let error = verdict(&pools, &ctx, None).await.expect_err("a walk that was cut short proves nothing");
        assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    }
}

#[tokio::test]
async fn a_name_found_by_a_walk_whose_context_was_cancelled_is_not_read_as_the_content_of_the_bucket() {
    let (pools, _) = writable_pools(1, 4);
    let ctx = Ctx::background().child();
    ctx.cancel();

    for _ in 0..ASKED {
        let error = verdict(&pools, &ctx, Some(an_object())).await.expect_err("a walk that was cut short proves nothing");
        assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
        assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_none(), "{error:#}");
    }
}
