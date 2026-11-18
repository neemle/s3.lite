//! The configuration calls of the admin API: the whole configuration, the key-value calls with their validation, the
//! history and the help.
use super::server::{Reply, TestServer};

fn assert_client_error(reply: &Reply, message: &str) {
    assert_eq!(reply.status / 100, 4, "{} {}", reply.status, reply.text());
    assert!(reply.json()["error"].as_str().unwrap_or_default().contains(message), "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_names_one_target_the_default_target_or_all_of_them() {
    let server = TestServer::start("config-get").await;
    for key in ["api", "api:", "scanner"] {
        let reply = server.get(&format!("/api/v1/config/kv?key={key}")).await;
        assert_eq!(reply.status, 200, "{key}: {}", reply.text());
        assert!(reply.text().starts_with(key.trim_end_matches(':')), "{key}: {}", reply.text());
    }
    assert_client_error(&server.get("/api/v1/config/kv?key=nosuchsystem").await, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dynamic_change_applies_at_once_and_a_static_one_asks_for_a_restart() {
    let server = TestServer::start("config-set").await;
    let dynamic = server.put("/api/v1/config/kv", "api requests_max=64").await;
    assert_eq!((dynamic.status, dynamic.json()["restart"].as_bool()), (200, Some(false)), "{}", dynamic.text());
    assert!(server.get("/api/v1/config/kv?key=api").await.text().contains("requests_max=64"));
    let restart = server.put("/api/v1/config/kv", "region name=eu-west-1").await;
    assert_eq!((restart.status, restart.json()["restart"].as_bool()), (200, Some(true)), "{}", restart.text());
    let removed = server.delete("/api/v1/config/kv").await;
    assert_client_error(&removed, "");
    let reset = server.send(server.call("DELETE", "/api/v1/config/kv").body("api requests_max")).await;
    assert_eq!((reset.status, reset.json()["restart"].as_bool()), (200, Some(false)), "{}", reset.text());
    assert!(server.get("/api/v1/config/kv?key=api").await.text().contains("requests_max=0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_key_value_text_is_refused_with_the_reason() {
    let server = TestServer::start("config-bad").await;
    assert_client_error(&server.put("/api/v1/config/kv", "nosuchsystem a=b").await, "");
    assert_client_error(&server.put("/api/v1/config/kv", "api nosuchkey=1").await, "");
    assert_client_error(&server.put("/api/v1/config/kv", "api requests_max=many").await, "");
    assert_client_error(&server.send(server.call("DELETE", "/api/v1/config/kv").body("nosuchsystem")).await, "");
    assert_client_error(&server.send(server.call("DELETE", "/api/v1/config/kv").body("api nosuchkey")).await, "");
    let large = vec![b'a'; (2 << 20) as usize];
    assert_client_error(&server.put("/api/v1/config/kv", large.clone()).await, "");
    assert_client_error(&server.put("/api/v1/config", large).await, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_whole_configuration_is_exported_and_put_back() {
    let server = TestServer::start("config-whole").await;
    let exported = server.get("/api/v1/config").await;
    assert_eq!(exported.status, 200);
    assert!(exported.text().contains("api"), "{}", exported.text());
    assert_eq!(server.put("/api/v1/config", exported.body.to_vec()).await.status, 200);
    assert_client_error(&server.put("/api/v1/config", "nosuchsystem a=b").await, "");
    assert_client_error(&server.put("/api/v1/config", "api requests_max=many").await, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_lists_restores_and_clears_the_changes() {
    let server = TestServer::start("config-history").await;
    for requests in ["10", "20", "30"] {
        assert_eq!(server.put("/api/v1/config/kv", format!("api requests_max={requests}")).await.status, 200);
    }
    let all = server.get("/api/v1/config/history").await.json();
    assert_eq!(all.as_array().unwrap().len(), 3);
    let one = server.get("/api/v1/config/history?count=1").await.json();
    assert_eq!(one.as_array().unwrap().len(), 1);
    assert_client_error(&server.get("/api/v1/config/history?count=many").await, "invalid digit");

    let oldest = all.as_array().unwrap().iter().min_by_key(|entry| entry["createTime"].as_str().unwrap_or_default().to_string()).unwrap()["restoreId"].as_str().unwrap().to_string();
    assert_eq!(server.put(&format!("/api/v1/config/history/{oldest}"), "").await.status, 200);
    assert_client_error(&server.put("/api/v1/config/history/no-such-id", "").await, "");
    let remaining = server.get("/api/v1/config/history").await.json();
    assert_eq!(remaining.as_array().unwrap().len(), 2, "a restored entry leaves the history");
    let first = remaining[0]["restoreId"].as_str().unwrap();
    assert_eq!(server.delete(&format!("/api/v1/config/history/{first}")).await.status, 200);
    assert_eq!(server.delete("/api/v1/config/history/all").await.status, 200);
    assert_eq!(server.get("/api/v1/config/history").await.json().as_array().unwrap().len(), 0);
    assert_eq!(server.delete("/api/v1/config/history/no-such-id").await.status, 200, "deleting what is not there is not an error");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_help_describes_a_subsystem_and_its_keys() {
    let server = TestServer::start("config-help").await;
    let help = server.get("/api/v1/config/help?subSys=api&key=").await;
    assert_eq!(help.status, 200, "{}", help.text());
    assert_eq!(help.json()["subSys"], "api");
    let key = server.get("/api/v1/config/help?subSys=api&key=requests_max").await;
    assert_eq!(key.status, 200, "{}", key.text());
    let env = server.get("/api/v1/config/help?subSys=api&key=requests_max&env").await;
    assert_eq!(env.status, 200, "{}", env.text());
    assert_client_error(&server.get("/api/v1/config/help?subSys=nosuchsystem&key=").await, "");
}
