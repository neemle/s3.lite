//! The heal call of the admin API: what it refuses, how a heal is started, polled by its client token, stopped and restarted.
use super::server::TestServer;

const OPTIONS: &str = r#"{"recursive":true,"dryRun":false}"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_that_names_a_bad_target_or_bad_options_is_refused() {
    let server = TestServer::start("heal-refused").await;
    let mut seen = Vec::new();
    for (what, path, body) in [
        ("invalid bucket", "/api/v1/heal/xx", OPTIONS),
        ("reserved bucket", "/api/v1/heal/.s3lite.sys", OPTIONS),
        ("both flags", "/api/v1/heal/docs?forceStart&forceStop", OPTIONS),
        ("token and start", "/api/v1/heal/docs?clientToken=t&forceStart", OPTIONS),
        ("body not json", "/api/v1/heal/docs", "not json"),
    ] {
        seen.push((what, server.post(path, body).await.status));
    }
    assert_eq!(seen, [("invalid bucket", 400), ("reserved bucket", 400), ("both flags", 400), ("token and start", 400), ("body not json", 400)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_is_started_polled_by_its_token_and_stopped() {
    let server = TestServer::start("heal-flow").await;
    server.make_bucket("docs").await;
    server.put_object("docs", "a/b.txt", b"payload").await;
    let started = server.post("/api/v1/heal/docs", OPTIONS).await;
    assert_eq!(started.status, 200, "{}", started.text());
    let token = started.json()["clientToken"].as_str().expect("the token of the heal").to_string();
    assert!(!token.is_empty());
    let mut finished = false;
    for _ in 0..40 {
        let status = server.post(&format!("/api/v1/heal/docs?clientToken={token}"), "").await;
        assert!(status.status == 200 || status.status == 400, "{} {}", status.status, status.text());
        if status.status == 200 && status.json()["Summary"] == "finished" {
            finished = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert!(finished, "the heal of one object finishes");
    let restarted = server.post("/api/v1/heal/docs/a/?forceStart", OPTIONS).await;
    assert_eq!(restarted.status, 200, "{}", restarted.text());
    let stopped = server.post("/api/v1/heal/docs/a/?forceStop", OPTIONS).await;
    assert_eq!(stopped.status, 200, "{}", stopped.text());
    let whole = server.post("/api/v1/heal", r#"{"recursive":true,"dryRun":true}"#).await;
    assert_eq!(whole.status, 200, "{}", whole.text());
    let again = server.post("/api/v1/heal", r#"{"recursive":true,"dryRun":true}"#).await;
    if again.status == 400 {
        assert!(again.text().contains("Heal is already running"), "a second heal of the same path says whose it is: {}", again.text());
    } else {
        assert!(again.json()["clientToken"].as_str().is_some_and(|token| !token.is_empty()), "a heal that ended is started again: {}", again.text());
    }
}
