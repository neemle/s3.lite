//! `storageRESTClient` over REST: the request shapes of the bulk / streaming calls and the mapping of the answers.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, FileSource, StoragePath};
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::StorageError;

const DISK: &str = "/data/disk1";

fn has(err: &anyhow::Error, want: &StorageError) -> bool {
    s3lite_errkit::find::<_, StorageError>(&err) == Some(want)
}

#[tokio::test]
async fn append_file_posts_the_buffer_with_disk_volume_and_path() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = storage_client(&srv, DISK, true).await;
    c.set_disk_id("disk-uuid-1");

    c.append_file(&Ctx::background(), "vol".into(), "dir/obj".into(), b"payload".to_vec())
        .await
        .unwrap();

    let calls = srv.calls();
    assert_eq!(calls.len(), 1, "one call is one request: {calls:?}");
    let r = &calls[0];
    assert_eq!(r.method, "POST");
    assert_eq!(
        r.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_APPEND_FILE}")
    );
    assert_eq!(r.query.get(STORAGE_REST_DISK_ID).map(String::as_str), Some("disk-uuid-1"));
    assert_eq!(r.query.get(STORAGE_REST_VOLUME).map(String::as_str), Some("vol"));
    assert_eq!(r.query.get(STORAGE_REST_FILE_PATH).map(String::as_str), Some("dir/obj"));
    assert_eq!(r.body, b"payload");
    assert_eq!(
        r.headers.get("authorization").map(String::as_str),
        Some(&*format!("Bearer {TOKEN}"))
    );
}

#[tokio::test]
async fn read_file_stream_is_a_get_with_offset_and_length() {
    let srv = FakeServer::start(|_| Reply::ok(b"0123456789")).await;
    let c = storage_client(&srv, DISK, true).await;

    let mut r = c
        .read_file_stream(&Ctx::background(), StoragePath::new("vol", "obj"), 4, 6)
        .await
        .unwrap();
    let mut got = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut r, &mut got).await.unwrap();

    assert_eq!(got, b"0123456789", "the body is handed through untouched");
    let req = &srv.calls()[0];
    assert_eq!(req.method, "GET");
    assert_eq!(
        req.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_READ_FILE_STREAM}")
    );
    assert_eq!(req.query.get(STORAGE_REST_OFFSET).map(String::as_str), Some("4"));
    assert_eq!(req.query.get(STORAGE_REST_LENGTH).map(String::as_str), Some("6"));
}

#[tokio::test]
async fn read_file_fills_the_buffer_and_sends_the_bitrot_keys_empty_without_a_verifier() {
    let srv = FakeServer::start(|_| Reply::ok(b"abcd")).await;
    let c = storage_client(&srv, DISK, true).await;
    let mut buf = [0u8; 4];

    let n = c
        .read_file(&Ctx::background(), StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buf }, None)
        .await
        .unwrap();

    assert_eq!((n, &buf), (4, b"abcd"));
    let req = &srv.calls()[0];
    assert_eq!(
        req.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_READ_FILE}")
    );
    assert_eq!(req.query.get(STORAGE_REST_BITROT_ALGO).map(String::as_str), Some(""));
    assert_eq!(req.query.get(STORAGE_REST_BITROT_HASH).map(String::as_str), Some(""));
}

#[tokio::test]
async fn read_file_with_a_short_body_is_an_unexpected_eof() {
    let srv = FakeServer::start(|_| Reply::ok(b"ab")).await;
    let c = storage_client(&srv, DISK, true).await;
    let mut buf = [0u8; 4];

    let err = c
        .read_file(&Ctx::background(), StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buf }, None)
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
    let srv = FakeServer::start(|_| Reply::ok(&[32, 32, 0])).await;
    let c = storage_client(&srv, DISK, true).await;
    let mut body = std::io::Cursor::new(b"hello world".to_vec());

    c.create_file(&Ctx::background(), "orig".into(), StoragePath::new("vol", "obj"), FileSource { size: 11, reader: &mut body })
        .await
        .unwrap();

    let req = &srv.calls()[0];
    assert_eq!(req.method, "POST");
    assert_eq!(
        req.path,
        format!("{STORAGE_REST_PREFIX}{DISK}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_CREATE_FILE}")
    );
    assert_eq!(req.query.get(STORAGE_REST_LENGTH).map(String::as_str), Some("11"));
    assert_eq!(req.query.get(STORAGE_REST_ORIG_VOLUME).map(String::as_str), Some("orig"));
    assert_eq!(req.body, b"hello world");
}

