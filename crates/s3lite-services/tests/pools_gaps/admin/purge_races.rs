//! A purge of all versions of a key that is overtaken: a write that lands between the approval of the versions and the read that
//! confirms them, and a caller that goes away while its batch authorizes the writes.
use crate::fixture::{BUCKET, Cluster, V1, V2, V3, payload};
use futures::FutureExt;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ExpirationOptions, ObjectOptions, ObjectRef};
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;

const EXPIRE_ALL_VERSIONS: &str = r#"<LifecycleConfiguration><Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>"#;

const DAYS_3: u64 = 3 * 24 * 3600;

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_that_finds_another_history_than_the_one_it_approved_keeps_the_key() {
    let cluster = Cluster::start("pa-purge-changed", 1).await;
    cluster.set_lifecycle(EXPIRE_ALL_VERSIONS).await;
    cluster.put_version(0, "o", V1, DAYS_3 + 200).await;
    cluster.put_version(0, "o", V2, DAYS_3 + 100).await;

    // the second read of the metadata of each drive is the confirmation: a write lands before it
    let pools = cluster.pools().arc();
    let landed = Arc::new(tokio::sync::OnceCell::new());
    let hook: DriveHook = Arc::new(move |_drive| {
        let (pools, landed) = (pools.clone(), landed.clone());
        async move {
            landed.get_or_init(|| async {
                let mut reader = reader_of(&payload(100));
                pools.server_pools[0].put_object(ObjectRef::new(BUCKET, "o"), &mut reader, Cluster::version_options(V3, DAYS_3 + 50)).await.expect("a newer write");
            }).await;
        }.boxed()
    });
    for drive in 0..crate::fixture::DRIVES {
        cluster.faults.inject(Rule::observing(Op::ReadXl, drive, hook.clone()).after(1).times(1));
    }
    let options = ObjectOptions { delete_all_versions: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };
    let purged = cluster.pools().delete_all_versions(&Ctx::background(), BUCKET, "o", options).await;
    cluster.faults.clear();
    assert!(purged.is_err(), "the history that was read is not the one that was approved");
    assert!(cluster.holds(0, "o", V1).await && cluster.holds(0, "o", V2).await && cluster.holds(0, "o", V3).await, "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_whose_caller_goes_away_while_the_batch_authorizes_the_writes_deletes_nothing() {
    let cluster = Cluster::start("pa-purge-authorize", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    let latest = cluster.put_version(0, "o", V2, 50).await;
    let ctx = Ctx::background().child();
    let canceler = ctx.clone();
    let authorize: Arc<dyn Fn(Vec<s3lite_types::cmd::ObjectInfo>) -> futures::future::BoxFuture<'static, anyhow::Result<()>> + Send + Sync> = Arc::new(move |_writes| {
        canceler.cancel();
        async { Ok(()) }.boxed()
    });
    let options = ObjectOptions {
        delete_all_versions: true,
        delete_all_latest: Some(Arc::new(DeleteAllMatch { version_id: V2.to_string(), mod_time: latest.mod_time })),
        delete_all_authorize: Some(authorize),
        ..Default::default()
    };
    let purged = cluster.pools().delete_all_versions(&ctx, BUCKET, "o", options).await;
    assert!(purged.is_err(), "the caller is gone before the first version is deleted");
    assert!(cluster.holds(0, "o", V1).await && cluster.holds(0, "o", V2).await);
}
