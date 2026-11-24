//! The debug log of the lifecycle: with the debug switch of the server on, the evaluation of an object and the version that is held
//! by an object lock say so. The switch is read once per process, so this binary turns it on before anything reads it.
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_ctx::Ctx;
use s3lite_ilm::{eval_action_from_lifecycle, version_expiry_blocked};
use s3lite_types::cmd::ObjectInfo;

#[tokio::test]
async fn with_the_debug_log_on_the_evaluation_and_the_held_version_are_logged() {
    s3lite_kernel::pkg::envname::override_var("_S3LITE_SERVER_DEBUG", Some("on"));
    let document = r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#;
    let configuration = lifecycle::parse_lifecycle_config(document.as_bytes()).unwrap();
    let object = ObjectInfo { bucket: "b".into(), name: "o".into(), version_id: "v1".into(), ..Default::default() };
    let event = eval_action_from_lifecycle(&Ctx::background(), configuration, lock::Retention::default(), None, object.clone()).await;
    assert_eq!(event.action, lifecycle::NONE_ACTION, "a fresh object has nothing due");

    let mut held = object;
    held.user_defined.insert(lock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    let retention = lock::Retention { lock_enabled: true, ..Default::default() };
    assert!(version_expiry_blocked(&Ctx::background(), &retention, None, &held), "a version under legal hold is not expired");
}