#[tokio::test]
async fn create_file_maps_the_error_text_after_the_error_marker_to_the_typed_error() {
    let text = StorageError::DiskFull.to_string();
    let srv = FakeServer::start(move |_| Reply::ok(&[&[1u8][..], text.as_bytes()].concat())).await;
    let c = storage_client(&srv, DISK, true).await;
    let mut body = std::io::Cursor::new(b"x".to_vec());

    let err = c
        .create_file(&Ctx::background(), String::new(), StoragePath::new("vol", "obj"), FileSource { size: 1, reader: &mut body })
        .await
        .unwrap_err();

    assert!(has(&err, &StorageError::DiskFull), "{err:?}");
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
        let srv = FakeServer::start(move |_| Reply::status(500, &text)).await;
        let c = storage_client(&srv, DISK, true).await;
        let mut buf = [0u8; 1];

        let err = c
            .read_file(&Ctx::background(), StoragePath::new("vol", "obj"), FileSlice { offset: 0, buf: &mut buf }, None)
            .await
            .unwrap_err();

        assert!(has(&err, &want), "{want:?} came back as {err:?}");
    }
}

#[tokio::test]
async fn a_stale_drive_answer_is_reported_as_a_missing_drive() {
    let srv = FakeServer::start(|_| Reply::status(500, &StorageError::DiskStale.to_string())).await;
    let c = storage_client(&srv, DISK, true).await;

    let err = c
        .append_file(&Ctx::background(), "v".into(), "p".into(), vec![1])
        .await
        .unwrap_err();

    assert!(has(&err, &StorageError::DiskNotFound), "{err:?}");
}

#[tokio::test]
async fn an_unknown_error_text_stays_a_plain_error_with_its_text() {
    let srv = FakeServer::start(|_| Reply::status(500, "something nobody maps")).await;
    let c = storage_client(&srv, DISK, true).await;

    let err = c
        .append_file(&Ctx::background(), "v".into(), "p".into(), vec![1])
        .await
        .unwrap_err();

    assert!(s3lite_errkit::find::<_, StorageError>(&err).is_none());
    assert!(err.to_string().contains("something nobody maps"), "{err}");
}

#[tokio::test]
async fn the_volume_calls_the_remote_drive_does_not_offer_are_invalid_arguments() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = storage_client(&srv, DISK, true).await;
    let ctx = Ctx::background();

    for err in [
        c.make_vol(&ctx, "v".into()).await.unwrap_err(),
        c.make_vol_bulk(&ctx, vec!["v".into()]).await.unwrap_err(),
        c.list_vols(&ctx).await.unwrap_err(),
        c.delete_vol(&ctx, "v".into(), true).await.unwrap_err(),
    ] {
        assert!(
            err.to_string()
                .contains(&s3lite_types::domain::types::RequestError::InvalidArgument.to_string()),
            "{err}"
        );
    }
    assert!(srv.calls().is_empty(), "no request leaves the client for them");
}

#[tokio::test]
async fn identity_accessors_do_not_touch_the_network() {
    let srv = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = storage_client(&srv, DISK, true).await;

    assert!(!c.is_local());
    assert_eq!(c.hostname(), srv.host());
    assert!(c.healing().is_none(), "the healing tracker belongs to the local drive");
    assert_eq!(
        c.get_disk_loc(),
        (-1, -1, -1),
        "the pool, set and drive index of the endpoint (unset here)"
    );
    c.set_disk_id("abc");
    assert!(srv.calls().is_empty());
}
