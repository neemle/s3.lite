use crate::cmd::{ConfigError, Options, delete_key_etcd, read_key_etcd, save_key_etcd, save_key_etcd_with_ttl};
use crate::test_backend::{ENDPOINT, Reply, Request, client};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use std::time::Duration;

#[tokio::test]
async fn saving_a_permanent_key_or_a_leased_key_passes_the_expected_lease() {
    let etcd = client("settings/", |request| match request {
        Request::Grant(60) => Ok(Reply::Lease(71)),
        Request::Put(key, value, 0) if key == b"settings/permanent" && value == b"active" => Ok(Reply::Done),
        Request::Put(key, value, 71) if key == b"settings/temporary" && value == b"preview" => Ok(Reply::Done),
        Request::Delete(key, false) if key == b"settings/temporary" => Ok(Reply::Done),
        unexpected => panic!("unexpected key request {unexpected:?}"),
    });
    let ctx = Ctx::background();
    save_key_etcd(&ctx, &etcd, "permanent", b"active", &[]).await.unwrap();
    save_key_etcd(&ctx, &etcd, "temporary", b"preview", &[Options { ttl: 60 }])
        .await
        .unwrap();
    delete_key_etcd(&ctx, &etcd, "temporary").await.unwrap();
}

#[tokio::test]
async fn a_key_can_be_read_missing_or_refused_by_the_cluster() {
    let etcd = client("settings/", |request| match request {
        Request::Range(key, false, false) if key == b"settings/current" => {
            Ok(Reply::Entries(vec![(key, b"active".to_vec())]))
        }
        Request::Range(key, false, false) if key == b"settings/missing" => Ok(Reply::Entries(Vec::new())),
        Request::Range(key, false, false) if key == b"settings/denied" => Err(anyhow!("permission denied")),
        unexpected => panic!("unexpected key request {unexpected:?}"),
    });
    let ctx = Ctx::background();
    assert_eq!(read_key_etcd(&ctx, &etcd, "current").await.unwrap(), b"active");
    let missing = read_key_etcd(&ctx, &etcd, "missing").await.unwrap_err();
    assert_eq!(missing.downcast_ref(), Some(&ConfigError::NotFound));
    let denied = read_key_etcd(&ctx, &etcd, "denied").await.unwrap_err().to_string();
    assert!(denied.contains("permission denied") && denied.contains(ENDPOINT));
}

#[tokio::test(start_paused = true)]
async fn the_callers_deadline_stops_a_pending_save_and_reports_the_cluster() {
    let etcd = client("", |request| {
        assert_eq!(request, Request::Put(b"setting".to_vec(), b"active".to_vec(), 0));
        Ok(Reply::Pending)
    });
    let ctx = Ctx::background().with_timeout(Duration::from_secs(2));
    let failure = save_key_etcd(&ctx, &etcd, "setting", b"active", &[])
        .await
        .unwrap_err()
        .to_string();
    assert!(failure.contains("etcd is unreachable") && failure.contains(ENDPOINT));
}

#[tokio::test]
async fn denying_the_lease_reports_the_error_before_writing_the_key() {
    let etcd = client("", |request| {
        assert_eq!(request, Request::Grant(30));
        Err(anyhow!("lease quota exceeded"))
    });
    let result = save_key_etcd_with_ttl(&Ctx::background(), &etcd, "setting", b"active", 30).await;
    assert!(result.unwrap_err().to_string().contains("lease quota exceeded"));
}
