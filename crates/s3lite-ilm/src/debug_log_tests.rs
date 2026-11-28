//! Exercise both values of the lifecycle debug switch, which is read once per process.
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_ctx::Ctx;
use crate::{eval_action_from_lifecycle, version_expiry_blocked};
use s3lite_types::cmd::ObjectInfo;
use std::process::Command;

const CHILD: &str = "S3LITE_ILM_DEBUG_UNIT_CHILD";
const TEST: &str = "debug_log_tests::lifecycle_debug_traces_follow_the_server_switch";

#[tokio::test]
async fn lifecycle_debug_traces_follow_the_server_switch() {
    if std::env::var_os(CHILD).is_some() {
        check_lifecycle_evaluation_and_hold().await;
        return;
    }

    for (mode, expected) in [("off", false), ("on", true)] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, "1")
            .env("_S3LITE_SERVER_DEBUG", mode)
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && stdout.contains("1 passed"), "debug {mode}: {stdout}\n{stderr}");
        assert_eq!(stderr.contains("lifecycle: Secondary scan:"), expected, "debug {mode}: {stderr}");
        assert_eq!(stderr.contains("o v(v1) is locked, not deleting"), expected, "debug {mode}: {stderr}");
    }
}

async fn check_lifecycle_evaluation_and_hold() {
    let document = br#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
        <Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter>
        <Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#;
    let configuration = lifecycle::parse_lifecycle_config(&document[..]).unwrap();
    let object = ObjectInfo {
        bucket: "b".into(), name: "o".into(), version_id: "v1".into(), ..Default::default()
    };
    let ctx = Ctx::background();
    let event = eval_action_from_lifecycle(&ctx, configuration, lock::Retention::default(), None, object.clone()).await;
    assert_eq!(event.action, lifecycle::NONE_ACTION, "a fresh object has nothing due");

    let mut held = object;
    held.user_defined.insert(lock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    let retention = lock::Retention { lock_enabled: true, ..Default::default() };
    assert!(version_expiry_blocked(&ctx, &retention, None, &held), "a version under legal hold is not expired");
}
