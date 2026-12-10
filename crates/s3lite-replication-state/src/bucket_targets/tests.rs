//! The liveness of the endpoints of the remote targets, the matching of a peer site to its target and the reading of the stored
//! target configuration.
use super::*;
use crate::*;
use crate::admin_types;
use crate::cmd::AppState;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::scripted_http::{Fake, Resp};
use std::sync::atomic::{AtomicU16, Ordering};

fn target(endpoint: &str, bucket: &str) -> admin_types::BucketTarget {
    admin_types::BucketTarget {
        source_bucket: "src".to_string(),
        endpoint: endpoint.to_string(),
        target_bucket: bucket.to_string(),
        type_: admin_types::REPLICATION_SERVICE,
        arn: format!("arn:s3lite:replication::{endpoint}:{bucket}"),
        ..Default::default()
    }
}

fn system(ctx: &Ctx) -> (&'static AppState, Arc<BucketTargetSys>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    (app, new_bucket_target_sys(ctx.clone(), app))
}

pub(super) fn target_registry_without_probes() -> BucketTargetSys {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let http = reqwest::Client::builder()
        .no_proxy()
        .tls_certs_only(std::iter::empty::<reqwest::Certificate>())
        .build()
        .unwrap();
    BucketTargetSys {
        rw_mutex: Default::default(),
        arn_remotes_map: Default::default(),
        targets_map: Default::default(),
        h_mutex: Default::default(),
        hc: Default::default(),
        hc_client: super::health_client::HealthClient { http: Arc::new(http) },
        a_mutex: Default::default(),
        arn_errs_map: Default::default(),
        repl: &app.repl,
        buckets: &app.buckets,
        app,
        me: std::sync::Weak::new(),
    }
}

mod targets_endpoint_tests;
mod target_health_tests;
