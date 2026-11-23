//! Reading objects that are stored compressed, encrypted or both: whole, by range, by part number and with a failing key.
use s3lite_service_core::cmd::HostPorts;
use crate::fixture::BUCKET;
use crate::request::{head_with, ssec_headers};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_ports::ports::object::ReadRequest;
use s3lite_services::cmd::{ObjRef, compression_index_encrypter, encrypt_request, new_s2_compress_stream};
use s3lite_testkit::services_server::{TestServer, stored_reader_of};
use s3lite_types::cmd::{HTTPRangeSpec, PreConditionFailed};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::collections::HashMap;
use std::sync::Arc;

const LARGE: usize = (9 << 20) + 12_345;

fn text(length: usize) -> Vec<u8> {
    (0..length).map(|index| b"the quick brown fox "[index % 20] ^ u8::try_from((index / 4096) % 3).unwrap()).collect()
}

async fn server(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    server
}

/// What a compressed PUT stores: the S2 stream and, for a large object, the index of its blocks.
async fn compress(data: &[u8], encrypted: bool) -> (Vec<u8>, Vec<u8>) {
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(data.to_vec())), data.len() as i64, encrypted);
    let stored = s3lite_rt::io::read_all(&mut stream.reader).await.expect("compressed bytes");
    (stored, (stream.index)())
}

fn compression_metadata(actual_size: usize) -> HashMap<String, String> {
    HashMap::from([
        (format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2".to_string()),
        (format!("{RESERVED_METADATA_PREFIX}actual-size"), actual_size.to_string()),
    ])
}

fn index_callback(index: Vec<u8>) -> Option<Arc<dyn Fn() -> Vec<u8> + Send + Sync>> {
    Some(Arc::new(move || index.clone()))
}

async fn store(server: &TestServer, object: &str, stored: &[u8], actual_size: usize, options: ObjectOptions) {
    let reader = stored_reader_of(stored, actual_size as i64);
    server.objects().put_object(&Ctx::background(), ObjectRef::new(BUCKET, object), reader, options).await.expect("stored object");
}

fn range(start: i64, end: i64) -> Option<HTTPRangeSpec> {
    Some(HTTPRangeSpec { start, end, is_suffix_length: false })
}

fn suffix(length: i64) -> Option<HTTPRangeSpec> {
    Some(HTTPRangeSpec { start: -length, end: -1, is_suffix_length: true })
}

async fn read(server: &TestServer, object: &str, rs: Option<HTTPRangeSpec>, headers: ::http::HeaderMap, options: ObjectOptions) -> anyhow::Result<Vec<u8>> {
    let request = ReadRequest { rs, headers };
    let mut reader = server.objects().get_object_n_info(&Ctx::background(), ObjectRef::new(BUCKET, object), request, options).await?;
    let mut body = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut body).await?;
    reader.close()?;
    Ok(body)
}

