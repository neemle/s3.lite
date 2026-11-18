//! `EtcdClient`: the namespace, keys, prefixes, leases, watch and lock of the client, over the in-memory etcd, plus the gRPC
//! backend's behaviour against an address nobody listens on.
use crate::common::{cfg_for, dead_endpoint};
use crate::gateway::{b64, Gateway};
use s3lite_etcd::{EtcdClient, WatchEvent};
use std::time::Duration;

#[tokio::test]
async fn put_then_get_round_trips_the_value() {
    let gw = Gateway::start().await;
    let c = gw.client("");
    c.put("/p/key", b"value", None).await.unwrap();
    assert_eq!(gw.get("/p/key").as_deref(), Some("value"));
    assert_eq!(c.get("/p/key").await.unwrap().as_deref(), Some(&b"value"[..]));
    let put = &gw.calls("/v3/kv/put")[0].body;
    assert_eq!(put["key"], b64(b"/p/key"));
    assert_eq!(put["value"], b64(b"value"));
}

#[tokio::test]
async fn get_of_a_missing_key_is_none() {
    let gw = Gateway::start().await;
    assert_eq!(gw.client("").get("/absent").await.unwrap(), None);
}

#[tokio::test]
async fn get_matches_the_exact_key_only() {
    let gw = Gateway::start().await;
    gw.put("/p/key2", "other");
    assert_eq!(gw.client("").get("/p/key").await.unwrap(), None);
}

#[tokio::test]
async fn prefix_get_returns_only_keys_below_the_prefix_in_order() {
    let gw = Gateway::start().await;
    for (k, v) in [("/p/b", "2"), ("/p/a", "1"), ("/q/a", "3")] {
        gw.put(k, v);
    }
    let kvs = gw.client("").get_prefix("/p/", false).await.unwrap();
    let got: Vec<_> = kvs.iter().map(|kv| (kv.key.as_str(), kv.value.clone())).collect();
    assert_eq!(got, [("/p/a", b"1".to_vec()), ("/p/b", b"2".to_vec())]);
    assert_eq!(gw.calls("/v3/kv/range")[0].body["range_end"], b64(b"/p0"));
}

#[tokio::test]
async fn keys_only_reaches_the_server_and_drops_the_values() {
    let gw = Gateway::start().await;
    for k in ["/k/1", "/k/2", "/k/3"] {
        gw.put(k, "v");
    }
    let kvs = gw.client("").get_prefix("/k/", true).await.unwrap();
    assert_eq!(kvs.len(), 3);
    assert!(kvs.iter().all(|k| k.value.is_empty()));
    assert_eq!(gw.calls("/v3/kv/range")[0].body["keys_only"], true);
}

#[tokio::test]
async fn delete_and_prefix_delete_spare_siblings() {
    let gw = Gateway::start().await;
    for k in ["/d/1", "/d/2", "/e/1"] {
        gw.put(k, "v");
    }
    let c = gw.client("");
    c.delete("/d/1").await.unwrap();
    c.delete("/d/1").await.unwrap();
    gw.put("/d/9", "v");
    c.delete_prefix("/d/").await.unwrap();
    assert_eq!(gw.keys(), ["/e/1"]);
}

#[tokio::test]
async fn a_leased_put_is_bound_to_the_granted_lease_and_revoke_drops_it() {
    let gw = Gateway::start().await;
    let c = gw.client("");
    let lease = c.grant(60).await.unwrap();
    assert!(lease > 0);
    c.put("/l/key", b"v", Some(lease)).await.unwrap();
    assert_eq!(gw.lease_of("/l/key"), Some(lease));
    assert_eq!(gw.calls("/v3/lease/grant")[0].body["TTL"], "60");
    c.revoke(lease).await.unwrap();
    assert_eq!(gw.get("/l/key"), None, "revoking the lease deletes its keys");
}

#[tokio::test]
async fn the_namespace_is_added_to_every_key_and_stripped_from_every_answer() {
    let gw = Gateway::start().await;
    let c = gw.client("tenant1/");
    c.put("config/iam", b"v", None).await.unwrap();
    assert_eq!(gw.keys(), ["tenant1/config/iam"]);
    assert_eq!(gw.calls("/v3/kv/put")[0].body["key"], b64(b"tenant1/config/iam"));
    let kvs = c.get_prefix("config/", false).await.unwrap();
    assert_eq!(kvs[0].key, "config/iam");
    gw.put("other/config/iam", "x");
    c.delete("config/iam").await.unwrap();
    assert_eq!(gw.keys(), ["other/config/iam"]);
}

