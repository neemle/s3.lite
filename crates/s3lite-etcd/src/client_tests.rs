use crate::test_backend::{ENDPOINT, Reply, Request, client};
use crate::{EtcdClient, KeyValue, RawEvent, WatchEvent};
use anyhow::anyhow;
use s3lite_config::pkg::quick::ConfigStore;
use s3lite_ctx::CtxError;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn expected_key_requests() -> VecDeque<(Request, Reply)> {
    VecDeque::from([
        (
            Request::Put(b"tenant/config".to_vec(), b"active".to_vec(), 7),
            Reply::Done,
        ),
        (
            Request::Range(b"tenant/config".to_vec(), false, false),
            Reply::Entries(vec![(b"tenant/config".to_vec(), b"active".to_vec())]),
        ),
        (
            Request::Range(b"tenant/con".to_vec(), true, true),
            Reply::Entries(vec![(b"tenant/config".to_vec(), Vec::new())]),
        ),
        (Request::Delete(b"tenant/config".to_vec(), false), Reply::Done),
        (Request::Delete(b"tenant/old/".to_vec(), true), Reply::Done),
        (
            Request::Range(b"tenant/config".to_vec(), false, false),
            Reply::Entries(Vec::new()),
        ),
    ])
}

#[tokio::test]
async fn namespaced_key_operations_and_legacy_config_reads_keep_their_keys_and_values() {
    let requests = Arc::new(Mutex::new(expected_key_requests()));
    let expected = requests.clone();
    let etcd = client("tenant/", move |request| {
        let (expected, reply) = expected
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected cluster request");
        assert_eq!(request, expected);
        Ok(reply)
    });
    etcd.put("config", b"active", Some(7)).await.unwrap();
    let config: &dyn ConfigStore = &etcd;
    assert_eq!(config.endpoints(), [ENDPOINT]);
    assert_eq!(config.get("config").await.unwrap().unwrap(), b"active");
    let keys = etcd.get_prefix("con", true).await.unwrap();
    let key = KeyValue {
        key: "config".into(),
        value: Vec::new(),
    };
    assert_eq!(keys, [key]);
    etcd.delete("config").await.unwrap();
    etcd.delete_prefix("old/").await.unwrap();
    assert_eq!(etcd.get("config").await.unwrap(), None);
    assert!(requests.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_read_that_the_cluster_never_answers_reaches_the_deadline() {
    let etcd = client("tenant/", |request| {
        assert_eq!(request, Request::Range(b"tenant/config".to_vec(), false, false));
        Ok(Reply::Pending)
    });
    let started = tokio::time::Instant::now();
    let failure = etcd.get("config").await.unwrap_err();
    assert_eq!(failure.downcast_ref(), Some(&CtxError::DeadlineExceeded));
    assert_eq!(started.elapsed(), Duration::from_secs(30));
}

#[tokio::test]
async fn a_watch_reports_key_changes_in_the_namespace_then_ends() {
    let etcd = client("tenant/", |request| {
        assert_eq!(request, Request::Watch(b"tenant/config/".to_vec()));
        Ok(Reply::Changes(VecDeque::from([Ok(vec![
            RawEvent::Put(b"tenant/config/new".to_vec()),
            RawEvent::Delete(b"tenant/config/obsolete".to_vec()),
        ])])))
    });
    let mut watch = etcd.watch_prefix("config/").await.unwrap();
    let events = [
        WatchEvent::Put("config/new".into()),
        WatchEvent::Delete("config/obsolete".into()),
    ];
    assert_eq!(watch.next().await.unwrap().unwrap(), events);
    assert_eq!(watch.next().await.unwrap(), None);
}

#[tokio::test]
async fn a_watch_propagates_subscription_and_stream_failures() {
    let etcd = client("tenant/", |request| match request {
        Request::Watch(key) if key == b"tenant/denied" => Err(anyhow!("permission denied")),
        Request::Watch(key) if key == b"tenant/config" => Ok(Reply::Changes(VecDeque::from([Err(anyhow!(
            "watch ended at compaction"
        ))]))),
        unexpected => panic!("unexpected watch request {unexpected:?}"),
    });
    assert_eq!(
        etcd.watch_prefix("denied").await.err().unwrap().to_string(),
        "permission denied"
    );
    let mut watch = etcd.watch_prefix("config").await.unwrap();
    assert_eq!(watch.next().await.unwrap_err().to_string(), "watch ended at compaction");
}

#[tokio::test(start_paused = true)]
async fn a_lock_renews_while_held_and_release_revokes_the_same_lease() {
    let (notices, mut received) = tokio::sync::mpsc::unbounded_channel();
    let etcd = client("tenant/", move |request| match request {
        Request::Grant(6) => Ok(Reply::Lease(12)),
        Request::Lock(name, 12) if name == b"tenant/lock" => Ok(Reply::Done),
        Request::KeepAlive(12) | Request::Revoke(12) => {
            notices.send(request).unwrap();
            Ok(Reply::Done)
        }
        unexpected => panic!("unexpected lease operation {unexpected:?}"),
    });
    let lock = etcd.lock("lock", 6).await.unwrap();
    assert_eq!(received.recv().await, Some(Request::KeepAlive(12)));
    lock.release().await.unwrap();
    assert_eq!(received.recv().await, Some(Request::Revoke(12)));
    assert!(received.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_lease_that_expires_stops_renewing_and_a_failed_lock_revokes_its_lease() {
    let (notices, mut received) = tokio::sync::mpsc::unbounded_channel();
    let etcd = client("", move |request| match request {
        Request::Grant(3) => Ok(Reply::Lease(14)),
        Request::Lock(name, 14) if name == b"held" => Ok(Reply::Done),
        Request::Lock(name, 14) if name == b"denied" => Err(anyhow!("lock denied")),
        Request::KeepAlive(14) => {
            notices.send(request).unwrap();
            Err(anyhow!("lease expired"))
        }
        Request::Revoke(14) => {
            notices.send(request).unwrap();
            Ok(Reply::Done)
        }
        unexpected => panic!("unexpected lock request {unexpected:?}"),
    });
    let lock = etcd.lock("held", 3).await.unwrap();
    assert_eq!(received.recv().await, Some(Request::KeepAlive(14)));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(received.try_recv().is_err());
    drop(lock);
    assert_eq!(received.recv().await, Some(Request::Revoke(14)));
    assert_eq!(etcd.lock("denied", 3).await.err().unwrap().to_string(), "lock denied");
    assert_eq!(received.recv().await, Some(Request::Revoke(14)));
}

#[tokio::test]
async fn a_refused_lease_never_starts_locking() {
    let etcd = client("", |request| {
        assert_eq!(request, Request::Grant(30));
        Err(anyhow!("lease quota exceeded"))
    });
    assert_eq!(
        etcd.lock("lock", 30).await.err().unwrap().to_string(),
        "lease quota exceeded"
    );
}

#[tokio::test]
async fn an_empty_endpoint_list_cannot_create_a_cluster_client() {
    let result = EtcdClient::connect(&Default::default(), "tenant/").await;
    assert!(result.err().unwrap().to_string().contains("empty endpoints"));
}

#[test]
fn dropping_a_lock_after_runtime_shutdown_leaves_its_lease_to_expire() {
    let revocations = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let recorded = revocations.clone();
    let etcd = client("", move |request| match request {
        Request::Grant(6) => Ok(Reply::Lease(12)),
        Request::Lock(name, 12) if name == b"lock" => Ok(Reply::Done),
        Request::Revoke(12) => {
            recorded.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(Reply::Done)
        }
        unexpected => panic!("unexpected lease operation {unexpected:?}"),
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let lock = runtime.block_on(etcd.lock("lock", 6)).unwrap();
    drop(runtime);
    drop(lock);
    assert_eq!(revocations.load(std::sync::atomic::Ordering::Relaxed), 0);
}
