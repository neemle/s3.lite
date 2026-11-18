//! Offline / online transitions of the REST clients (retry and health semantics of the crate documentation).
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::StorageError;

const DISK: &str = "/data/disk1";

async fn append(c: &StorageRESTClient) -> anyhow::Result<()> {
    c.append_file(&Ctx::background(), "v".into(), "p".into(), vec![1]).await
}

fn is_missing_drive(err: &anyhow::Error) -> bool {
    s3lite_errkit::find::<_, StorageError>(&err) == Some(&StorageError::DiskNotFound)
}

#[tokio::test]
async fn a_refused_connection_takes_the_client_offline_and_calls_fail_fast_until_the_probe_succeeds() {
    let addr = dead_addr();
    let c = storage_client_at(&addr.to_string(), DISK, true).await;
    assert!(c.rest_client.is_online(), "a new client starts online");

    let first = append(&c).await.unwrap_err();

    assert!(is_missing_drive(&first), "{first:?}");
    assert!(!c.rest_client.is_online(), "a network error marks the client offline");
    assert!(!c.is_online(), "REST is down and the grid connection never came up");
    // The node is back, but the next probe is at least 200 ms away: the call must not be sent.
    let srv = FakeServer::start_on(addr, |_| Reply::ok(b"")).await;
    let second = append(&c).await.unwrap_err();
    assert!(
        is_missing_drive(&second),
        "an offline client answers with the last error: {second:?}"
    );
    assert!(
        srv.calls().is_empty(),
        "no request is sent while the client is offline: {:?}",
        srv.calls()
    );
}

#[tokio::test]
async fn the_health_probe_brings_the_client_back_online_when_the_node_returns() {
    let addr = dead_addr();
    let c = storage_client_at(&addr.to_string(), DISK, true).await;
    assert!(is_missing_drive(&append(&c).await.unwrap_err()));
    assert!(!c.rest_client.is_online());

    let srv = FakeServer::start_on(addr, |_| Reply::ok(b"")).await;

    eventually("the client to be online again", 20, || c.rest_client.is_online()).await;
    assert!(c.is_online());
    append(&c).await.unwrap();
    assert!(
        srv.seen()
            .iter()
            .any(|s| s.path == format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_HEALTH}")),
        "{:?}",
        srv.seen()
    );
    assert_eq!(srv.calls().len(), 1, "the probe is the only extra request");
}

#[tokio::test]
async fn without_a_health_check_function_the_client_never_goes_offline_and_dials_on_every_call() {
    let addr = dead_addr();
    let c = storage_client_at(&addr.to_string(), DISK, false).await;
    assert!(
        is_missing_drive(&append(&c).await.unwrap_err()),
        "a refused connection is a missing drive"
    );
    assert!(
        c.rest_client.is_online(),
        "only a client with a health check function can be taken offline"
    );

    let srv = FakeServer::start_on(addr, |_| Reply::ok(b"")).await;

    append(&c).await.expect("the very next call dials again and succeeds");
    assert_eq!(srv.calls().len(), 1);
}

#[tokio::test]
async fn a_precondition_failed_answer_takes_the_client_offline_until_the_probe_succeeds() {
    let srv = FakeServer::start(|s| match s.path.ends_with("/health") {
        true => Reply::ok(b""),
        false => Reply::status(412, "drive ID mismatch"),
    })
    .await;
    let c = storage_client(&srv, DISK, true).await;

    let err = append(&c).await.unwrap_err();

    assert!(err.to_string().contains("drive ID mismatch"), "{err}");
    assert!(
        !c.rest_client.is_online() || srv.seen().iter().any(|s| s.path.ends_with("/health")),
        "412 means offline"
    );
    eventually("the probe to restore the client", 20, || c.rest_client.is_online()).await;
}

#[tokio::test]
async fn a_closed_client_fails_fast_as_a_missing_drive_and_stays_closed() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = storage_client(&srv, DISK, true).await;
    c.close().unwrap();

    let err = append(&c).await.unwrap_err();

    assert!(
        is_missing_drive(&err),
        "the closed REST client is a network error for the storage layer: {err:?}"
    );
    assert!(!c.rest_client.is_online());
    assert!(srv.calls().is_empty());
}

#[tokio::test]
async fn disk_id_and_disk_info_report_a_missing_drive_while_the_grid_connection_is_down() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = storage_client(&srv, DISK, true).await;

    assert!(
        is_missing_drive(&c.get_disk_id().unwrap_err()),
        "the grid link to the node is not up"
    );
    let err = c.disk_info(&Ctx::background(), Default::default()).await.unwrap_err();
    assert!(is_missing_drive(&err), "{err:?}");
    assert!(srv.calls().is_empty());
}
