//! The gRPC backend against a real etcd. Set `S3LITE_TEST_ETCD=http://host:2379` to run it (without it every test returns
//! at once); the build server starts an etcd container for it.
use s3lite_etcd::{EtcdClient, EtcdConfig, WatchEvent};
use std::time::Duration;

fn endpoint() -> Option<String> {
    std::env::var("S3LITE_TEST_ETCD").ok().filter(|v| !v.is_empty())
}

async fn client(prefix: &str) -> Option<EtcdClient> {
    let config = EtcdConfig { endpoints: vec![endpoint()?], dial_timeout: Duration::from_secs(5), ..Default::default() };
    Some(EtcdClient::connect(&config, prefix).await.expect("connect to the etcd of S3LITE_TEST_ETCD"))
}

#[tokio::test]
async fn keys_prefixes_and_the_namespace_against_a_real_etcd() {
    let Some(c) = client("s3lite-real/").await else { return };
    c.delete_prefix("").await.unwrap();
    c.put("a/1", b"one", None).await.unwrap();
    c.put("a/2", b"two", None).await.unwrap();
    c.put("b/1", b"three", None).await.unwrap();
    assert_eq!(c.get("a/1").await.unwrap().as_deref(), Some(&b"one"[..]));
    assert_eq!(c.get("a/").await.unwrap(), None, "a prefix is not a key");
    let kvs = c.get_prefix("a/", false).await.unwrap();
    assert_eq!(kvs.iter().map(|k| (k.key.as_str(), k.value.as_slice())).collect::<Vec<_>>(), [("a/1", &b"one"[..]), ("a/2", &b"two"[..])]);
    let keys = c.get_prefix("", true).await.unwrap();
    assert_eq!(keys.len(), 3);
    assert!(keys.iter().all(|k| k.value.is_empty()));
    // the namespace holds
    let plain = client("").await.unwrap();
    assert_eq!(plain.get("s3lite-real/a/1").await.unwrap().as_deref(), Some(&b"one"[..]));
    c.delete("a/1").await.unwrap();
    c.delete_prefix("").await.unwrap();
    assert!(c.get_prefix("", false).await.unwrap().is_empty());
}

#[tokio::test]
async fn leases_watch_and_lock_against_a_real_etcd() {
    let Some(c) = client("s3lite-real2/").await else { return };
    c.delete_prefix("").await.unwrap();
    let lease = c.grant(30).await.unwrap();
    c.put("leased", b"v", Some(lease)).await.unwrap();
    let mut w = c.watch_prefix("watched/").await.unwrap();
    c.put("watched/x", b"1", None).await.unwrap();
    assert_eq!(w.next().await.unwrap().unwrap(), [WatchEvent::Put("watched/x".into())]);
    c.delete("watched/x").await.unwrap();
    assert_eq!(w.next().await.unwrap().unwrap(), [WatchEvent::Delete("watched/x".into())]);
    c.revoke(lease).await.unwrap();
    assert_eq!(c.get("leased").await.unwrap(), None, "revoking the lease deletes the key");

    let first = c.lock("lock/a", 30).await.unwrap();
    let c2 = c.clone();
    let second = tokio::spawn(async move { c2.lock("lock/a", 30).await.map(|_| ()).is_ok() });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "the lock is held");
    first.release().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_secs(10), second).await.unwrap().unwrap());
}

#[tokio::test]
async fn a_cluster_nobody_answers_for_is_an_error() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", l.local_addr().unwrap());
    drop(l);
    let config = EtcdConfig { endpoints: vec![dead], dial_timeout: Duration::from_secs(2), ..Default::default() };
    assert!(EtcdClient::connect(&config, "").await.is_err());
}
