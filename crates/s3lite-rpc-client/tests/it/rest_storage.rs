//! `storageRESTClient` over REST: the request shapes of the bulk / streaming calls and the mapping of the answers.
use crate::common::{FakeServer, Reply, TOKEN, storage_client};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, FileSource, StoragePath};
use s3lite_rpc_proto::cmd::{
    STORAGE_REST_BITROT_ALGO, STORAGE_REST_BITROT_HASH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CREATE_FILE, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_OFFSET, STORAGE_REST_ORIG_VOLUME,
    STORAGE_REST_PREFIX, STORAGE_REST_VERSION, STORAGE_REST_VOLUME,
};
use s3lite_types::cmd::StorageError;

const DISK: &str = "/data/disk1";

fn has(err: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(&err) == Some(want)
}

#[tokio::test]
async fn append_file_posts_the_buffer_with_disk_volume_and_path() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    storage_rest_client.set_disk_id("disk-uuid-1");

    storage_rest_client.append_file(&Ctx::background(), "vol".into(), "dir/obj".into(), b"payload".to_vec())
        .await
        .unwrap();

    let calls = server.calls();
    assert_eq!(calls.len(), 1, "one call is one request: {calls:?}");
    let call = &calls[0];
    assert_eq!(call.method, "POST");
    assert_eq!(
        call.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_APPEND_FILE}")
    );
    assert_eq!(call.query.get(STORAGE_REST_DISK_ID).map(String::as_str), Some("disk-uuid-1"));
    assert_eq!(call.query.get(STORAGE_REST_VOLUME).map(String::as_str), Some("vol"));
    assert_eq!(call.query.get(STORAGE_REST_FILE_PATH).map(String::as_str), Some("dir/obj"));
    assert_eq!(call.body, b"payload");
    assert_eq!(
        call.headers.get("authorization").map(String::as_str),
        Some(&*format!("Bearer {TOKEN}"))
    );
}

#[tokio::test]
async fn read_file_stream_is_a_get_with_offset_and_length() {
    let server = FakeServer::start(|_| Reply::ok(b"0123456789")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;

    let mut file_stream = storage_rest_client
        .read_file_stream(&Ctx::background(), StoragePath::new("vol", "obj"), 4, 6)
        .await
        .unwrap();
    let mut got = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut file_stream, &mut got).await.unwrap();

    assert_eq!(got, b"0123456789", "the body is handed through untouched");
    let request = &server.calls()[0];
    assert_eq!(request.method, "GET");
    assert_eq!(
        request.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_READ_FILE_STREAM}")
    );
    assert_eq!(request.query.get(STORAGE_REST_OFFSET).map(String::as_str), Some("4"));
    assert_eq!(request.query.get(STORAGE_REST_LENGTH).map(String::as_str), Some("6"));
}

#[tokio::test]
async fn read_file_fills_the_buffer_and_sends_the_bitrot_keys_empty_without_a_verifier() {
    let server = FakeServer::start(|_| Reply::ok(b"abcd")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    let mut buffer = [0u8; 4];

    let n = storage_rest_client
        .read_file(&Ctx::background(), StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buffer }, None)
        .await
        .unwrap();

    assert_eq!((n, &buffer), (4, b"abcd"));
    let request = &server.calls()[0];
    assert_eq!(
        request.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_READ_FILE}")
    );
    assert_eq!(request.query.get(STORAGE_REST_BITROT_ALGO).map(String::as_str), Some(""));
    assert_eq!(request.query.get(STORAGE_REST_BITROT_HASH).map(String::as_str), Some(""));
}

#[tokio::test]
async fn read_file_with_a_short_body_is_an_unexpected_eof() {
    let server = FakeServer::start(|_| Reply::ok(b"ab")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    let mut buffer = [0u8; 4];

    let err = storage_rest_client
        .read_file(&Ctx::background(), StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buffer }, None)
        .await
        .unwrap_err();

    let io = err
        .downcast_ref::<std::io::Error>()
        .expect("an io error, as io.ReadFull answers");
    assert_eq!(io.kind(), std::io::ErrorKind::UnexpectedEof);
}