#[tokio::test]
async fn a_prefix_get_is_bounded_by_the_namespaced_prefix() {
    let gw = Gateway::start().await;
    let c = gw.client("ns/");
    gw.put("ns/a/1", "1");
    gw.put("ns/b/1", "2");
    gw.put("zz/a/1", "3");
    assert_eq!(c.get_prefix("a/", false).await.unwrap().len(), 1);
    assert_eq!(gw.calls("/v3/kv/range")[0].body["range_end"], b64(b"ns/a0"));
}

#[tokio::test]
async fn a_server_error_is_surfaced() {
    let gw = Gateway::start().await;
    gw.state.lock().fail = Some("boom".into());
    let c = gw.client("");
    assert_eq!(c.get("/x").await.unwrap_err().to_string(), "boom");
    assert_eq!(c.put("/x", b"v", None).await.unwrap_err().to_string(), "boom");
    assert_eq!(c.delete("/x").await.unwrap_err().to_string(), "boom");
    assert_eq!(c.grant(5).await.unwrap_err().to_string(), "boom");
}

#[tokio::test]
async fn endpoints_are_the_ones_of_the_backend() {
    let gw = Gateway::start().await;
    assert_eq!(gw.client("").endpoints(), vec![gw.endpoint]);
}

#[tokio::test]
async fn watch_reports_the_changes_below_the_prefix_without_the_namespace() {
    let gw = Gateway::start().await;
    let c = gw.client("ns/");
    let mut w = c.watch_prefix("iam/").await.unwrap();
    c.put("iam/users/a", b"1", None).await.unwrap();
    c.put("other/x", b"1", None).await.unwrap();
    c.delete("iam/users/a").await.unwrap();
    assert_eq!(w.next().await.unwrap().unwrap(), [WatchEvent::Put("iam/users/a".into())]);
    assert_eq!(w.next().await.unwrap().unwrap(), [WatchEvent::Delete("iam/users/a".into())]);
}

#[tokio::test]
async fn a_lock_excludes_the_next_taker_until_it_is_released() {
    let gw = Gateway::start().await;
    let c = gw.client("");
    let first = c.lock("locks/a", 30).await.unwrap();
    let c2 = c.clone();
    let second = tokio::spawn(async move { c2.lock("locks/a", 30).await.map(s3lite_etcd::EtcdLock::release).is_ok() });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!second.is_finished(), "the lock is taken");
    first.release().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_secs(5), second).await.unwrap().unwrap());
}

#[tokio::test]
async fn dropping_a_lock_revokes_its_lease() {
    let gw = Gateway::start().await;
    let c = gw.client("");
    let lock = c.lock("locks/b", 30).await.unwrap();
    assert_eq!(gw.state.lock().leases.len(), 1);
    drop(lock);
    for _ in 0..50 {
        if gw.state.lock().leases.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the lease of the dropped lock was not revoked");
}

#[tokio::test]
async fn an_unreachable_endpoint_is_an_error_not_a_hang() {
    // like clientv3.New with a DialTimeout: no member answers, so there is no client
    let error = EtcdClient::connect(&cfg_for(&dead_endpoint()), "").await.err().expect("no member answers");
    assert!(!error.to_string().is_empty());
}

#[tokio::test]
async fn the_client_is_the_config_store_of_the_quick_config() {
    use s3lite_config::pkg::quick::ConfigStore;
    let gw = Gateway::start().await;
    let c = gw.client("/p/");
    ConfigStore::put(&c, "config.json", b"{}").await.unwrap();
    assert_eq!(gw.get("/p/config.json").as_deref(), Some("{}"));
    assert_eq!(ConfigStore::get(&c, "config.json").await.unwrap().as_deref(), Some(&b"{}"[..]));
    assert_eq!(ConfigStore::endpoints(&c), c.endpoints());
}

#[test]
fn dropping_a_lock_outside_a_runtime_leaves_the_lease_to_expire() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let gw = runtime.block_on(Gateway::start());
    let lock = runtime.block_on(gw.client("").lock("locks/c", 30)).unwrap();
    drop(lock);
    assert_eq!(gw.state.lock().leases.len(), 1, "there is no runtime to revoke on");
}
