use super::*;
use ::http::{Method, Request, Response, StatusCode};
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, body_reader, full_body};
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetResult {
    Written,
    AlreadyPresent,
    RejectPart,
    RejectStart,
    RetryAbort,
}

struct MultipartTarget {
    result: TargetResult,
    payload: Vec<u8>,
    operations: Mutex<Vec<&'static str>>,
}

fn reply(status: StatusCode, xml: &'static [u8]) -> Result<Response<ReqBody>> {
    Ok(Response::builder().status(status).body(full_body(Bytes::from_static(xml)))?)
}

#[async_trait::async_trait]
impl RoundTripper for MultipartTarget {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert_eq!(request.uri().path(), "/replica/report.txt");
        let query = request.uri().query().unwrap();
        match *request.method() {
            Method::POST if matches!(query, "uploads" | "uploads=") => {
                self.operations.lock().push("start");
                assert!(!request.headers().contains_key("x-s3lite-source-mtime"));
                if self.result == TargetResult::AlreadyPresent {
                    return reply(StatusCode::PRECONDITION_FAILED, b"<Error><Code>PreconditionFailed</Code></Error>");
                }
                if self.result == TargetResult::RejectStart {
                    return reply(StatusCode::SERVICE_UNAVAILABLE, b"<Error><Code>ServiceUnavailable</Code></Error>");
                }
                reply(
                    StatusCode::OK,
                    b"<InitiateMultipartUploadResult><UploadId>replica-upload</UploadId></InitiateMultipartUploadResult>",
                )
            }
            Method::PUT => {
                self.operations.lock().push("part");
                assert!(query.contains("uploadId=replica-upload"));
                assert!(query.contains("partNumber=1"));
                assert_eq!(request.headers()[xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()], "true");
                let mut bytes = Vec::new();
                body_reader(request.into_body()).read_to_end(&mut bytes).await?;
                assert_eq!(bytes, self.payload);
                if matches!(self.result, TargetResult::RejectPart | TargetResult::RetryAbort) {
                    return reply(StatusCode::FORBIDDEN, b"<Error><Code>AccessDenied</Code></Error>");
                }
                Ok(Response::builder().header("ETag", "\"8d777f385d3dfec8815d20f7496026dc\"").body(full_body(Bytes::new()))?)
            }
            Method::POST => {
                self.operations.lock().push("complete");
                assert_eq!(query, "uploadId=replica-upload");
                assert_eq!(request.headers()["x-s3lite-source-mtime"], "2026-11-30T10:02:00Z");
                assert_eq!(request.headers()["x-s3lite-source-etag"], "8d777f385d3dfec8815d20f7496026dc-1");
                assert_eq!(request.headers()[xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()], "true");
                let mut bytes = Vec::new();
                body_reader(request.into_body()).read_to_end(&mut bytes).await?;
                let xml = std::str::from_utf8(&bytes)?;
                assert!(xml.contains("<PartNumber>1</PartNumber>"));
                assert!(xml.contains("8d777f385d3dfec8815d20f7496026dc"));
                reply(StatusCode::OK, b"<CompleteMultipartUploadResult><ETag>replica-etag</ETag></CompleteMultipartUploadResult>")
            }
            Method::DELETE => {
                let mut operations = self.operations.lock();
                operations.push("abort");
                assert_eq!(query, "uploadId=replica-upload");
                if self.result == TargetResult::RetryAbort && operations.iter().filter(|&&operation| operation == "abort").count() == 1 {
                    return reply(StatusCode::SERVICE_UNAVAILABLE, b"<Error><Code>ServiceUnavailable</Code></Error>");
                }
                reply(StatusCode::NO_CONTENT, b"")
            }
            _ => panic!("unexpected multipart operation {}", request.method()),
        }
    }
}

async fn replicate_to(result: TargetResult) -> (Result<()>, Vec<&'static str>) {
    let app = AppState::new();
    let ctx = Ctx::background();
    let peer = Arc::new(MultipartTarget { result, payload: b"data".to_vec(), operations: Mutex::new(Vec::new()) });
    let core = core(peer.clone());
    let modified = Timestamp::parse_rfc3339("2026-11-30T10:02:00Z").unwrap();
    let source = ObjectInfo {
        name: "report.txt".into(),
        size: 4,
        mod_time: modified,
        e_tag: "8d777f385d3dfec8815d20f7496026dc-1".into(),
        parts: vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, ..Default::default() }],
        ..Default::default()
    };
    let target = UploadTarget { config: app.host_ports(), ctx: &ctx, core: &core, bucket: "replica", object: "report.txt" };
    let options = s3c::PutObjectOptions {
        internal: s3c::AdvancedPutOptions { source_m_time: modified, ..Default::default() },
        ..Default::default()
    };
    let result = MultipartReplication::new(target, &source, options).replicate(&mut Cursor::new(b"data")).await;
    let operations = peer.operations.lock().clone();
    (result, operations)
}