async fn read_plain(server: &TestServer, object: &str, rs: Option<HTTPRangeSpec>) -> Vec<u8> {
    read(server, object, rs, ::http::HeaderMap::new(), ObjectOptions::default()).await.expect("body")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_object_is_read_whole_and_by_range() {
    let node = server("reading-compressed").await;
    let data = text(300_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    assert_eq!(read_plain(&node, "c", None).await, data);
    assert_eq!(read_plain(&node, "c", range(0, 99)).await, data[..100]);
    assert_eq!(read_plain(&node, "c", range(150_000, 150_999)).await, data[150_000..151_000]);
    assert_eq!(read_plain(&node, "c", range(299_000, -1)).await, data[299_000..]);
    assert_eq!(read_plain(&node, "c", suffix(500)).await, data[data.len() - 500..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_range_past_the_end_of_a_compressed_object_is_refused() {
    let node = server("reading-compressed-range").await;
    let data = text(10_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    let error = read(&node, "c", range(20_000, -1), ::http::HeaderMap::new(), ObjectOptions::default()).await.expect_err("past the end");
    assert!(error.to_string().to_lowercase().contains("range"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_compressed_object_is_entered_in_the_middle_through_its_index() {
    let node = server("reading-indexed").await;
    let data = text(LARGE);
    let (stored, index) = compress(&data, false).await;
    assert!(!index.is_empty());
    let options = ObjectOptions { user_defined: compression_metadata(data.len()), index_cb: index_callback(index), ..Default::default() };
    store(&node, "big", &stored, data.len(), options).await;
    let (start, end) = (9_000_000_i64, 9_100_000_i64);
    assert_eq!(read_plain(&node, "big", range(start, end)).await, data[start as usize..=end as usize]);
    assert_eq!(read_plain(&node, "big", suffix(1000)).await, data[data.len() - 1000..]);
    assert_eq!(read_plain(&node, "big", None).await.len(), data.len(), "the whole object is read with read-ahead");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_number_selects_the_stored_part_of_a_compressed_object() {
    let node = server("reading-part").await;
    let data = text(50_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    let options = ObjectOptions { part_number: 1, ..Default::default() };
    assert_eq!(read(&node, "c", None, ::http::HeaderMap::new(), options).await.expect("part one"), data);
}

fn refuse_every_read() -> s3lite_ports::cmd::CheckPreconditionFn {
    Arc::new(|_| Box::pin(async { true }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_precondition_that_fails_stops_the_read_of_a_stored_object() {
    let node = server("reading-precondition").await;
    node.put_object(BUCKET, "plain", b"data").await;
    let data = text(10_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    for object in ["plain", "c"] {
        let options = ObjectOptions { check_precond_fn: Some(refuse_every_read()), ..Default::default() };
        let error = read(&node, object, None, ::http::HeaderMap::new(), options).await.expect_err("precondition");
        assert!(s3lite_errkit::find::<_, PreConditionFailed>(&error).is_some(), "{object}: {error:#}");
    }
}

/// What an SSE-C PUT stores for `data` under the customer key of `ssec_headers`: the encrypted stream and the metadata.
async fn encrypted(node: &TestServer, object: &str, data: Vec<u8>) -> (Vec<u8>, HashMap<String, String>, s3lite_services::internal::crypto::ObjectKey) {
    let request = head_with(&format!("/{BUCKET}/{object}"), ssec_headers());
    let mut metadata = HashMap::new();
    let env = (HostPorts::of(node.app), &Ctx::background());
    let (mut reader, key) = encrypt_request(env, Box::new(std::io::Cursor::new(data)), &request, ObjRef { bucket: BUCKET, object }, &mut metadata).await.expect("encrypted");
    let mut stored = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut stored).expect("stream");
    (stored, metadata, key)
}

fn customer_headers(object: &str) -> ::http::HeaderMap {
    head_with(&format!("/{BUCKET}/{object}"), ssec_headers()).headers
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_object_is_decrypted_whole_and_by_range() {
    let node = server("reading-ssec").await;
    let data = text(300_000);
    let (stored, metadata, _) = encrypted(&node, "e", data.clone()).await;
    store(&node, "e", &stored, data.len(), ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    let get = |rs| read(&node, "e", rs, customer_headers("e"), ObjectOptions::default());
    assert_eq!(get(None).await.expect("whole"), data);
    assert_eq!(get(range(70_000, 200_000)).await.expect("range"), data[70_000..=200_000]);
    assert_eq!(get(suffix(1000)).await.expect("suffix"), data[data.len() - 1000..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_object_is_not_given_to_a_wrong_or_missing_key() {
    let node = server("reading-ssec-refused").await;
    let data = text(10_000);
    let (stored, metadata, _) = encrypted(&node, "e", data.clone()).await;
    store(&node, "e", &stored, data.len(), ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    assert!(read(&node, "e", None, ::http::HeaderMap::new(), ObjectOptions::default()).await.is_err());
    let mut wrong = customer_headers("e");
    wrong.insert("x-amz-server-side-encryption-customer-key", base64_of(b"fedcba9876543210fedcba9876543210").parse().unwrap());
    wrong.insert("x-amz-server-side-encryption-customer-key-md5", md5_base64_of(b"fedcba9876543210fedcba9876543210").parse().unwrap());
    assert!(read(&node, "e", None, wrong, ObjectOptions::default()).await.is_err());
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn md5_base64_of(bytes: &[u8]) -> String {
    use md5::Digest;
    base64_of(&md5::Md5::digest(bytes))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_is_compressed_and_encrypted_is_entered_through_its_encrypted_index() {
    let node = server("reading-both").await;
    let data = text(LARGE);
    let (compressed, index) = compress(&data, true).await;
    let (stored, mut metadata, key) = encrypted(&node, "both", compressed).await;
    metadata.extend(compression_metadata(data.len()));
    let sealed_index = std::sync::Mutex::new(compression_index_encrypter(key, Box::new(move || index.clone())));
    let index_cb: Arc<dyn Fn() -> Vec<u8> + Send + Sync> = Arc::new(move || (sealed_index.lock().unwrap())());
    store(&node, "both", &stored, data.len(), ObjectOptions { user_defined: metadata, index_cb: Some(index_cb), ..Default::default() }).await;
    let headers = || customer_headers("both");
    let (start, end) = (8_500_000_i64, 8_600_000_i64);
    let middle = read(&node, "both", range(start, end), headers(), ObjectOptions::default()).await.expect("range");
    assert_eq!(middle, data[start as usize..=end as usize]);
    let head = read(&node, "both", range(0, 999), headers(), ObjectOptions::default()).await.expect("start");
    assert_eq!(head, data[..1000]);
    let whole = read(&node, "both", None, headers(), ObjectOptions::default()).await.expect("whole");
    assert!(whole == data);
    let without_key = read(&node, "both", None, ::http::HeaderMap::new(), ObjectOptions::default()).await;
    assert!(without_key.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_precondition_that_passes_lets_the_read_through() {
    let node = server("reading-precondition-passes").await;
    let data = text(10_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    let options = ObjectOptions { check_precond_fn: Some(Arc::new(|_| Box::pin(async { false }))), ..Default::default() };
    assert_eq!(read(&node, "c", None, ::http::HeaderMap::new(), options).await.expect("read"), data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_number_past_the_last_part_reads_the_last_part() {
    let node = server("reading-part-past").await;
    let data = text(50_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    let options = ObjectOptions { part_number: 5, ..Default::default() };
    assert_eq!(read(&node, "c", None, ::http::HeaderMap::new(), options).await.expect("last part"), data);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_object_of_over_a_hundred_megabytes_is_read_ahead() {
    let node = server("reading-read-ahead").await;
    let data = vec![7u8; 101 << 20];
    let (stored, _) = compress(&data, false).await;
    store(&node, "huge", &stored, data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    let body = read_plain(&node, "huge", None).await;
    assert!(body.len() == data.len() && body.iter().all(|byte| *byte == 7));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_stream_that_ends_before_the_offset_fails_the_ranged_read() {
    let node = server("reading-truncated").await;
    let data = text(100_000);
    let (stored, _) = compress(&data, false).await;
    store(&node, "c", &stored[..stored.len() / 2], data.len(), ObjectOptions { user_defined: compression_metadata(data.len()), ..Default::default() }).await;
    let error = read(&node, "c", range(90_000, -1), ::http::HeaderMap::new(), ObjectOptions::default()).await.expect_err("the stream is cut off");
    assert!(!error.to_string().is_empty());
}

fn copy_source_headers(object: &str) -> ::http::HeaderMap {
    let mut headers = ::http::HeaderMap::new();
    for (name, value) in customer_headers(object).iter() {
        let renamed = name.as_str().replace("x-amz-server-side-encryption-customer-", "x-amz-copy-source-server-side-encryption-customer-");
        headers.insert(::http::HeaderName::from_bytes(renamed.as_bytes()).unwrap(), value.clone());
    }
    headers
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_source_of_a_copy_is_opened_with_the_copy_source_key() {
    let node = server("reading-copy-source").await;
    let data = text(100_000);
    let (stored, metadata, _) = encrypted(&node, "e", data.clone()).await;
    store(&node, "e", &stored, data.len(), ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    assert_eq!(read(&node, "e", None, copy_source_headers("e"), ObjectOptions::default()).await.expect("copy source"), data);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_object_refuses_a_range_past_its_end_and_a_size_that_cannot_be_right() {
    let node = server("reading-ssec-bad").await;
    let data = text(10_000);
    let (stored, metadata, _) = encrypted(&node, "e", data.clone()).await;
    store(&node, "e", &stored, data.len(), ObjectOptions { user_defined: metadata.clone(), ..Default::default() }).await;
    assert!(read(&node, "e", range(1_000_000, -1), customer_headers("e"), ObjectOptions::default()).await.is_err());
    store(&node, "short", &stored[..10], 10, ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    assert!(read(&node, "short", None, customer_headers("short"), ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_and_encrypted_object_is_not_given_to_a_wrong_key() {
    let node = server("reading-both-wrong-key").await;
    let data = text(LARGE);
    let (compressed, index) = compress(&data, true).await;
    let (stored, mut metadata, key) = encrypted(&node, "both", compressed).await;
    metadata.extend(compression_metadata(data.len()));
    let sealed_index = std::sync::Mutex::new(compression_index_encrypter(key, Box::new(move || index.clone())));
    let index_cb: Arc<dyn Fn() -> Vec<u8> + Send + Sync> = Arc::new(move || (sealed_index.lock().unwrap())());
    store(&node, "both", &stored, data.len(), ObjectOptions { user_defined: metadata, index_cb: Some(index_cb), ..Default::default() }).await;
    let mut wrong = customer_headers("both");
    wrong.insert("x-amz-server-side-encryption-customer-key", base64_of(b"fedcba9876543210fedcba9876543210").parse().unwrap());
    wrong.insert("x-amz-server-side-encryption-customer-key-md5", md5_base64_of(b"fedcba9876543210fedcba9876543210").parse().unwrap());
    assert!(read(&node, "both", range(8_500_000, 8_600_000), wrong, ObjectOptions::default()).await.is_err());
}
