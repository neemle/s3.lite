use super::*;
use crate::admin_types;
use crate::cmd::iam_directory_tests::TestDirectory;
use crate::cmd::memory_objects_tests::MemoryObjects;
use crate::cmd::site_replication_types::{site_topology_tests::SiteTopology, target_health_tests::TargetHealth};
use crate::cmd::{NoPeers, new_local_locker};
use crate::internal::{config::identity::plugin, kms};
use s3lite_kernel::domain::kernel::{arn::new_iam_role_arn, net::parse_httpurl};
use std::sync::{Arc, atomic::Ordering};
use tokio_util::sync::CancellationToken;

fn appears_when_started(app: &AppState, requirement: MetricsGroupOpts, start_service: impl FnOnce()) {
    assert!(!app.dependencies_are_up(&requirement));
    start_service();
    assert!(app.dependencies_are_up(&requirement));
}

#[tokio::test]
async fn collectors_are_available_when_the_services_they_need_are_registered() {
    let app = Box::leak(Box::new(AppState::new()));
    appears_when_started(app, MetricsGroupOpts { depend_global_object_api: true, ..Default::default() }, || {
        app.infra.objects.svc_set(Some(Arc::new(MemoryObjects::new("records"))));
    });

    let stop = CancellationToken::new();
    appears_when_started(app, MetricsGroupOpts { depend_global_auth_n_plugin: true, ..Default::default() }, || {
        let plugin = plugin::new(stop.clone(), plugin::Args {
            url: Some(parse_httpurl("https://identity.example.test/validate").unwrap()),
            role_policy: "readonly".into(),
            role_arn: new_iam_role_arn("metrics-auth", "us-east-1").unwrap(),
            ..Default::default()
        }).unwrap();
        app.iam.set_authn_plugin(Some(plugin));
    });
    appears_when_started(app, MetricsGroupOpts { depend_global_site_replication_sys: true, ..Default::default() }, || {
        app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteTopology {
            deployment_id: "west".into(),
            info: admin_types::SiteReplicationInfo { enabled: true, ..Default::default() },
        })));
    });
    appears_when_started(app, MetricsGroupOpts { depend_global_notification_sys: true, ..Default::default() }, || {
        app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    });
    appears_when_started(app, MetricsGroupOpts { depend_global_kms: true, ..Default::default() }, || {
        app.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("metrics-key", &[13; 32]).unwrap())));
    });
    appears_when_started(app, MetricsGroupOpts { depend_global_iam_sys: true, ..Default::default() }, || {
        app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory { initialized: true, ..Default::default() })));
    });
    appears_when_started(app, MetricsGroupOpts { depend_global_lock_server: true, ..Default::default() }, || {
        app.infra.lock_server.svc_set(Some(Arc::new(new_local_locker(app))));
    });
    appears_when_started(app, MetricsGroupOpts { depend_global_is_dist_erasure: true, ..Default::default() }, || {
        app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    });
    appears_when_started(app, MetricsGroupOpts { depend_bucket_target_sys: true, ..Default::default() }, || {
        app.repl.bucket_target_sys.svc_set(Some(Arc::new(TargetHealth::default())));
    });
    stop.cancel();
}
