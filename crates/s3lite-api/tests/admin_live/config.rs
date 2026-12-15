//! The server config: the key/value settings, the whole config as text, its history and the help of its keys.
use crate::support::{Admin, Call, Keys};
use serde_json::Value;

async fn set(admin: &Admin, line: &str) -> Value {
    admin
        .send(Call::admin("PUT", "/config/kv").body(line))
        .await
        .done()
        .json()
}

async fn setting(admin: &Admin, key: &str) -> String {
    admin
        .send(Call::admin("GET", "/config/kv").query("key", key))
        .await
        .done()
        .text()
}

async fn history(admin: &Admin) -> Vec<Value> {
    let listed = admin
        .send(Call::admin("GET", "/config/history").query("count", "20"))
        .await
        .done()
        .json();
    listed.as_array().cloned().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dynamic_setting_is_applied_read_and_reset() {
    let admin = Admin::start("config-dynamic").await;
    let reply = set(&admin, "scanner speed=slow").await;
    assert_eq!(reply["restart"], false, "{reply}");
    assert!(setting(&admin, "scanner").await.contains("speed=slow"));
    assert!(setting(&admin, "scanner:").await.contains("scanner"));
    admin
        .send(Call::admin("DELETE", "/config/kv").body("scanner speed"))
        .await
        .done();
    assert!(!setting(&admin, "scanner").await.contains("speed=slow"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_static_setting_asks_for_a_restart() {
    let admin = Admin::start("config-static").await;
    let reply = set(&admin, "region name=site-one").await;
    assert_eq!(reply["restart"], true, "{reply}");
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_that_can_not_be_read_or_applied_are_refused() {
    let admin = Admin::start("config-bad").await;
    for line in [
        "nosuchsubsystem key=value",
        "scanner speed=nonsense",
        "scanner nosuchkey=1",
        "",
    ] {
        let reply = admin.send(Call::admin("PUT", "/config/kv").body(line)).await;
        assert!(reply.status >= 400, "{line:?}: {}", reply.text());
    }
    let unknown = Call::admin("DELETE", "/config/kv").body("nosuchsubsystem");
    assert!(admin.send(unknown).await.status >= 400);
    let missing = Call::admin("GET", "/config/kv").query("key", "nosuchsubsystem");
    assert!(admin.send(missing).await.status >= 400);
    let large = Call::admin("PUT", "/config/kv").body(vec![b'a'; 2 << 20]);
    assert!(admin.send(large).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_keeps_the_changes_which_are_restored_and_cleared() {
    let admin = Admin::start("config-history").await;
    set(&admin, "scanner speed=slow").await;
    set(&admin, "scanner speed=fast").await;
    let entries = history(&admin).await;
    assert!(entries.len() >= 2, "{entries:?}");
    let slow = entries
        .iter()
        .find(|entry| entry["data"].as_str().is_some_and(|data| data.contains("slow")));
    let id = slow
        .and_then(|entry| entry["restoreId"].as_str())
        .expect("the entry of the first change")
        .to_string();
    admin
        .send(Call::admin("PUT", &format!("/config/history/{id}")))
        .await
        .done();
    assert!(
        history(&admin)
            .await
            .iter()
            .all(|entry| entry["restoreId"] != id.as_str())
    );
    admin.send(Call::admin("DELETE", "/config/history/all")).await.done();
    assert!(history(&admin).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn history_entries_that_do_not_exist_are_refused() {
    let admin = Admin::start("config-history-bad").await;
    let restore = Call::admin("PUT", "/config/history/00000000-0000-0000-0000-000000000000");
    assert!(admin.send(restore).await.status >= 400);
    let count = Call::admin("GET", "/config/history").query("count", "many");
    assert!(admin.send(count).await.status >= 400);
    set(&admin, "scanner speed=slow").await;
    let id = history(&admin).await[0]["restoreId"]
        .as_str()
        .expect("an id")
        .to_string();
    admin
        .send(Call::admin("DELETE", &format!("/config/history/{id}")))
        .await
        .done();
    assert!(history(&admin).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_exported_config_is_accepted_again() {
    let admin = Admin::start("config-export").await;
    let exported = admin.get("/config").await.done().text();
    assert!(exported.contains("scanner"), "{exported}");
    admin.send(Call::admin("PUT", "/config").body(exported)).await.done();
    assert!(!history(&admin).await.is_empty());
    let broken = Call::admin("PUT", "/config").body("nosuchsubsystem key=value");
    assert!(admin.send(broken).await.status >= 400);
    let invalid = Call::admin("PUT", "/config").body("scanner speed=nonsense");
    assert!(admin.send(invalid).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_help_names_the_keys_of_a_subsystem() {
    let admin = Admin::start("config-help").await;
    let help = |sub_sys: &'static str, key: &'static str| {
        Call::admin("GET", "/config/help")
            .query("subSys", sub_sys)
            .query("key", key)
    };
    let scanner = admin.send(help("scanner", "")).await.done().text();
    assert!(scanner.contains("speed"), "{scanner}");
    let speed = admin
        .send(help("scanner", "speed").query("env", ""))
        .await
        .done()
        .text();
    assert!(speed.contains("SPEED"), "{speed}");
    admin.send(help("", "")).await.done();
    assert!(admin.send(help("nosuchsubsystem", "")).await.status >= 400);
    assert!(admin.send(help("scanner", "nosuchkey")).await.status >= 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_without_policy_reads_no_config() {
    let admin = Admin::start("config-denied").await;
    admin.server.add_user("alice", "alice-secret-key-1", None).await;
    let alice = Keys::new("alice", "alice-secret-key-1");
    for (method, path) in [("GET", "/config"), ("PUT", "/config"), ("GET", "/config/history")] {
        admin.send_as(&alice, Call::admin(method, path)).await.refused(403);
    }
}
