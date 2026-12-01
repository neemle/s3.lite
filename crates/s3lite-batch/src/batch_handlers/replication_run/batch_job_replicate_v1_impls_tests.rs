//! The client a replication job builds for the far end of the copy, and the two questions the job answers about itself
//! before it starts: what kind of endpoint it points at, and which prefixes of the source it will list.
#![warn(unused_must_use)]

use super::*;
use crate::tests::{Remote, Reply};
use crate::batch_handlers::constants::BATCH_REPL_JOB_API_VERSION;
use crate::{AppState, BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobPrefix};
use s3lite_ctx::Ctx;
use std::sync::Arc;

fn creds() -> BatchJobReplicateCredentials {
    BatchJobReplicateCredentials { access_key: "AKREMOTEPART".to_string(), secret_key: "secret-of-the-far-end".to_string(), ..Default::default() }
}

// A pull: the remote end is the source, the target is a bucket of this cluster.
fn pull(endpoint: &str, path: &str, prefixes: Vec<String>) -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { bucket: "photos".to_string(), endpoint: endpoint.to_string(), path: path.to_string(), creds: creds(), prefix: BatchJobPrefix(prefixes), ..Default::default() },
        target: crate::BatchJobReplicateTarget { bucket: "archive".to_string(), ..Default::default() },
        ..Default::default()
    }
}

// A push: the source is a bucket of this cluster, the remote end is the target.
fn push(endpoint: &str, path: &str) -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { bucket: "photos".to_string(), ..Default::default() },
        target: crate::BatchJobReplicateTarget { bucket: "archive".to_string(), endpoint: endpoint.to_string(), path: path.to_string(), creds: creds(), ..Default::default() },
        ..Default::default()
    }
}

// The far end of a job, ready to say where its bucket lives and that it is versioned.
fn far_end() -> Arc<Remote> {
    let far = Remote::new();
    far.answer("GET", "location", Reply::xml("<LocationConstraint>eu-west-1</LocationConstraint>"));
    far.answer("GET", "versioning", Reply::xml("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"));
    far
}

#[tokio::test]
async fn the_client_of_a_job_reaches_the_far_end_over_the_transport_of_the_process_state() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());

    let job = pull("https://source.example.com", "on", Vec::new());
    let core = job.connect(RemoteEndpoint::of_source(&job.source), &app.repl, "job-9").expect("a client for the source of the job");
    let versioning = core.get_bucket_versioning(&Ctx::background(), "photos").await.expect("the versioning of the remote bucket");
    assert!(versioning.enabled(), "the answer of the far end is what the job reads as the versioning of that bucket");

    let asked = far.requests();
    assert_eq!(asked.len(), 2, "the client first learns where the bucket lives and only then reads its versioning: {asked:?}");
    assert_eq!(asked[0].uri, "https://source.example.com/photos/?location=", "path style names the bucket in the path, and the scheme of the endpoint is kept: {}", asked[0].uri);
    assert_eq!(asked[1].uri, "https://source.example.com/photos/?versioning=", "the versioning of a bucket is a ?versioning request: {}", asked[1].uri);
    assert!(asked[1].agent.ends_with("s3lite-batch-jobs/v1 job-9"), "the far end is told which job of this cluster is asking: {}", asked[1].agent);
}

#[tokio::test]
async fn the_endpoint_of_the_target_is_used_by_a_push_and_is_reached_over_plain_http() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());

    let job = push("http://target.example.com", "off");
    let core = job.connect(RemoteEndpoint::of_target(&job.target), &app.repl, "job-3").expect("a client for the target of the job");
    core.get_bucket_versioning(&Ctx::background(), "archive").await.expect("the versioning of the remote bucket");

    let asked = far.requests();
    assert_eq!(asked.len(), 2, "the push asks the target, not the source: {asked:?}");
    assert_eq!(asked[0].uri, "http://archive.target.example.com/?location=", "the path style off of the job puts the bucket in the host instead of the path: {}", asked[0].uri);
    assert_eq!(asked[1].uri, "http://archive.target.example.com/?versioning=", "the endpoint of the job says http, so the client does not wrap the far end in TLS: {}", asked[1].uri);
}

#[test]
fn an_endpoint_that_is_not_a_url_leaves_the_job_without_a_client() {
    let app = AppState::new();
    let job = pull("source.example.com", "on", Vec::new());

    let error = job.connect(RemoteEndpoint::of_source(&job.source), &app.repl, "job-9").err().expect("an endpoint with no scheme has no host to connect to");
    let response = s3c::to_error_response(&error);
    assert_eq!(response.code, "InvalidEndpoint", "the client says what is wrong with the endpoint the job named: {response:?}");
}

#[test]
fn a_side_of_the_job_may_be_an_s3_service_instead_of_a_cluster() {
    let job = pull("https://source.example.com", "on", Vec::new());
    assert!(!job.involves_s3(), "a cluster-to-cluster job asks nothing S3-specific of the objects it copies");

    let mut job = pull("https://source.example.com", "on", Vec::new());
    job.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    assert!(job.involves_s3());

    let mut job = pull("https://source.example.com", "on", Vec::new());
    job.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    assert!(job.involves_s3());
}

#[test]
fn a_job_without_a_prefix_lists_the_whole_source_bucket() {
    let job = pull("https://source.example.com", "on", Vec::new());
    assert_eq!(job.listing_prefixes(), vec![String::new()], "no prefix in the job means one listing of everything");

    let job = pull("https://source.example.com", "on", vec!["2024/".to_string(), "2025/".to_string()]);
    assert_eq!(job.listing_prefixes(), vec!["2024/".to_string(), "2025/".to_string()], "every prefix the job names is listed on its own");
}

#[tokio::test]
async fn an_endpoint_that_is_not_a_url_never_gets_a_client() {
    let app = AppState::new();
    let job = pull("https://source.example.com\n", "on", Vec::new());

    let error = job.connect(RemoteEndpoint::of_source(&job.source), &app.repl, "job-9").expect_err("an endpoint with a control character is refused before a request is made");

    assert!(error.to_string().contains("invalid control character"), "the parse error says what is wrong with the endpoint: {error}");
}
