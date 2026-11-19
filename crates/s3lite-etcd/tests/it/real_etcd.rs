//! The gRPC backend against a real etcd. Set `S3LITE_TEST_ETCD=http://host:2379` to run it (without it every test returns
//! at once); the build server starts an etcd container for it.
use s3lite_etcd::{EtcdClient, EtcdConfig, WatchEvent};
use std::time::Duration;

fn endpoint() -> Option<String> {
    std::env::var("S3LITE_TEST_ETCD").ok().filter(|test_var| !test_var.is_empty())
}

async fn client(prefix: &str) -> Option<EtcdClient> {
    let config = EtcdConfig { endpoints: vec![endpoint()?], dial_timeout: Duration::from_secs(5), ..Default::default() };
    Some(EtcdClient::connect(&config, prefix).await.expect("connect to the etcd of S3LITE_TEST_ETCD"))
}

#[tokio::test]
async fn keys_prefixes_and_the_namespace_against_a_real_etcd() {
    let Some(etcd_client) = client("s3lite-real/").await else { return };
    etcd_client.delete_prefix("").await.unwrap();
    etcd_client.put("a/1", b"one", None).await.unwrap();
    etcd_client.put("a/2", b"two", None).await.unwrap();
    etcd_client.put("b/1", b"three", None).await.unwrap();
    assert_eq!(etcd_client.get("a/1").await.unwrap().as_deref(), Some(&b"one"[..]));
    assert_eq!(etcd_client.get("a/").await.unwrap(), None, "a prefix is not a key");
    let kvs = etcd_client.get_prefix("a/", false).await.unwrap();
    assert_eq!(kvs.iter().map(|k| (k.key.as_str(), k.value.as_slice())).collect::<Vec<_>>(), [("a/1", &b"one"[..]), ("a/2", &b"two"[..])]);
    let keys = etcd_client.get_prefix("", true).await.unwrap();
    assert_eq!(keys.len(), 3);
    assert!(keys.iter().all(|k| k.value.is_empty()));
    // the namespace holds
    let plain = client("").await.unwrap();
    assert_eq!(plain.get("s3lite-real/a/1").await.unwrap().as_deref(), Some(&b"one"[..]));
    etcd_client.delete("a/1").await.unwrap();
    etcd_client.delete_prefix("").await.unwrap();
    assert!(etcd_client.get_prefix("", false).await.unwrap().is_empty());
}

#[tokio::test]
async fn leases_watch_and_lock_against_a_real_etcd() {
    let Some(etcd_client) = client("s3lite-real2/").await else { return };
    etcd_client.delete_prefix("").await.unwrap();
    let lease = etcd_client.grant(30).await.unwrap();
    etcd_client.put("leased", b"v", Some(lease)).await.unwrap();
    let mut w = etcd_client.watch_prefix("watched/").await.unwrap();
    etcd_client.put("watched/x", b"1", None).await.unwrap();
    assert_eq!(w.next().await.unwrap().unwrap(), [WatchEvent::Put("watched/x".into())]);
    etcd_client.delete("watched/x").await.unwrap();
    assert_eq!(w.next().await.unwrap().unwrap(), [WatchEvent::Delete("watched/x".into())]);
    etcd_client.revoke(lease).await.unwrap();
    assert_eq!(etcd_client.get("leased").await.unwrap(), None, "revoking the lease deletes the key");

    let first = etcd_client.lock("lock/a", 30).await.unwrap();
    let c2 = etcd_client.clone();
    let second = tokio::spawn(async move { c2.lock("lock/a", 30).await.map(|_| ()).is_ok() });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished(), "the lock is held");
    first.release().await.unwrap();
    assert!(tokio::time::timeout(Duration::from_secs(10), second).await.unwrap().unwrap());
}

#[tokio::test]
async fn a_cluster_nobody_answers_for_is_an_error() {
    let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", tcp_listener.local_addr().unwrap());
    drop(tcp_listener);
    let config = EtcdConfig { endpoints: vec![dead], dial_timeout: Duration::from_secs(2), ..Default::default() };
    assert!(EtcdClient::connect(&config, "").await.is_err());
}
