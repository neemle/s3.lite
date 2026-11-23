//! Upstream upstream #240: a lifecycle expiry delete (delete marker, noncurrent purge) replicates like any other delete.
//! The decision is taken inside `DeleteObject` (the `EvalMetadataFn` the expiry paths install); what the layer returns
//! as pending turns into the replication task these tests pin.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectInfo;
use s3lite_replication::bucket_replication::{REPLICATE_ILM_DELETE, ilm_expiry_replication_task};
use s3lite_replication::replication_ports::install_replication_scheduling;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::hub_ports::with_ilm_expiry_replication;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::bucket::replication;

fn pending_marker() -> ObjectInfo {
    ObjectInfo {
        name: "k".into(),
        version_id: "dm-1".into(),
        delete_marker: true,
        replication_status: replication::PENDING.clone(),
        ..Default::default()
    }
}

#[test]
fn an_expiry_delete_marker_pending_replication_becomes_a_marker_task() {
    let test_ilm_expiry_replication_task = ilm_expiry_replication_task("b", "k", &pending_marker()).expect("pending marker is queued");
    assert_eq!(test_ilm_expiry_replication_task.bucket, "b");
    assert_eq!(test_ilm_expiry_replication_task.deleted_object.object_name, "k");
    assert_eq!(test_ilm_expiry_replication_task.deleted_object.delete_marker_version_id, "dm-1");
    assert_eq!(test_ilm_expiry_replication_task.deleted_object.version_id, "", "a marker task names the marker, not a purged version");
    assert!(test_ilm_expiry_replication_task.deleted_object.delete_marker);
    assert!(!test_ilm_expiry_replication_task.is_version_purge());
    assert_eq!(test_ilm_expiry_replication_task.event_type, REPLICATE_ILM_DELETE);
}

#[test]
fn a_noncurrent_version_expiry_pending_purge_becomes_a_purge_task() {
    let oi = ObjectInfo {
        name: "k".into(),
        version_id: "v-7".into(),
        version_purge_status: replication::VERSION_PURGE_PENDING.clone(),
        ..Default::default()
    };
    let test_ilm_expiry_replication_task = ilm_expiry_replication_task("b", "k", &oi).expect("pending purge is queued");
    assert_eq!(test_ilm_expiry_replication_task.deleted_object.version_id, "v-7");
    assert_eq!(test_ilm_expiry_replication_task.deleted_object.delete_marker_version_id, "");
    assert!(test_ilm_expiry_replication_task.is_version_purge());
}

#[test]
fn an_expiry_without_a_positive_replication_decision_queues_nothing() {
    let mut object_info = pending_marker();
    object_info.replication_status = replication::StatusType(String::new());
    assert!(ilm_expiry_replication_task("b", "k", &object_info).is_none());
    object_info.replication_status = replication::COMPLETED.clone();
    assert!(ilm_expiry_replication_task("b", "k", &object_info).is_none(), "an already replicated marker is not queued again");
}

#[test]
fn the_expiry_options_carry_the_replication_evaluator_of_the_delete() {
    let mut options = ObjectOptions { versioned: true, ..Default::default() };
    assert!(options.eval_metadata_fn.is_none());
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    install_replication_scheduling(app);
    with_ilm_expiry_replication(app, &Ctx::background(), &mut options, "b", "k");
    assert!(options.eval_metadata_fn.is_some(), "DeleteObject decides the replication of the expiry under the object lock");
}
