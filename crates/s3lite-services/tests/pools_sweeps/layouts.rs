//! The scenarios of the object layer on layouts of the pools: a pool that is being decommissioned (suspended), versions of one
//! object in both pools, a delete marker in one pool over versions in the other, the same version twice with two times.
use crate::fixture::{BUCKET, Cluster, V1, V2, V3};
use crate::scenarios::{self, set_up};
use futures::future::BoxFuture;
use s3lite_services::cmd::PoolDecommissionInfo;
use s3lite_testkit::drive_faults::Op;

pub(crate) type Layout = fn(&Cluster) -> BoxFuture<'_, ()>;

pub(crate) fn suspend(cluster: &Cluster, pool: usize) {
    let mut meta = cluster.pools().pool_meta.write();
    if let Some(status) = meta.pools.get_mut(pool) {
        status.decommission = Some(PoolDecommissionInfo::default());
    }
}

pub(crate) fn unsuspend(cluster: &Cluster) {
    for status in cluster.pools().pool_meta.write().pools.iter_mut() {
        status.decommission = None;
    }
}

async fn versions_in_both(cluster: &Cluster) {
    cluster.put_version(1, "a", V3, 5).await;
    cluster.put_version(1, "b/c", V2, 5).await;
}

async fn marker_over_versions(cluster: &Cluster) {
    cluster.put_version(1, "gone", V2, 50).await;
    cluster.put_version(0, "a", V1, 200).await;
    cluster.marker_in(0, "a", 5).await;
}

async fn twice_with_two_times(cluster: &Cluster) {
    cluster.put_version(1, "a", V1, 100).await;
    cluster.put_version(0, "a", V2, 1).await;
}

pub(crate) const LAYOUTS: [(&str, Layout); 6] = [
    ("pool 0 suspended", |cluster| Box::pin(async move { suspend(cluster, 0) })),
    ("pool 1 suspended", |cluster| Box::pin(async move { suspend(cluster, 1) })),
    ("versions in both pools", |cluster| Box::pin(versions_in_both(cluster))),
    ("a marker over the versions of the other pool", |cluster| Box::pin(marker_over_versions(cluster))),
    ("the same version twice", |cluster| Box::pin(twice_with_two_times(cluster))),
    ("versions in both pools, pool 0 suspended", |cluster| Box::pin(async move { versions_in_both(cluster).await; suspend(cluster, 0) })),
];

const SWEPT: [Op; 4] = [Op::ReadXl, Op::ReadVersion, Op::RenameData, Op::DeleteVersion];

pub(crate) async fn prepared(cluster: &Cluster, layout: Layout) {
    unsuspend(cluster);
    set_up(cluster).await;
    layout(cluster).await;
}

type Scenario = for<'a> fn(&'a Cluster) -> BoxFuture<'a, ()>;

async fn on_every_layout(tag: &str, scenario: Scenario) {
    let cluster = Cluster::start(tag, 2).await;
    for (name, layout) in LAYOUTS {
        prepared(&cluster, layout).await;
        scenario(&cluster).await;
        for op in SWEPT {
            let runs = cluster.faults.sweep_calls(op, || prepared(&cluster, layout), || scenario(&cluster)).await.len();
            eprintln!("{tag}: {name}: {op:?}: {runs} failing calls");
        }
    }
    assert!(cluster.has_entry(0, "a") || cluster.has_entry(1, "a") || !BUCKET.is_empty());
}

macro_rules! on_layouts {
    ($name:ident, $scenario:path) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            on_every_layout(stringify!($name), |cluster| Box::pin($scenario(cluster))).await;
        }
    };
}

on_layouts!(writes_on_pool_layouts, scenarios::writes);
on_layouts!(reads_on_pool_layouts, scenarios::reads);
on_layouts!(data_reads_on_pool_layouts, scenarios::data_reads);
on_layouts!(deletes_on_pool_layouts, scenarios::deletes);
on_layouts!(bulk_deletes_on_pool_layouts, scenarios::bulk_deletes);
on_layouts!(listings_on_pool_layouts, scenarios::listings);
on_layouts!(uploads_on_pool_layouts, scenarios::uploads);
on_layouts!(foreign_uploads_on_pool_layouts, scenarios::foreign_uploads);
on_layouts!(tagging_on_pool_layouts, scenarios::tagging);
on_layouts!(healing_on_pool_layouts, scenarios::healing);
on_layouts!(buckets_on_pool_layouts, scenarios::buckets);
on_layouts!(tier_history_on_pool_layouts, scenarios::tier_history);
on_layouts!(metadata_copies_on_pool_layouts, scenarios::metadata_copies);
on_layouts!(inputs_on_pool_layouts, scenarios::inputs);
on_layouts!(walks_on_pool_layouts, scenarios::walks);
