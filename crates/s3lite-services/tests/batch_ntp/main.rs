//! A pull into a bucket that has a default retention, when the clock the retention is dated with is a time server nobody can
//! reach. The clock is read from the environment once per process, so the test runs itself again as a child process whose
//! environment names a host that does not exist.
use s3lite_ports::cmd::*;
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::*;
use std::collections::HashMap;
use std::process::Command;

const CHILD_MARKER: &str = "S3LITE_TEST_NTP_CHILD";
const TEST_NAME: &str = "a_default_retention_that_cannot_be_dated_fails_the_pull";

#[test]
fn a_default_retention_that_cannot_be_dated_fails_the_pull() {
    if std::env::var_os(CHILD_MARKER).is_some() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime");
        return runtime.block_on(pull_with_an_unusable_clock());
    }
    let output = Command::new(std::env::current_exe().expect("the test binary"))
        .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
        .env("S3LITE_NTP_SERVER", "no-such-host.invalid:123")
        .env(CHILD_MARKER, "1")
        .output()
        .expect("the test binary starts again");
    let report = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{report}");
    assert!(report.contains("1 passed"), "the child must have run the pull: {report}");
}

async fn pull_with_an_unusable_clock() {
    let server = TestServer::start("batch-ntp").await;
    server.make_bucket_with("dest", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await;
    let document = "<ObjectLockConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>3</Days></DefaultRetention></Rule></ObjectLockConfiguration>";
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&s3lite_ctx::Ctx::background(), "dest", OBJECT_LOCK_CONFIG, document.as_bytes().to_vec()).await.unwrap();
    let mut metadata: HashMap<String, String> = HashMap::new();
    assert!(batch_pull_object_lock(&server.app.buckets, "dest", &mut metadata).await.is_err());
}
