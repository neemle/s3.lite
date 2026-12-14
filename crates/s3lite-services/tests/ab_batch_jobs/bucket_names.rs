//! A stored batch job is checked again before it runs: a bucket of this server it names has to be a name the S3 front takes.
use crate::common::{root_credentials, submitter_of};
use crate::prelude::{
    BatchJobExpireFilter, BatchJobKeyRotateV1, BatchJobPrefix, BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateTarget, BatchJobReplicateV1, BatchJobRequest,
    ObjectOptions, batch_job_replicate_resource_remote,
};
use crate::start_authorized::{expire_job, info_of};
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

/// A replicate job between the two buckets; the side named `remote` is another server, the other one is this server.
fn replicate_job(server: &TestServer, source: &str, target: &str, remote: &str) -> BatchJobRequest {
    let credentials = BatchJobReplicateCredentials { access_key: "remoteaccess".into(), secret_key: "remotesecret123".into(), session_token: String::new() };
    let mut source = BatchJobReplicateSource { type_: batch_job_replicate_resource_remote(), bucket: source.into(), ..Default::default() };
    let mut target = BatchJobReplicateTarget { type_: batch_job_replicate_resource_remote(), bucket: target.into(), ..Default::default() };
    if remote == "source" {
        source.endpoint = "http://127.0.0.1:9".into();
        source.creds = credentials;
    } else {
        target.endpoint = "http://127.0.0.1:9".into();
        target.creds = credentials;
    }
    let replicate = BatchJobReplicateV1 { api_version: "v1".into(), source, target, ..Default::default() };
    BatchJobRequest { id: "job-replicate".into(), replicate: Some(replicate), submitter: Some(Arc::new(submitter_of(server, &root_credentials()))), ..Default::default() }
}

fn rotate_job(server: &TestServer, bucket: &str) -> BatchJobRequest {
    let rotate = BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: bucket.into(), ..Default::default() };
    BatchJobRequest { id: "job-rotate".into(), key_rotate: Some(rotate), submitter: Some(Arc::new(submitter_of(server, &root_credentials()))), ..Default::default() }
}

/// The stored jobs of every kind over the bucket that were not recorded as refused, one line each.
async fn jobs_not_refused(server: &TestServer, bucket: &str) -> Vec<String> {
    let jobs = [
        expire_job("job-expire", bucket, Some(submitter_of(server, &root_credentials()))),
        rotate_job(server, bucket),
        replicate_job(server, bucket, "remote", "target"),
        replicate_job(server, "remote", bucket, "source"),
    ];
    let mut wrong = Vec::new();
    for job in jobs {
        let mut info = info_of(&job);
        let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
        if !done || error.is_some() || !info.failed || info.failure_reason != format!("Bucket name invalid: {bucket}") {
            wrong.push(format!("{} of {bucket:?}: done {done}, failed {}, {:?}", job.type_(), info.failed, info.failure_reason));
        }
    }
    wrong
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_job_of_every_kind_is_refused_for_a_bucket_name_the_s3_front_refuses() {
    let server = TestServer::start("names-stored").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    let mut wrong = Vec::new();
    for bucket in [meta.clone(), format!("{meta}/config"), format!("{meta}-copy"), "Legacy_Archive".to_string(), String::new()] {
        wrong.extend(jobs_not_refused(&server, &bucket).await);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bucket_of_the_other_server_is_named_by_the_rules_of_that_server() {
    let server = TestServer::start("names-remote").await;
    for job in [replicate_job(&server, "bucket", "Legacy_Archive", "target"), replicate_job(&server, "Legacy_Archive", "bucket", "source")] {
        let mut info = info_of(&job);
        let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
        assert!(!done && error.is_none(), "{}", info.failure_reason);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_expire_job_leaves_the_system_volume_as_it_is() {
    let server = TestServer::start("names-expire-run").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    server.put_object(&meta, "names-probe/record", b"a record of the server").await;
    let mut job = expire_job("job-expire", &meta, Some(submitter_of(&server, &root_credentials())));
    let expire = job.expire.as_mut().unwrap();
    expire.prefix = BatchJobPrefix(vec!["names-probe/".to_string()]);
    expire.rules = vec![BatchJobExpireFilter { type_: "object".into(), ..Default::default() }];

    job.expire.as_ref().unwrap().start(&Ctx::background(), server.objects(), &job, server.app).await.expect("a refused job ends without an error");

    let kept = server.objects().get_object_info(&Ctx::background(), &meta, "names-probe/record", ObjectOptions::default()).await;
    assert!(kept.is_ok(), "the record of the server is still there: {:?}", kept.err());
}