#[tokio::test]
async fn create_file_sends_the_declared_length_and_waits_for_the_filler_protocol() {
    // keepHTTPResponseAlive: filler bytes (32), then 0 = ok.
    let server = FakeServer::start(|_| Reply::ok(&[32, 32, 0])).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    let mut body = std::io::Cursor::new(b"hello world".to_vec());

    storage_rest_client.create_file(&Ctx::background(), "orig".into(), StoragePath::new("vol", "obj"), FileSource { size: 11, reader: &mut body })
        .await
        .unwrap();

    let request = &server.calls()[0];
    assert_eq!(request.method, "POST");
    assert_eq!(
        request.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_CREATE_FILE}")
    );
    assert_eq!(request.query.get(STORAGE_REST_LENGTH).map(String::as_str), Some("11"));
    assert_eq!(request.query.get(STORAGE_REST_ORIG_VOLUME).map(String::as_str), Some("orig"));
    assert_eq!(request.body, b"hello world");
}

#[tokio::test]
async fn create_file_maps_the_error_text_after_the_error_marker_to_the_typed_error() {
    let text = StorageError::DiskFull.to_string();
    let server = FakeServer::start(move |_| Reply::ok(&[&[1u8][..], text.as_bytes()].concat())).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    let mut body = std::io::Cursor::new(b"x".to_vec());

    let error = storage_rest_client
        .create_file(&Ctx::background(), String::new(), StoragePath::new("vol", "obj"), FileSource { size: 1, reader: &mut body })
        .await
        .unwrap_err();

    assert!(has(&error, &StorageError::DiskFull), "{error:?}");
}

#[tokio::test]
async fn an_error_answer_is_mapped_through_the_typed_wire_texts() {
    let cases = [
        StorageError::FileNotFound,
        StorageError::VolumeNotFound,
        StorageError::FileCorrupt,
        StorageError::DiskFull,
        StorageError::FileVersionNotFound,
    ];
    for want in cases {
        let text = want.to_string();
        let server = FakeServer::start(move |_| Reply::status(500, &text)).await;
        let storage_rest_client = storage_client(&server, DISK, true).await;
        let mut buffer = [0u8; 1];

        let error = storage_rest_client
            .read_file(&Ctx::background(), StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buffer }, None)
            .await
            .unwrap_err();

        assert!(has(&error, &want), "{want:?} came back as {error:?}");
    }
}

#[tokio::test]
async fn a_stale_drive_answer_is_reported_as_a_missing_drive() {
    let server = FakeServer::start(|_| Reply::status(500, &StorageError::DiskStale.to_string())).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;

    let error = storage_rest_client
        .append_file(&Ctx::background(), "v".into(), "p".into(), vec![1])
        .await
        .unwrap_err();

    assert!(has(&error, &StorageError::DiskNotFound), "{error:?}");
}

#[tokio::test]
async fn an_unknown_error_text_stays_a_plain_error_with_its_text() {
    let server = FakeServer::start(|_| Reply::status(500, "something nobody maps")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;

    let error = storage_rest_client
        .append_file(&Ctx::background(), "v".into(), "p".into(), vec![1])
        .await
        .unwrap_err();

    assert!(s3lite_errkit::find::<_, StorageError>(&error).is_none());
    assert!(error.to_string().contains("something nobody maps"), "{error}");
}

#[tokio::test]
async fn the_volume_calls_the_remote_drive_does_not_offer_are_invalid_arguments() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;
    let ctx = Ctx::background();

    for error in [
        storage_rest_client.make_vol(&ctx, "v".into()).await.unwrap_err(),
        storage_rest_client.make_vol_bulk(&ctx, vec!["v".into()]).await.unwrap_err(),
        storage_rest_client.list_vols(&ctx).await.unwrap_err(),
        storage_rest_client.delete_vol(&ctx, "v".into(), true).await.unwrap_err(),
    ] {
        assert!(
            error.to_string()
                .contains(&s3lite_types::domain::types::RequestError::InvalidArgument.to_string()),
            "{error}"
        );
    }
    assert!(server.calls().is_empty(), "no request leaves the client for them");
}

#[tokio::test]
async fn identity_accessors_do_not_touch_the_network() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let storage_rest_client = storage_client(&server, DISK, true).await;

    assert!(!storage_rest_client.is_local());
    assert_eq!(storage_rest_client.hostname(), server.host());
    assert!(storage_rest_client.healing().is_none(), "the healing tracker belongs to the local drive");
    assert_eq!(
        storage_rest_client.get_disk_loc(),
        (-1, -1, -1),
        "the pool, set and drive index of the endpoint (unset here)"
    );
    storage_rest_client.set_disk_id("abc");
    assert!(server.calls().is_empty());
}
