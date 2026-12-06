use super::*;
use crate::cmd::{AppState, Endpoint, InvalidArgument, ReqHead};
use ::http::{HeaderMap, Method, Request, Response, Uri};
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_hash::internal::hash;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, full_body};
use s3lite_time::Timestamp;
use s3lite_types::cmd::ProxyEndpoint;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

struct Peer;

#[async_trait::async_trait]
impl RoundTripper for Peer {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::GET);
        assert_eq!(request.uri().host(), Some("west.example.test"));
        assert_eq!(request.uri().path(), "/records");
        Ok(Response::new(full_body(Bytes::from_static(b"<ListBucketResult/>"))))
    }
}

#[tokio::test]
async fn listing_continuations_route_only_to_the_remote_node_named_by_the_token() {
    let app = AppState::new();
    *app.cells.rt.proxy_endpoints.write() = vec![
        ProxyEndpoint {
            endpoint: Endpoint {
                is_local: true,
                ..Default::default()
            },
            transport: None,
        },
        ProxyEndpoint {
            endpoint: Endpoint {
                url: s3lite_urlkit::URL {
                    host: "west.example.test:9000".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            transport: Some(Arc::new(Peer)),
        },
    ];
    let ctx = Ctx::background();
    let proxy = ProxyCtx {
        rt: app.host_ports(),
        ctx: &ctx,
    };
    let head = ReqHead::new(
        &Method::GET,
        &"/records?list-type=2".parse::<Uri>().unwrap(),
        &HeaderMap::new(),
        "192.0.2.10:9000",
        false,
    );
    let body = Bytes::new();
    for token in ["continuation", "continuation:0", "continuation:5"] {
        let (suffix, reply) = proxy_request_by_token(&proxy, (&head, &body), token, false).await;
        assert_eq!(suffix, "continuation");
        assert!(!reply.proxied);
        assert!(reply.reply.is_none());
    }

    let (continuation, reply) = proxy_request_by_token(&proxy, (&head, &body), "continuation:1", false).await;
    assert_eq!(continuation, "continuation");
    assert!(reply.proxied && reply.success);
    assert_eq!(reply.reply.unwrap().body, b"<ListBucketResult/>");
}

#[test]
fn multipart_checksum_preparation_installs_the_expected_hasher_and_refuses_an_algorithm_mismatch() {
    let ctx = Ctx::background();
    let reader = hash::new_reader(
        &ctx,
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"data")))),
        hash::Options {
            size: 4,
            actual_size: 4,
            ..Default::default()
        },
    )
    .unwrap();
    prepare_multipart_checksum_reader(&reader, &HashMap::new(), "records", "audit.log").unwrap();
    assert!(!reader.server_side_checksum_type().is_set());

    let crc32c = HashMap::from([(hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32C".into())]);
    prepare_multipart_checksum_reader(&reader, &crc32c, "records", "audit.log").unwrap();
    assert_eq!(reader.server_side_checksum_type().base(), hash::CHECKSUM_CRC32_C);
    prepare_multipart_checksum_reader(&reader, &crc32c, "records", "audit.log").unwrap();

    let crc32 = HashMap::from([(hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32".into())]);
    let error = prepare_multipart_checksum_reader(&reader, &crc32, "records", "audit.log").unwrap_err();
    let invalid = error.downcast_ref::<InvalidArgument>().unwrap();
    assert_eq!((&*invalid.bucket, &*invalid.object), ("records", "audit.log"));

    let unsupported = HashMap::from([(hash::SRV_MULTIPART_CHECKSUM.get().into(), "unsupported".into())]);
    let error = prepare_multipart_checksum_reader(&reader, &unsupported, "records", "audit.log").unwrap_err();
    assert!(error.downcast_ref::<InvalidArgument>().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multipart_checksum_preparation_keeps_the_checksum_supplied_with_the_request() {
    let ctx = Ctx::background();
    let mut reader = hash::new_reader(
        &ctx,
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"data")))),
        hash::Options { size: 4, actual_size: 4, ..Default::default() },
    ).unwrap();
    let algorithm = hash::CHECKSUM_CRC32_C;
    let checksum = hash::new_checksum_from_data(algorithm, b"data").unwrap();
    let mut headers = ::http::HeaderMap::new();
    headers.insert(algorithm.key().parse::<::http::HeaderName>().unwrap(), checksum.encoded.parse().unwrap());
    reader.add_checksum_no_trailer(&headers, false).unwrap();
    let metadata = HashMap::from([(hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32C".into())]);

    prepare_multipart_checksum_reader(&reader, &metadata, "records", "audit.log").unwrap();

    assert_eq!(reader.content_crc_type().base(), algorithm);
    assert!(!reader.server_side_checksum_type().is_set());
    let mut body = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut body).unwrap();
    assert_eq!(body, b"data");
}

#[test]
fn publishing_the_http_server_exposes_the_same_handle_to_shutdown() {
    let app = AppState::new();
    let server = Arc::new(crate::internal::http::new_server(vec![":9000".into()]));
    set_http_server(&app.infra, &app.life, Some(server.clone()));
    assert!(Arc::ptr_eq(&app.life.http_server.svc_arc().unwrap(), &server));
    set_http_server(&app.infra, &app.life, None);
    assert!(app.life.http_server.is_none());
}

#[derive(Clone, Default)]
struct ExportBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for ExportBuffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn metadata_exports_round_trip_files_and_directories_through_the_streaming_zip() {
    let buffer = ExportBuffer::default();
    let mut out = ZipOut::new(Box::new(buffer.clone()));
    let mtime = Timestamp::parse_rfc3339("2026-11-30T11:00:00Z").unwrap();
    out.add("records/", 0o755, mtime, &mut std::io::empty()).unwrap();
    let contents = br#"{"size":1024,"type":"hard"}"#;
    out.add("records/quota.json", 0o640, mtime, &mut Cursor::new(contents))
        .unwrap();
    out.close().unwrap();
    out.close().unwrap();
    assert!(out.add("late.json", 0o640, mtime, &mut std::io::empty()).is_err());

    let mut archive = ZipIn::new(buffer.0.lock().clone()).unwrap();
    let mut entries = archive.names();
    entries.sort();
    assert_eq!(entries, ["records/", "records/quota.json"]);
    assert_eq!(archive.size("records/quota.json"), contents.len() as i64);
    assert_eq!(archive.size("missing.json"), 0);
    let missing = archive.open("missing.json").err().unwrap();
    assert_eq!(
        missing.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
    );
    let mut quota = archive.open("records/quota.json").unwrap();
    assert_eq!(quota.unix_mode().unwrap() & 0o777, 0o640);
    let mut data = Vec::new();
    quota.read_to_end(&mut data).unwrap();
    assert_eq!(data, contents);
}

#[test]
fn metadata_imports_distinguish_a_damaged_entry_from_a_missing_one() {
    let buffer = ExportBuffer::default();
    let mut out = ZipOut::new(Box::new(buffer.clone()));
    out.add("records/quota.json", 0o640, Timestamp::default(), &mut Cursor::new(b"{}")).unwrap();
    out.close().unwrap();
    let mut damaged = buffer.0.lock().clone();
    // Keep the central directory and corrupt this entry's local file header.
    assert_eq!(&damaged[..4], b"PK\x03\x04");
    damaged[0] = 0;

    let mut archive = ZipIn::new(damaged).unwrap();
    assert_eq!(archive.names(), ["records/quota.json"]);
    let error = archive.open("records/quota.json").err().unwrap();
    assert!(matches!(error.downcast_ref::<zip::result::ZipError>(), Some(zip::result::ZipError::InvalidArchive(_))));
}

struct ClosedExportSink;

impl Write for ClosedExportSink {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct DamagedExportSource;

impl Read for DamagedExportSource {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
    }
}

#[test]
fn metadata_exports_return_write_and_read_failures_to_the_request() {
    for name in ["records/", "records/quota.json"] {
        let mut export = ZipOut::new(Box::new(ClosedExportSink));
        let error = export.add(name, 0o640, Timestamp::default(), &mut std::io::empty()).unwrap_err();
        assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::BrokenPipe), "{error}");
    }
    let mut export = ZipOut::new(Box::new(ClosedExportSink));
    let error = export.close().unwrap_err();
    assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::BrokenPipe), "{error}");

    let mut export = ZipOut::new(Box::new(ExportBuffer::default()));
    let error = export.add("records/quota.json", 0o640, Timestamp::default(), &mut DamagedExportSource).unwrap_err();
    assert!(s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::UnexpectedEof), "{error}");
}

#[test]
fn a_metadata_upload_without_a_zip_directory_is_refused() {
    let error = ZipIn::new(b"PK\x03\x04".to_vec()).err().unwrap();
    assert!(matches!(error.downcast_ref::<zip::result::ZipError>(), Some(zip::result::ZipError::InvalidArchive(_))));
}
