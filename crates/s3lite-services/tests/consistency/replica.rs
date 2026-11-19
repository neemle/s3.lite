//! A replica write of a version that other pools hold copies of: once the write is committed, the other copies go.
use crate::fixture::{BUCKET, Cluster, V1, V2};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef};
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::services_server::reader_of;

fn replica_write(version_id: &str) -> ObjectOptions {
    ObjectOptions { replica_lock_reconcile: true, ..Cluster::version_options(version_id, 0) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replica_write_of_a_version_retires_its_older_copies_in_the_other_pools() {
    let cluster = Cluster::start("cons-replica-retire", 3).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 200).await;
    cluster.put_version(2, "o", V1, 100).await;
    cluster.put_version(1, "o", V2, 50).await;
    let data = b"the replica that replaces the copies";

    let written = cluster.objects().put_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), reader_of(data), replica_write(V1)).await.expect("the replica write");

    assert_eq!(written.version_id, V1);
    let mut holders = Vec::new();
    for pool in 0..3 {
        if cluster.holds(pool, "o", V1).await {
            holders.push(pool);
        }
    }
    assert_eq!(holders.len(), 1, "one copy of the version is left: {holders:?}");
    assert_eq!(cluster.get_in(holders[0], "o", V1).await.expect("the copy").size, data.len() as i64, "the copy that was written");
    assert!(cluster.holds(1, "o", V2).await, "another version is not touched");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replica_write_whose_older_copy_cannot_be_retired_reports_it() {
    let cluster = Cluster::start("cons-replica-retire-fails", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 200).await;
    // The write needs no delete of a version: only the retirement of the other copy does.
    cluster.break_pool(0, Op::DeleteVersion);
    cluster.break_pool(1, Op::DeleteVersion);

    cluster.objects().put_object(&Ctx::background(), ObjectRef::new(BUCKET, "o"), reader_of(b"replacement"), replica_write(V1)).await.expect_err("a stale copy must not be hidden behind a success");

    cluster.faults.clear();
}
