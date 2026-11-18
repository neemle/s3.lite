//! The batch job calls of the admin API: what a job definition needs, and what happens to a job that does not exist.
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
