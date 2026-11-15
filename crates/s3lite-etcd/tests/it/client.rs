//! `pkg::etcd::clientv3`: the adapter over the gateway client, driven against the fake gateway.
use crate::common::{cfg_for, client_for, dead_endpoint};
use crate::gateway::{b64, Gateway};
use s3lite_etcd::pkg::etcd::clientv3::{self, WithKeysOnly, WithLease, WithLimit, WithPrefix};

#[tokio::test]
async fn put_then_get_round_trips_the_value_through_base64_json() {
    let gw = Gateway::start().await;
    let c = client_for(&gw).await;
    c.Put("/a/b", "hello \u{1F600}", ()).await.unwrap();
    assert_eq!(gw.get("/a/b").as_deref(), Some("hello \u{1F600}"));
    let r = c.Get("/a/b", ()).await.unwrap();
    assert_eq!(r.Count, 1);
    assert_eq!(r.Kvs.len(), 1);
    assert_eq!(r.Kvs[0].Key, b"/a/b");
    assert_eq!(r.Kvs[0].Value, "hello \u{1F600}".as_bytes());
    // the wire form of the put: base64 key and value, no lease
    let put = &gw.calls("/v3/kv/put")[0].body;
    assert_eq!(put["key"], b64(b"/a/b"));
    assert!(put.get("lease").is_none());
}

#[tokio::test]
async fn get_of_a_missing_key_has_count_zero_and_no_kvs() {
    let gw = Gateway::start().await;
    let c = client_for(&gw).await;
    let r = c.Get("/nope", ()).await.unwrap();
    assert_eq!(r.Count, 0);
    assert!(r.Kvs.is_empty());
}

#[tokio::test]
async fn prefix_get_returns_only_keys_below_the_prefix_in_order() {
    let gw = Gateway::start().await;
    for (k, v) in [("/p/b", "2"), ("/p/a", "1"), ("/q/a", "3"), ("/p", "0")] {
        gw.put(k, v);
    }
    let c = client_for(&gw).await;
    let r = c.Get("/p/", WithPrefix()).await.unwrap();
    let keys: Vec<String> = r
        .Kvs
        .iter()
        .map(|k| String::from_utf8_lossy(&k.Key).to_string())
        .collect();
    assert_eq!(keys, ["/p/a", "/p/b"]);
    assert_eq!(r.Count, 2);
    // the range end of a prefix is the prefix with its last byte incremented
    assert_eq!(gw.calls("/v3/kv/range")[0].body["range_end"], b64(b"/p0"));
}

#[tokio::test]
async fn limit_and_keys_only_reach_the_server() {
    let gw = Gateway::start().await;
    for k in ["/k/1", "/k/2", "/k/3"] {
        gw.put(k, "v");
    }
    let c = client_for(&gw).await;
    let r = c
        .Get("/k/", vec![WithPrefix(), WithLimit(2), WithKeysOnly()])
        .await
        .unwrap();
    assert_eq!(r.Kvs.len(), 2);
    assert_eq!(r.Count, 3, "count is the total, not the page");
    assert!(r.Kvs.iter().all(|k| k.Value.is_empty()));
    let body = &gw.calls("/v3/kv/range")[0].body;
    assert_eq!(body["limit"], "2");
    assert_eq!(body["keys_only"], true);
}

#[tokio::test]
async fn delete_reports_how_many_keys_went_and_prefix_delete_spares_siblings() {
    let gw = Gateway::start().await;
    for k in ["/d/1", "/d/2", "/e/1"] {
        gw.put(k, "v");
    }
    let c = client_for(&gw).await;
    assert_eq!(c.Delete("/d/1", ()).await.unwrap().Deleted, 1);
    assert_eq!(
        c.Delete("/d/1", ()).await.unwrap().Deleted,
        0,
        "deleting twice finds nothing"
    );
    gw.put("/d/9", "v");
    assert_eq!(c.Delete("/d/", WithPrefix()).await.unwrap().Deleted, 2);
    assert_eq!(gw.keys(), ["/e/1"]);
}

#[tokio::test]
async fn a_leased_put_is_bound_to_the_granted_lease_and_revoke_drops_it() {
    let gw = Gateway::start().await;
    let c = client_for(&gw).await;
    let lease = c.Grant(60).await.unwrap();
    assert_eq!(lease.TTL, 60);
    assert!(lease.ID > 0);
    c.Put("/l/key", "v", WithLease(lease.ID)).await.unwrap();
    assert_eq!(gw.lease_of("/l/key"), Some(lease.ID));
    assert_eq!(gw.calls("/v3/lease/grant")[0].body["TTL"], "60");
    c.Revoke(lease.ID).await.unwrap();
    assert_eq!(gw.get("/l/key"), None, "revoking the lease deletes its keys");
}

