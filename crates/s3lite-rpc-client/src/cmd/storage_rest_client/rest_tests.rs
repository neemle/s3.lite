use super::*;
use crate::internal::{cachevalue, rest};
use crate::rpc_test_support::{endpoint, response, GridPair, RestFixture, TestHost, DRIVE, PEER};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, FileSource, StorageAPI, StoragePath, VersionLoc};
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{DeleteOptions, ObjectPartInfo};
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

pub(super) const DISK_ID: &str = "9fd19a5f-3065-4061-99bd-40ef83d06c8c";
pub(super) const VOLUME: &str = "archive";
pub(super) const OBJECT: &str = "daily/report";

pub(super) fn drive(pair: &GridPair, round_tripper: Arc<dyn rest::RoundTripper>) -> StorageRESTClient {
    let target = format!("{PEER}{STORAGE_REST_PREFIX}{DRIVE}/{STORAGE_REST_VERSION}").parse().unwrap();
    let connection = pair.client.connection(PEER).unwrap().subroute(DRIVE).unwrap();
    let host = Arc::new(TestHost { grid: pair.client.clone(), transport: None });
    let client = StorageRESTClient {
        endpoint: endpoint(), host, rest_client: Arc::new(rest::new_client(&target, round_tripper, None)),
        grid_conn: Arc::new(connection), disk_id: Default::default(), disk_info_cache: cachevalue::new(),
    };
    client.set_disk_id(DISK_ID);
    client
}

fn request_parts(url: &url::Url) -> (&str, HashMap<String, String>) {
    let route = &url.path()[url.path().rfind('/').unwrap()..];
    let query = url.query_pairs().into_owned().collect::<HashMap<_, _>>();
    assert_eq!(query[STORAGE_REST_DISK_ID], DISK_ID);
    assert_eq!(query[STORAGE_REST_VOLUME], VOLUME);
    (route, query)
}

fn read_reply(request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
    let (route, query) = request_parts(&request.url);
    assert_eq!(request.method, "GET");
    assert_eq!(query[STORAGE_REST_FILE_PATH], OBJECT);
    let body = match route {
        STORAGE_REST_METHOD_READ_VERSION => {
            assert_eq!(query[STORAGE_REST_VERSION_ID], "revision-1");
            assert_eq!(query[STORAGE_REST_ORIG_VOLUME], "archive-original");
            FileInfo { volume: VOLUME.into(), name: OBJECT.into(), size: 3, ..Default::default() }.encode_msg(Vec::new())
        }
        STORAGE_REST_METHOD_READ_XL => RawFileInfo { buf: Some(b"xl.meta".to_vec()) }.encode_msg(Vec::new()),
        STORAGE_REST_METHOD_READ_FILE | STORAGE_REST_METHOD_READ_FILE_STREAM => {
            assert_eq!(query[STORAGE_REST_OFFSET], "5");
            if route == STORAGE_REST_METHOD_READ_FILE {
                assert!(query[STORAGE_REST_BITROT_HASH].is_empty());
            }
            b"xyz".to_vec()
        }
        _ => panic!("unexpected read RPC {route}"),
    };
    Ok(response(200, body))
}

#[tokio::test]
async fn storage_reads_route_metadata_and_byte_ranges_over_rest() {
    let pair = GridPair::connected().await;
    let client = drive(&pair, Arc::new(RestFixture(read_reply)));
    let port: &dyn StorageAPI = &client;
    let path = StoragePath::new(VOLUME, OBJECT);
    let location = VersionLoc { origvolume: "archive-original".into(), path: path.clone(), version_id: "revision-1".into() };
    let info = port.read_version(&pair.ctx, location, ReadOptions { read_data: true, ..Default::default() }).await.unwrap();
    assert_eq!((info.name.as_str(), info.size), (OBJECT, 3));
    let xl = port.read_xl(&pair.ctx, VOLUME.into(), OBJECT.into(), true).await.unwrap();
    assert_eq!(xl.buf.as_deref(), Some(b"xl.meta".as_slice()));

    let mut body = [0; 3];
    let size = port.read_file(&pair.ctx, path.clone(), FileSlice { offset: 5, buf: &mut body }, None).await.unwrap();
    assert_eq!((size, body), (3, *b"xyz"));
    let mut short = [0; 4];
    let error = port.read_file(&pair.ctx, path.clone(), FileSlice { offset: 5, buf: &mut short }, None).await.unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::UnexpectedEof);
    let mut reader = port.read_file_stream(&pair.ctx, path, 5, 3).await.unwrap();
    let mut streamed = Vec::new();
    reader.read_to_end(&mut streamed).await.unwrap();
    assert_eq!(streamed, b"xyz");
}