fn core(transport: Arc<dyn RoundTripper>) -> s3c::Core {
    let client = s3c::new(
        "replica.example.test",
        s3c::Options {
            transport: Some(transport),
            region: "us-east-1".into(),
            bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        },
    ).unwrap();
    s3c::Core { client }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multipart_replication_carries_the_part_and_sets_source_metadata_on_completion() {
    let (result, operations) = replicate_to(TargetResult::Written).await;
    result.unwrap();
    assert_eq!(operations, ["start", "part", "complete"]);
}

#[tokio::test]
async fn multipart_replication_skips_the_version_when_the_target_already_has_it() {
    let (result, operations) = replicate_to(TargetResult::AlreadyPresent).await;
    result.unwrap();
    assert_eq!(operations, ["start"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_part_aborts_the_new_upload_and_reports_the_target_error() {
    let (result, operations) = replicate_to(TargetResult::RejectPart).await;
    assert_eq!(s3c::to_error_response(&result.unwrap_err()).code, "AccessDenied");
    assert_eq!(operations, ["start", "part", "abort"]);
}

#[tokio::test(start_paused = true)]
async fn initialization_retries_an_unavailable_target_and_reports_the_error_without_an_upload() {
    let (result, operations) = replicate_to(TargetResult::RejectStart).await;
    assert_eq!(s3c::to_error_response(&result.unwrap_err()).code, "ServiceUnavailable");
    assert_eq!(operations, vec!["start"; UPLOAD_ATTEMPTS]);
}

#[tokio::test(start_paused = true)]
async fn an_abort_retries_a_temporary_error_and_keeps_the_original_upload_error() {
    let (result, operations) = replicate_to(TargetResult::RetryAbort).await;
    assert_eq!(s3c::to_error_response(&result.unwrap_err()).code, "AccessDenied");
    assert_eq!(operations, ["start", "part", "abort", "abort"]);
}

#[tokio::test]
async fn user_encrypted_multipart_replication_copies_the_stored_ciphertext_length() {
    use crate::internal::crypto::Type;

    let app = AppState::new();
    let ctx = Ctx::background();
    let key = crypto::ObjectKey([10u8; 32]);
    let sealed = key.seal(&[7u8; 32], [1u8; 32], &crypto::SSEC.string(), crypto::ObjectPath { bucket: "records", object: "report.txt" });
    let mut ciphertext = Vec::new();
    s3lite_sio::encrypt(&mut ciphertext, &mut Cursor::new(b"data"), s3lite_sio::Config {
        key: key.0.to_vec(),
        min_version: s3lite_sio::VERSION20,
        ..Default::default()
    }).unwrap();
    let part = ObjectPartInfo { number: 1, size: ciphertext.len() as i64, actual_size: 4, ..Default::default() };
    let source = ObjectInfo {
        bucket: "records".into(),
        name: "report.txt".into(),
        user_defined: crypto::SSEC.create_metadata(None, &sealed),
        ..Default::default()
    };
    let peer = Arc::new(MultipartTarget {
        result: TargetResult::Written,
        payload: ciphertext.clone(),
        operations: Mutex::new(Vec::new()),
    });
    let core = core(peer.clone());
    let target = UploadTarget { config: app.host_ports(), ctx: &ctx, core: &core, bucket: "replica", object: "report.txt" };
    let mut upload = MultipartReplication::new(target, &source, s3c::PutObjectOptions::default());
    upload.upload_id = "replica-upload".into();

    let uploaded = upload.upload_part(&mut Cursor::new(ciphertext), &part).await.unwrap();
    assert_eq!((uploaded.part_number, uploaded.e_tag.as_str()), (1, "8d777f385d3dfec8815d20f7496026dc"));
    assert_eq!(*peer.operations.lock(), ["part"]);
}

#[derive(Default)]
struct CompletionTarget {
    checksums: Mutex<Vec<Option<String>>>,
}

#[async_trait::async_trait]
impl RoundTripper for CompletionTarget {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::POST);
        assert_eq!(request.uri().path(), "/replica/report.txt");
        assert_eq!(request.uri().query(), Some("uploadId=replica-upload"));
        let checksum = request.headers().get(REPLICATION_SSEC_CHECKSUM_HEADER.get())
            .map(|value| value.to_str().map(str::to_owned)).transpose()?;
        self.checksums.lock().push(checksum);
        reply(StatusCode::OK, b"<CompleteMultipartUploadResult><ETag>replica-etag</ETag></CompleteMultipartUploadResult>")
    }
}

#[tokio::test]
async fn encrypted_multipart_completion_forwards_a_checksum_retained_in_source_metadata() {
    use base64::Engine as _;
    use crate::internal::crypto::Type;

    let app = AppState::new();
    let ctx = Ctx::background();
    let peer = Arc::new(CompletionTarget::default());
    let core = core(peer.clone());
    let key = crypto::ObjectKey([10u8; 32]);
    let sealed = key.seal(&[7u8; 32], [1u8; 32], &crypto::SSEC.string(), crypto::ObjectPath { bucket: "records", object: "report.txt" });
    let mut digest = hash::new_checksum_from_data(hash::CHECKSUM_CRC32_C, b"data").unwrap();
    let checksum = base64::engine::general_purpose::STANDARD.encode(
        metadata_encrypter(key)("object-checksum", &digest.append_to(Vec::new(), None)),
    );

    for stored in [Some(checksum.as_str()), None, Some("")] {
        let mut user_defined = crypto::SSEC.create_metadata(None, &sealed);
        if let Some(stored) = stored {
            user_defined.insert(REPLICATION_SSEC_CHECKSUM_HEADER.get().into(), stored.into());
        }
        let source = ObjectInfo { bucket: "records".into(), name: "report.txt".into(), user_defined, ..Default::default() };
        let target = UploadTarget { config: app.host_ports(), ctx: &ctx, core: &core, bucket: "replica", object: "report.txt" };
        let mut upload = MultipartReplication::new(target, &source, s3c::PutObjectOptions::default());
        upload.upload_id = "replica-upload".into();
        upload.complete(vec![s3c::CompletePart { part_number: 1, e_tag: "8d777f385d3dfec8815d20f7496026dc".into(), ..Default::default() }]).await.unwrap();
    }

    assert_eq!(*peer.checksums.lock(), [Some(checksum), None, None]);
}

#[tokio::test]
async fn checksummed_multipart_requests_use_the_part_checksum_and_send_the_composite_digest_without_the_count() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let core = core(Arc::new(MultipartTarget { result: TargetResult::Written, payload: Vec::new(), operations: Mutex::new(Vec::new()) }));
    let algorithm = hash::CHECKSUM_CRC32_C;
    let digests = [b"first".as_slice(), b"last".as_slice()].map(|part| hash::new_checksum_from_data(algorithm, part).unwrap());
    let data = digests.iter().flat_map(|digest| digest.raw.iter().copied()).collect::<Vec<_>>();
    let multipart_type = algorithm | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
    let mut composite = hash::new_checksum_from_data(multipart_type, &data).unwrap();
    let checksum = composite.append_to(Vec::new(), Some(&data));
    let part = ObjectPartInfo { number: 1, checksums: hash::read_part_check_sums(&checksum).remove(0), ..Default::default() };
    let source = ObjectInfo { checksum, parts: vec![part], ..Default::default() };
    let target = UploadTarget { config: app.host_ports(), ctx: &ctx, core: &core, bucket: "replica", object: "report.txt" };
    let upload = MultipartReplication::new(target, &source, s3c::PutObjectOptions::default());

    let headers = upload.part_header(false, &source.parts[0]).await;
    let name = s3lite_kernel::domain::kernel::headerkey::canonical_mime_key(&algorithm.key());
    assert_eq!(headers[&name], [digests[0].encoded.clone()]);
    let completion = upload.completion_metadata().await;
    assert_eq!(completion[&algorithm.key()], composite.encoded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replication_part_reader_leaves_the_next_part_unread_at_its_boundary() {
    use std::io::Read;

    let mut source = Cursor::new(b"firstsecond");
    {
        let mut reader = PartReader::new(&mut source, 5);
        let mut first = [0; 8];
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        assert_eq!(reader.read(&mut first).unwrap(), 5);
        assert_eq!(&first[..5], b"first");
        assert_eq!(reader.read(&mut first).unwrap(), 0);
    }
    let mut tail = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut source, &mut tail).await.unwrap();
    assert_eq!(tail, b"second");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_compressed_part_without_a_known_plaintext_size_aborts_replication() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let peer = Arc::new(MultipartTarget { result: TargetResult::Written, payload: Vec::new(), operations: Mutex::new(Vec::new()) });
    let core = core(peer.clone());
    let metadata = HashMap::from([(
        format!("{RESERVED_METADATA_PREFIX}compression"),
        s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.into(),
    )]);
    // The compressed upload writer can persist -1 when it cannot obtain the original length.
    let source = ObjectInfo {
        bucket: "records".into(),
        name: "report.txt".into(),
        e_tag: "8d777f385d3dfec8815d20f7496026dc-1".into(),
        size: 27,
        user_defined: metadata,
        parts: vec![ObjectPartInfo { number: 1, size: 27, actual_size: -1, ..Default::default() }],
        ..Default::default()
    };
    let target = UploadTarget { config: app.host_ports(), ctx: &ctx, core: &core, bucket: "replica", object: "report.txt" };

    let result = MultipartReplication::new(target, &source, s3c::PutObjectOptions::default()).replicate(&mut Cursor::new(b"data")).await;

    assert_eq!(result.unwrap_err().to_string(), "ssec(false): Part size mismatch: got 0, want -1");
    assert_eq!(*peer.operations.lock(), ["start", "part", "abort"]);
}
