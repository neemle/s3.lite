//! A second heal of a path on a server that is no cluster node: it is handed the token of the heal that runs, without a node.
use super::server::TestServer;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn a_second_heal_of_the_same_path_gets_the_plain_token_of_the_heal_that_runs() {
    let server = TestServer::start("heal-running-single").await;
    server.make_bucket("docs").await;
    for index in 0..150 {
        server.put_object("docs", &format!("objects/{index:03}"), b"payload").await;
    }
    let started = server.post("/api/v1/heal/docs", r#"{"recursive":true}"#).await;
    assert_eq!(started.status, 200, "{}", started.text());
    let token = started.json()["clientToken"].as_str().expect("the token").to_string();
    assert!(!token.contains(':'), "a single server has no node to name in the token: {token}");
    let mut again = None;
    for _ in 0..200 {
        let reply = server.post("/api/v1/heal/docs", r#"{"recursive":true}"#).await;
        if reply.status == 200 && reply.json()["clientToken"].as_str() == Some(token.as_str()) {
            again = Some(reply);
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(again.is_some(), "a heal that runs hands out its token");
}
