//! The bucket names a submitted batch job may give for a bucket of this server: the ones the S3 front takes.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::{AuthCtx, BatchJobInfo, new_batch_job_submitter_with, parse_batch_job};
use crate::internal::{auth, kms};
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Resp};
use std::sync::Arc;

const REMOTE: &str = "    endpoint: http://127.0.0.1:9\n    credentials:\n      accessKey: remoteaccess\n      secretKey: remotesecret123\n";
/// What the management API answers for the error `InvalidBucketName`: its description, without the code.
const INVALID_BUCKET: &str = "The specified bucket is not valid.";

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
            if reply.status != 400 || !reply.text().contains(INVALID_BUCKET) {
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

/// The stored jobs of every kind over the bucket that were not recorded as refused at their start, one line each.
async fn not_refused_at_start(server: &TestServer, bucket: &str) -> Vec<String> {
    let root = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    let mut wrong = Vec::new();
    for (kind, definition) in definitions(bucket) {
        let mut job = parse_batch_job(definition.as_bytes()).expect("a definition with one section");
        job.id = "job-stored".into();
        job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(server.app), &root).expect("submitter")));
        let mut info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() };
        let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
        if !done || error.is_some() || !info.failed || info.failure_reason != format!("Bucket name invalid: {bucket}") {
            wrong.push(format!("{kind} of {bucket}: done {done}, failed {}, {:?}", info.failed, info.failure_reason));
        }
    }
    wrong
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_job_is_refused_at_its_start_for_a_bucket_name_the_s3_front_refuses() {
    let server = TestServer::start("batch-bucket-names-stored").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    let mut wrong = Vec::new();
    for bucket in [meta.clone(), format!("{meta}/config"), format!("{meta}-copy"), "Legacy_Archive".to_string()] {
        wrong.extend(not_refused_at_start(&server, &bucket).await);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Stored with an endpoint on both sides and credentials for the target alone, a job pushes from the source bucket of this server.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_job_that_pushes_from_this_server_is_judged_by_its_source_bucket() {
    let server = TestServer::start("batch-bucket-names-push").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    let source = format!("    type: s3lite\n    bucket: '{meta}'\n    endpoint: http://127.0.0.1:9\n");
    let definition = format!("replicate:\n  apiVersion: v1\n  source:\n{source}  target:\n    type: s3lite\n    bucket: 'remote'\n{REMOTE}");
    let root = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    let mut job = parse_batch_job(definition.as_bytes()).expect("a definition with one section");
    job.id = "job-push".into();
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(server.app), &root).expect("submitter")));
    let mut info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() };
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
    assert!(done && error.is_none() && info.failed, "done {done}, failed {}, {error:?}", info.failed);
    assert_eq!(info.failure_reason, format!("Bucket name invalid: {meta}"));
}

/// The other end of a replicate job: it has a region and a bucket without versioning.
fn other_server() -> HttpServer {
    HttpServer::start(|_, request| {
        let element = if request.target.contains("location") { "LocationConstraint" } else { "VersioningConfiguration" };
        Resp::text(200, &format!("<{element} xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"></{element}>"))
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn key_rotate_and_replicate_jobs_over_an_ordinary_bucket_are_taken() {
    let server = TestServer::start("batch-bucket-names-taken").await;
    let builtin = kms::new_builtin("batch-key", &[7u8; 32]).expect("the built-in KMS");
    *server.app.cells.cfg.kms.write() = Some(Arc::new(*builtin));
    server.make_bucket("docs.2026-archive").await;
    let other = other_server();
    let [_, (_, rotate), (_, push), (_, pull)] = definitions("docs.2026-archive");
    let rotate = format!("{rotate}  encryption:\n    type: sse-s3\n");
    for definition in [rotate, push, pull] {
        let definition = definition.replace("http://127.0.0.1:9", &other.base());
        let started = server.post("/api/v1/batch/jobs", definition.as_str()).await;
        assert_eq!(started.status, 200, "{definition}{}", started.text());
    }
}