#[tokio::test]
async fn keep_alive_once_renews_a_live_lease_and_rejects_an_unknown_one() {
    let gw = Gateway::start().await;
    let c = client_for(&gw).await;
    let lease = c.Grant(30).await.unwrap();
    let r = c.KeepAliveOnce(lease.ID).await.unwrap();
    assert_eq!((r.ID, r.TTL), (lease.ID, 30));
    let err = c.KeepAliveOnce(424242).await.unwrap_err().to_string();
    assert_eq!(err, "etcdserver: requested lease not found");
}

#[tokio::test]
async fn keep_alive_streams_renewals_until_the_lease_is_gone() {
    let gw = Gateway::start().await;
    let c = client_for(&gw).await;
    let lease = c.Grant(3).await.unwrap();
    let mut rx = c.KeepAlive(lease.ID).await.unwrap();
    let first = rx.recv().await.expect("one renewal arrives");
    assert_eq!((first.ID, first.TTL), (lease.ID, 3));
    c.Revoke(lease.ID).await.unwrap();
    // the next renewal fails, the channel closes
    while rx.recv().await.is_some() {}
}

#[tokio::test]
async fn endpoints_are_reported_as_configured_and_close_is_harmless() {
    let gw = Gateway::start().await;
    let c = client_for(&gw).await;
    assert_eq!(c.Endpoints(), vec![gw.endpoint.clone()]);
    c.Close();
    c.Close();
    c.Put("/after/close", "v", ()).await.unwrap();
    assert_eq!(
        gw.get("/after/close").as_deref(),
        Some("v"),
        "Close keeps the HTTP backend usable"
    );
}

#[tokio::test]
async fn a_server_error_is_surfaced_with_the_etcdserver_prefix() {
    let gw = Gateway::start().await;
    gw.state.lock().fail = Some((500, "boom".into()));
    let c = client_for(&gw).await;
    assert_eq!(c.Get("/x", ()).await.unwrap_err().to_string(), "etcdserver: boom");
    assert_eq!(c.Put("/x", "v", ()).await.unwrap_err().to_string(), "etcdserver: boom");
    assert_eq!(c.Delete("/x", ()).await.unwrap_err().to_string(), "etcdserver: boom");
    gw.state.lock().fail = Some((400, "etcdserver: key is not provided".into()));
    assert_eq!(
        c.Get("/x", ()).await.unwrap_err().to_string(),
        "etcdserver: key is not provided"
    );
}

#[tokio::test]
async fn an_unreachable_endpoint_is_an_error_not_a_hang() {
    // like clientv3.New with a DialTimeout: no endpoint answers, so there is no client
    let err = clientv3::New(cfg_for(&dead_endpoint()))
        .await
        .err()
        .expect("must fail")
        .to_string();
    assert_eq!(err, "context deadline exceeded");
    let none = clientv3::New(clientv3::Config::default())
        .await
        .err()
        .expect("must fail")
        .to_string();
    assert_eq!(none, "etcdclient: no available endpoints");
}

#[tokio::test]
async fn the_client_fails_over_to_the_next_endpoint() {
    let gw = Gateway::start().await;
    let mut cfg = cfg_for(&dead_endpoint());
    cfg.Endpoints.push(gw.endpoint.clone());
    let c = clientv3::New(cfg).await.unwrap();
    c.Put("/f", "v", ()).await.unwrap();
    assert_eq!(gw.get("/f").as_deref(), Some("v"));
}

#[tokio::test]
async fn username_and_password_authenticate_once_and_the_token_is_sent() {
    let gw = Gateway::start().await;
    gw.state.lock().auth = Some(("root".into(), "pw".into()));
    let mut cfg = cfg_for(&gw.endpoint);
    cfg.Username = "root".into();
    cfg.Password = "pw".into();
    let c = clientv3::New(cfg).await.unwrap();
    c.Put("/secure", "v", ()).await.unwrap();
    c.Get("/secure", ()).await.unwrap();
    assert_eq!(gw.calls("/v3/auth/authenticate").len(), 1);
    assert_eq!(gw.calls("/v3/kv/put")[0].authorization.as_deref(), Some("tok-1"));
    assert_eq!(gw.calls("/v3/kv/range")[0].authorization.as_deref(), Some("tok-1"));
}

#[tokio::test]
async fn a_wrong_password_is_rejected() {
    let gw = Gateway::start().await;
    gw.state.lock().auth = Some(("root".into(), "pw".into()));
    let mut cfg = cfg_for(&gw.endpoint);
    cfg.Username = "root".into();
    cfg.Password = "bad".into();
    let c = clientv3::New(cfg).await.unwrap();
    let err = c.Get("/secure", ()).await.unwrap_err().to_string();
    assert!(err.contains("authentication failed"), "{err}");
    assert_eq!(gw.get("/secure"), None);
}

#[tokio::test]
async fn the_default_client_has_no_endpoints_and_says_so() {
    let c = clientv3::Client::default();
    assert!(c.Endpoints().is_empty());
    let err = c.Get("/x", ()).await.unwrap_err().to_string();
    assert!(
        err.contains("no connection") || err.contains("no available endpoints"),
        "{err}"
    );
}
