//! The v3 collectors over canned caches: what they report for the values a cache holds and what they leave out when a
//! cache cannot be loaded or has nothing yet. The values of a running node are the business of the scrape tests.

mod api;
mod iam;
mod log_targets;
mod notification;
mod reported_when;
mod without_erasure;

use crate::{AppState, CollectorPath, Loader, MetricValues, new_metric_groups, new_metric_values};
use s3lite_ctx::Ctx;

fn load_plain(app: &'static AppState, path: &'static str) -> MetricValues {
    let groups = new_metric_groups(app);
    let group = &groups.mg_map[&CollectorPath(path)];
    let Loader::Plain(load) = &group.loader else {
        panic!("expected a plain group at {path}");
    };
    let mut metrics = new_metric_values(group.descriptor_map.clone());
    load(&Ctx::background(), &mut metrics, group.cache.as_ref().unwrap()).unwrap();
    metrics
}

fn load_buckets(app: &'static AppState, path: &'static str, buckets: &[String]) -> MetricValues {
    let groups = new_metric_groups(app);
    let group = &groups.bucket_mg_map[&CollectorPath(path)];
    let Loader::Bucket(load) = &group.loader else {
        panic!("expected a bucket group at {path}");
    };
    let mut metrics = new_metric_values(group.descriptor_map.clone());
    load(&Ctx::background(), &mut metrics, group.cache.as_ref().unwrap(), buckets).unwrap();
    metrics
}