fn write_reply(mut request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
    let (route, query) = request_parts(&request.url);
    assert_eq!(request.method, "POST");
    assert_eq!(query[STORAGE_REST_FILE_PATH], OBJECT);
    let mut body = Vec::new();
    request.body.as_mut().unwrap().read_to_end(&mut body)?;
    assert_eq!(body, b"report bytes");
    match route {
        STORAGE_REST_METHOD_APPEND_FILE => Ok(response(200, Vec::new())),
        STORAGE_REST_METHOD_CREATE_FILE => {
            assert_eq!(query[STORAGE_REST_LENGTH], "12");
            assert_eq!(query[STORAGE_REST_ORIG_VOLUME], "archive-original");
            assert_eq!(request.content_length, 12);
            Ok(response(200, [32, 32, 0]))
        }
        _ => panic!("unexpected write RPC {route}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drive_append_and_create_send_payload_bytes_and_wait_for_the_final_create_reply() {
    let pair = GridPair::connected().await;
    let client = drive(&pair, Arc::new(RestFixture(write_reply)));
    let port: &dyn StorageAPI = &client;
    port.append_file(&pair.ctx, VOLUME.into(), OBJECT.into(), b"report bytes".to_vec()).await.unwrap();
    let mut body = b"report bytes".as_slice();
    let source = FileSource { size: body.len() as i64, reader: &mut body };
    port.create_file(&pair.ctx, "archive-original".into(), StoragePath::new(VOLUME, OBJECT), source).await.unwrap();
}

fn framed(body: Vec<u8>) -> Vec<u8> {
    [[32, 0].as_slice(), &body].concat()
}

fn bulk_read_reply(mut request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
    let (route, query) = request_parts(&request.url);
    let mut body = Vec::new();
    if let Some(reader) = request.body.as_mut() {
        reader.read_to_end(&mut body)?;
    }
    let payload = match route {
        STORAGE_REST_METHOD_READ_PARTS => {
            assert_eq!(msgp_decode_bytes::<ReadPartsReq>(&body)?.paths, vec!["part.1.meta", "part.2.meta"]);
            let part = ObjectPartInfo { number: 1, size: 3, ..Default::default() };
            ReadPartsResp { infos: vec![Some(Box::new(part)), None] }.encode_msg(Vec::new())
        }
        STORAGE_REST_METHOD_VERIFY_FILE => {
            assert_eq!(msgp_decode_bytes::<FileInfo>(&body)?.name, OBJECT);
            assert_eq!(query[STORAGE_REST_FILE_PATH], OBJECT);
            CheckPartsResp { results: vec![0, 1] }.encode_msg(Vec::new())
        }
        STORAGE_REST_METHOD_STAT_INFO_FILE => {
            assert_eq!(query[STORAGE_REST_GLOB], "true");
            let first = StatInfo { name: "first".into(), size: 12, ..Default::default() };
            let second = StatInfo { name: "second".into(), size: 3, ..Default::default() };
            [msgp_marshal(&first)?, msgp_marshal(&second)?].concat()
        }
        _ => panic!("unexpected bulk read RPC {route}"),
    };
    Ok(response(200, framed(payload)))
}

#[tokio::test]
async fn the_drive_decodes_bulk_part_results_and_consecutive_file_stats() {
    let pair = GridPair::connected().await;
    let client = drive(&pair, Arc::new(RestFixture(bulk_read_reply)));
    let port: &dyn StorageAPI = &client;
    let paths = vec!["part.1.meta".into(), "part.2.meta".into()];
    let parts = port.read_parts(&pair.ctx, VOLUME.into(), paths).await.unwrap();
    assert_eq!(parts[0].as_ref().unwrap().size, 3);
    assert!(parts[1].is_none());
    let info = FileInfo { name: OBJECT.into(), ..Default::default() };
    assert_eq!(port.verify_file(&pair.ctx, VOLUME.into(), OBJECT.into(), info).await.unwrap().results, [0, 1]);
    let stats = port.stat_info_file(&pair.ctx, VOLUME.into(), "daily/*".into(), true).await.unwrap();
    assert_eq!(stats.iter().map(|stat| (stat.name.as_str(), stat.size)).collect::<Vec<_>>(), [("first", 12), ("second", 3)]);
}

fn remove_reply(mut request: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
    let (route, query) = request_parts(&request.url);
    let mut body = Vec::new();
    if let Some(reader) = request.body.as_mut() {
        reader.read_to_end(&mut body)?;
    }
    let payload = match route {
        STORAGE_REST_METHOD_DELETE_BULK => {
            assert_eq!(request.content_length, body.len() as i64);
            assert_eq!(msgp_decode_bytes::<DeleteBulkReq>(&body)?.paths, vec![OBJECT]);
            framed(Vec::new())
        }
        STORAGE_REST_METHOD_CLEAN_ABANDONED => {
            assert_eq!(query[STORAGE_REST_FILE_PATH], OBJECT);
            framed(Vec::new())
        }
        STORAGE_REST_METHOD_DELETE_VERSIONS => {
            assert_eq!(query[STORAGE_REST_TOTAL_VERSIONS], "2");
            let mut input = std::io::Cursor::new(body);
            assert_eq!(msgp_decode::<FileInfoVersions>(&mut input)?.name, OBJECT);
            assert_eq!(msgp_decode::<FileInfoVersions>(&mut input)?.name, "already-deleted");
            let errors = DeleteVersionsErrsResp { errs: vec![String::new(), StorageError::FileNotFound.to_string()] };
            framed(errors.encode_msg(Vec::new()))
        }
        _ => panic!("unexpected removal RPC {route}"),
    };
    Ok(response(200, payload))
}

#[tokio::test]
async fn a_bulk_remove_sends_one_entry_per_object_and_preserves_per_object_errors() {
    let pair = GridPair::connected().await;
    let client = drive(&pair, Arc::new(RestFixture(remove_reply)));
    let port: &dyn StorageAPI = &client;
    port.delete_bulk(&pair.ctx, VOLUME.into(), vec![OBJECT.into()]).await.unwrap();
    port.clean_abandoned_data(&pair.ctx, VOLUME.into(), OBJECT.into()).await.unwrap();
    let versions = [OBJECT, "already-deleted"].map(|name| FileInfoVersions { name: name.into(), ..Default::default() });
    let errors = port.delete_versions(&pair.ctx, VOLUME.into(), versions.into(), DeleteOptions::default()).await;
    assert!(errors[0].is_none());
    assert_eq!(errors[1].as_ref().unwrap().downcast_ref(), Some(&StorageError::FileNotFound));
    assert!(port.delete_versions(&pair.ctx, VOLUME.into(), Vec::new(), DeleteOptions::default()).await.is_empty());
}

#[tokio::test]
async fn rest_level_drive_failures_keep_the_storage_error_and_cancelled_bulk_results_have_the_right_size() {
    let pair = GridPair::connected().await;
    let client = drive(&pair, Arc::new(RestFixture(|request: rest::HttpRequest| {
        assert!(request.context().is_cancelled());
        Ok(response(412, StorageError::DiskStale.to_string().into_bytes()))
    })));
    let ctx = Ctx::background().child();
    ctx.cancel();
    let error = client.append_file(&ctx, VOLUME.into(), OBJECT.into(), Vec::new()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::DiskNotFound));
    let result = client.delete_versions(&ctx, VOLUME.into(), vec![FileInfoVersions::default()], DeleteOptions::default()).await;
    assert_eq!(result[0].as_ref().unwrap().to_string(), "context canceled");
}

#[tokio::test]
async fn a_closed_rest_client_reports_a_missing_drive_without_sending_the_write() {
    let pair = GridPair::connected().await;
    let client = drive(&pair, Arc::new(RestFixture(|_: rest::HttpRequest| {
        panic!("a closed client must refuse the request before transport")
    })));
    client.close().unwrap();
    let error = client.append_file(&pair.ctx, VOLUME.into(), OBJECT.into(), b"late write".to_vec()).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&StorageError::DiskNotFound));
}

