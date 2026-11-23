//! Offline / online transitions of the REST clients (retry and health semantics of the crate documentation).
use crate::common::{FakeServer, Reply, dead_addr, eventually, storage_client, storage_client_at};
use s3lite_ctx::Ctx;
use s3lite_rpc_client::cmd::storage_rest_client;
use s3lite_rpc_client::cmd::storage_rest_client::StorageRESTClient;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_rpc_proto::cmd::{STORAGE_REST_METHOD_HEALTH, STORAGE_REST_PREFIX, STORAGE_REST_VERSION};
use s3lite_types::cmd::StorageError;

const DISK: &str = "/data/disk1";

async fn append(storage_rest_client: &StorageRESTClient) -> anyhow::Result<()> {
    storage_rest_client.append_file(&Ctx::background(), "v".into(), "p".into(), vec![1]).await
}

fn is_missing_drive(err: &anyhow::Error) -> bool {
    s3lite_errkit::find::<_, StorageError>(&err) == Some(&StorageError::DiskNotFound)
}

#[tokio::test]
async fn a_refused_connection_takes_the_client_offline_and_calls_fail_fast_until_the_probe_succeeds() {
    let address = dead_addr();
    let storage_rest_client = storage_client_at(&address.to_string(), DISK, true).await;
    assert!(storage_rest_client.rest_client.is_online(), "a new client starts online");

    let first = append(&storage_rest_client).await.unwrap_err();

    assert!(is_missing_drive(&first), "{first:?}");
    assert!(!storage_rest_client.rest_client.is_online(), "a network error marks the client offline");
    assert!(!storage_rest_client.is_online(), "REST is down and the grid connection never came up");
    // The node is back, but the next probe is at least 200 ms away: the call must not be sent.
    let server = FakeServer::start_on(address, |_| Reply::ok(b"")).await;
    let second = append(&storage_rest_client).await.unwrap_err();
    assert!(
        is_missing_drive(&second),
        "an offline client answers with the last error: {second:?}"
    );
    assert!(
        server.calls().is_empty(),
        "no request is sent while the client is offline: {:?}",
        server.calls()
    );
}

#[tokio::test]
async fn the_health_probe_brings_the_client_back_online_when_the_node_returns() {
    let address = dead_addr();
    let storage_rest_client = storage_client_at(&address.to_string(), DISK, true).await;
    assert!(is_missing_drive(&append(&storage_rest_client).await.unwrap_err()));
    assert!(!storage_rest_client.rest_client.is_online());

    let server = FakeServer::start_on(address, |_| Reply::ok(b"")).await;

    eventually("the client to be online again", 20, || storage_rest_client.rest_client.is_online()).await;
    assert!(storage_rest_client.is_online());
    append(&storage_rest_client).await.unwrap();
    assert!(
        server.seen()
            .iter()
            .any(|request| request.path == format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_HEALTH}")),
        "{:?}",
        server.seen()
    );
    assert_eq!(server.calls().len(), 1, "the probe is the only extra request");
}

#[tokio::test]
async fn without_a_health_check_function_the_client_never_goes_offline_and_dials_on_every_call() {
    let address = dead_addr();
    let storage_rest_client = storage_client_at(&address.to_string(), DISK, false).await;
    assert!(
        is_missing_drive(&append(&storage_rest_client).await.unwrap_err()),
        "a refused connection is a missing drive"
    );
    assert!(
        storage_rest_client.rest_client.is_online(),
        "only a client with a health check function can be taken offline"
    );

    let server = FakeServer::start_on(address, |_| Reply::ok(b"")).await;

    append(&storage_rest_client).await.expect("the very next call dials again and succeeds");
    assert_eq!(server.calls().len(), 1);
}

#[tokio::test]
async fn a_precondition_failed_answer_takes_the_client_offline_until_the_probe_succeeds() {
    let server = FakeServer::start(|request| match request.path.ends_with("/health") {
        true => Reply::ok(b""),
        false => Reply::status(412, "drive ID mismatch"),
    })
    .await;
    let storage_rest_client = storage_client(&server, DISK, true).await;

    let error = append(&storage_rest_client).await.unwrap_err();

    assert!(error.to_string().contains("drive ID mismatch"), "{error}");
    assert!(
        !storage_rest_client.rest_client.is_online() || server.seen().iter().any(|request| request.path.ends_with("/health")),
        "412 means offline"
    );
    eventually("the probe to restore the client", 20, || storage_rest_client.rest_client.is_online()).await;
}

#[tokio::test]
async fn a_closed_client_fails_fast_as_a_missing_drive_and_stays_closed() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    storage_rest_client.close().unwrap();

    let error = append(&storage_rest_client).await.unwrap_err();

    assert!(
        is_missing_drive(&error),
        "the closed REST client is a network error for the storage layer: {error:?}"
    );
    assert!(!storage_rest_client.rest_client.is_online());
    assert!(server.calls().is_empty());
}

#[tokio::test]
async fn disk_id_and_disk_info_report_a_missing_drive_while_the_grid_connection_is_down() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;

    assert!(
        is_missing_drive(&storage_rest_client.get_disk_id().unwrap_err()),
        "the grid link to the node is not up"
    );
    let error = storage_rest_client.disk_info(&Ctx::background(), Default::default()).await.unwrap_err();
    assert!(is_missing_drive(&error), "{error:?}");
    assert!(server.calls().is_empty());
}
