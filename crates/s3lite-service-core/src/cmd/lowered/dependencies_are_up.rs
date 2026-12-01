//! Items lowered out of `cmd/metrics_v2/part_02_impl_metrics_group_v2` so that the crates form a DAG (services split, phase A).

use crate::cmd::{AppState, MetricsDependencies, MetricsGroupOpts};

impl MetricsDependencies for AppState {
    /// Whether everything that the group depends on is up (a group whose dependencies are not up reports nothing).
    // `depend_global_background_heal_state` needs no check: the background heal state is a non-nilable Arc in Rust.
    fn dependencies_are_up(&self, opts: &MetricsGroupOpts) -> bool {
        let app = self;
        let host = app.host_ports();
        (!opts.depend_global_object_api || app.infra.object_layer().is_some())
            && (!opts.depend_global_auth_n_plugin || app.iam.auth_n_plugin.read().is_some())
            && (!opts.depend_global_site_replication_sys || app.repl.site_replication_sys.is_enabled())
            && (!opts.depend_global_notification_sys || app.notify.notification_sys.read().is_some())
            && (!opts.depend_global_kms || host.kms.kms().is_some())
            && (!opts.depend_global_iam_sys || app.iam.iam_sys.read().is_some())
            && (!opts.depend_global_lock_server || app.infra.lock_server.read().is_some())
            && (!opts.depend_global_is_dist_erasure || host.node.is_dist_erasure())
            && (!opts.depend_bucket_target_sys || app.repl.bucket_target_sys.read().is_some())
    }
}

#[cfg(test)]
#[path = "metrics_dependencies_tests.rs"]
mod metrics_dependencies_tests;
