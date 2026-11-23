//! The batch job calls of the admin API: what a job definition needs, and what happens to a job that does not exist.
use s3lite_services::cmd::BatchSlots;
use super::server::TestServer;

const EXPIRE_JOB: &str = "expire:\n  apiVersion: v1\n  bucket: docs\n  prefix: logs/\n  rules:\n    - type: object\n      name: \"*.tmp\"\n      olderThan: 24h\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_jobs_lists_none_and_knows_no_job() {
    let server = TestServer::start("batch-empty").await;
    let listed = server.get("/api/v1/batch/jobs").await;
    assert_eq!((listed.status, listed.json()["jobs"].is_null()), (200, true), "{}", listed.text());
    assert_eq!(server.get("/api/v1/batch/jobs?jobType=replicate").await.status, 200);
    let mut statuses = Vec::new();
    for (method, path) in [("GET", "/api/v1/batch/jobs/nojob"), ("GET", "/api/v1/batch/jobs/replicate-nojob"), ("GET", "/api/v1/batch/jobs/nojob/status"), ("DELETE", "/api/v1/batch/jobs/nojob")] {
        statuses.push((method, path, server.send(server.call(method, path)).await.status));
    }
    assert_eq!(statuses, [
        ("GET", "/api/v1/batch/jobs/nojob", 404),
        ("GET", "/api/v1/batch/jobs/replicate-nojob", 404),
        ("GET", "/api/v1/batch/jobs/nojob/status", 500),
        ("DELETE", "/api/v1/batch/jobs/nojob", 200),
    ]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_definition_is_checked_before_it_is_queued() {
    let server = TestServer::start("batch-start").await;
    let mut statuses = Vec::new();
    for (what, body) in [("not yaml", ": : :"), ("no section", "apiVersion: v1
"), ("two sections", "expire:
  apiVersion: v1
  bucket: docs
keyrotate:
  apiVersion: v1
")] {
        let reply = server.post("/api/v1/batch/jobs", body).await;
        statuses.push((what, reply.status));
    }
    assert_eq!(statuses, [("not yaml", 500), ("no section", 400), ("two sections", 400)]);
    let no_bucket = server.post("/api/v1/batch/jobs", EXPIRE_JOB).await;
    assert_eq!(no_bucket.status, 500, "{}", no_bucket.text());
    server.make_bucket("docs").await;
    let started = server.post("/api/v1/batch/jobs", EXPIRE_JOB).await;
    assert_eq!(started.status, 200, "{}", started.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_started_job_is_listed_described_reported_and_canceled() {
    let server = TestServer::start("batch-flow").await;
    server.make_bucket("docs").await;
    let started = server.post("/api/v1/batch/jobs", EXPIRE_JOB).await;
    assert_eq!(started.status, 200, "{}", started.text());
    let id = started.json()["id"].as_str().expect("the id of the job").to_string();
    let path_id = id.replace(':', "%3A");
    assert!(id.starts_with("expire-"), "{id}");
    let listed = server.get("/api/v1/batch/jobs").await.json();
    assert!(listed["jobs"].as_array().is_some_and(|jobs| jobs.iter().any(|job| job["id"] == id.as_str())), "{listed}");
    let only_replicate = server.get("/api/v1/batch/jobs?jobType=replicate").await.json();
    assert!(only_replicate["jobs"].is_null(), "{only_replicate}");
    let described = server.get(&format!("/api/v1/batch/jobs/{path_id}")).await;
    assert_eq!(described.status, 200, "{}", described.text());
    assert!(described.text().contains("expire"), "{}", described.text());
    let status = server.get(&format!("/api/v1/batch/jobs/{path_id}/status")).await;
    assert_eq!(status.status, 200, "{}", status.text());
    let canceled = server.delete(&format!("/api/v1/batch/jobs/{path_id}")).await;
    assert!(canceled.status == 200 || canceled.status == 400, "{} {}", canceled.status, canceled.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_has_no_job_pool_yet_refuses_to_queue_or_cancel_a_job() {
    let server = TestServer::start("batch-nopool").await;
    server.make_bucket("docs").await;
    server.app.batch.set_batch_pool(None);
    let started = server.post("/api/v1/batch/jobs", EXPIRE_JOB).await;
    assert_eq!(started.status / 100, 4, "{}", started.text());
    assert!(server.get("/api/v1/batch/jobs").await.json()["jobs"].is_null(), "a job that was not queued leaves no manifest");
    let canceled = server.delete("/api/v1/batch/jobs/expire-abc").await;
    assert_eq!(canceled.status, 400, "{}", canceled.text());
}
