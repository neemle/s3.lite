//! The bucket names a submitted batch job may give for a bucket of this server: the ones the S3 front takes.
use super::server::TestServer;

const REMOTE: &str = "    endpoint: http://127.0.0.1:9\n    credentials:\n      accessKey: remoteaccess\n      secretKey: remotesecret123\n";

/// One definition of every kind of job, each naming `bucket` as the bucket of this server.
fn definitions(bucket: &str) -> [(&'static str, String); 4] {
    let side = |name: &str| format!("    type: s3lite\n    bucket: '{name}'\n");
    [
        ("expire", format!("expire:\n  apiVersion: v1\n  bucket: '{bucket}'\n")),
        ("key rotate", format!("keyrotate:\n  apiVersion: v1\n  bucket: '{bucket}'\n")),
        ("replicate from here", format!("replicate:\n  apiVersion: v1\n  source:\n{}  target:\n{}{REMOTE}", side(bucket), side("remote"))),
        ("replicate to here", format!("replicate:\n  apiVersion: v1\n  source:\n{}{REMOTE}  target:\n{}", side("remote"), side(bucket))),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_is_refused_for_a_bucket_name_the_s3_front_refuses() {
    let server = TestServer::start("batch-bucket-names").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    let mut wrong = Vec::new();
    for bucket in [meta.clone(), format!("{meta}/config"), format!("{meta}-copy"), "Legacy_Archive".to_string()] {
        for (kind, definition) in definitions(&bucket) {
            let reply = server.post("/api/v1/batch/jobs", definition.as_str()).await;
            if reply.status != 400 || !reply.text().contains("InvalidBucketName") {
                wrong.push(format!("{kind} of {bucket}: {} {}", reply.status, reply.text()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(server.get("/api/v1/batch/jobs").await.json()["jobs"].is_null(), "a refused job is not stored");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_over_an_ordinary_bucket_is_taken() {
    let server = TestServer::start("batch-bucket-names-ordinary").await;
    server.make_bucket("docs.2026-archive").await;
    let started = server.post("/api/v1/batch/jobs", definitions("docs.2026-archive")[0].1.as_str()).await;
    assert_eq!(started.status, 200, "{}", started.text());
}
