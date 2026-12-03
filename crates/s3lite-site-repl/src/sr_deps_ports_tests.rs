//! The slices of the process state that site replication reads as its collaborators.
use super::*;
use crate::{AppState, NoPeers, ObjectLayer};
use crate::site_replication::state_workflow_tests::ConfigObjects;
use s3lite_service_core::cmd::SrDeps;
use std::sync::Arc;

#[tokio::test]
async fn the_collaborators_of_the_dependencies_are_the_ones_the_process_state_holds() {
    let app = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(ConfigObjects::new());
    let layer: Arc<dyn ObjectLayer> = objects.clone();
    app.infra.objects.svc_set(Some(layer.clone()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));

    let deps = SrDeps::of(app);
    assert!(std::ptr::eq(deps.iam_sys(), &app.iam.iam_sys), "the identity store of the dependencies is the one of the state");
    assert!(std::ptr::eq(deps.bucket_metadata_sys(), &app.buckets.bucket_metadata_sys), "so is the bucket metadata store");
    assert!(std::ptr::eq(deps.notification_sys(), &app.notify.notification_sys), "and the notification system");
    assert!(std::ptr::eq(deps.dns_config(), app.host_ports().dns), "and the dns configuration the host ports carry");

    let held = deps.object_layer().expect("the object layer was installed");
    assert_eq!(Arc::as_ptr(&held).cast::<()>(), Arc::as_ptr(&layer).cast::<()>(), "the object layer of the dependencies is the one installed in the state");
    let empty = SrDeps::of(Box::leak(Box::new(AppState::new())));
    assert!(empty.object_layer().is_none(), "a state with no object layer has none for site replication either");
}