#[test]
fn storage_callers_distinguish_an_idle_disconnect_from_an_unknown_peer_handler() {
    let transport_error = crate::cmd::to_storage_err(anyhow::anyhow!("http: server closed idle connection"));
    assert_eq!(transport_error.downcast_ref(), Some(&StorageError::DiskNotFound));

    let unknown = crate::internal::grid::MuxProtoError::UnknownHandler.to_string();
    for peer_reply in [unknown, "Invalid Handler for type: StatVol".into()] {
        let handler_error = crate::cmd::to_storage_err(anyhow::anyhow!(peer_reply));
        assert_eq!(handler_error.downcast_ref(), Some(&StorageError::InconsistentDisk));
    }
}

#[tokio::test]
async fn a_cancelled_storage_request_keeps_its_cause_and_leaves_the_rest_client_online() {
    let pair = GridPair::waiting();
    let client = drive(&pair, Arc::new(RestFixture(|request: rest::HttpRequest| {
        assert!(request.ctx.is_cancelled());
        Err(s3lite_ctx::CtxError::Canceled.into())
    })));
    let request = pair.ctx.child();
    request.cancel();

    let error = client
        .append_file(&request, VOLUME.into(), OBJECT.into(), b"append".to_vec())
        .await
        .unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
    assert!(matches!(error.downcast_ref(), Some(crate::internal::grid::GridCtxError::Canceled)));
    assert!(client.rest_client.is_online());
}
