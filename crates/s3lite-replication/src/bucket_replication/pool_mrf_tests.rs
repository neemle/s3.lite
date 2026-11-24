//! What the failed objects of a node are checked against when they are healed, the checksum a multipart replica is sent with,
//! and how the failed objects of a bucket are reported.
use crate::MRFReplicateEntries;
use crate::MRFReplicateEntry;
use crate::MRF_META_VERSION;
use super::*;
use crate::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::internal::hash;
use std::time::Duration;

const VERSION: &str = "00000000-0000-4000-8000-000000000001";

fn entry(bucket: &str, object: &str) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: bucket.to_string(), object: object.to_string(), retry_count: 1, ..Default::default() }
}

fn marker() -> ObjectInfo {
    ObjectInfo { bucket: "bucket".to_string(), name: "dir/object".to_string(), version_id: VERSION.to_string(), delete_marker: true, mod_time: s3lite_time::Timestamp::now(), ..Default::default() }
}

fn refused() -> Error {
    anyhow::Error::new(MethodNotAllowed::default())
}

#[test]
fn a_delete_marker_is_healed_from_the_refusal_of_its_version_and_from_nothing_else() {
    let entry = entry("bucket", "dir/object");
    assert!(is_valid_marker(Some(&refused()), &marker(), VERSION, &entry));

    assert!(!is_valid_marker(None, &marker(), VERSION, &entry), "no refusal, no marker");
    assert!(!is_valid_marker(Some(&anyhow!("another error")), &marker(), VERSION, &entry), "only a method not allowed carries a marker");
    assert!(!is_valid_marker(Some(&refused()), &ObjectInfo { delete_marker: false, ..marker() }, VERSION, &entry), "an object is not a marker");
    assert!(!is_valid_marker(Some(&refused()), &ObjectInfo { mod_time: s3lite_time::Timestamp::default(), ..marker() }, VERSION, &entry), "a marker without a time");
}

#[test]
fn a_delete_marker_is_healed_only_when_it_is_the_marker_of_the_entry() {
    let entry = entry("bucket", "dir/object");
    assert!(!is_valid_marker(Some(&refused()), &marker(), "", &entry), "the lookup was not of a version");
    assert!(!is_valid_marker(Some(&refused()), &ObjectInfo { version_id: "other".to_string(), ..marker() }, VERSION, &entry), "another version");
    assert!(!is_valid_marker(Some(&refused()), &ObjectInfo { bucket: "other".to_string(), ..marker() }, VERSION, &entry), "another bucket");
    assert!(!is_valid_marker(Some(&refused()), &ObjectInfo { name: String::new(), ..marker() }, VERSION, &entry), "a marker without a name");
    assert!(!is_valid_marker(Some(&refused()), &marker(), VERSION, &MRFReplicateEntry { object: "dir/other".to_string(), ..entry.clone() }), "another object");
}

#[test]
fn the_object_of_a_directory_marker_is_compared_by_its_decoded_name() {
    let directory = ObjectInfo { name: "dir/".to_string(), ..marker() };
    assert!(is_valid_marker(Some(&refused()), &directory, VERSION, &entry("bucket", "dir__XLDIR__")));
    assert!(!is_valid_marker(Some(&refused()), &directory, VERSION, &entry("bucket", "dir")));
}

/// An object with the checksum of the algorithm `algorithm` stored the way the object layer stores it, with the flags of `kind`.
fn stored(algorithm: hash::ChecksumType, kind: hash::ChecksumType, parts: i64) -> ObjectInfo {
    let mut checksum = hash::new_checksum_from_data(algorithm, b"object data").unwrap();
    checksum.type_ = kind;
    checksum.want_parts = parts;
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), checksum: checksum.append_to(Vec::new(), None), ..Default::default() }
}

fn config() -> HostPorts<'static> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.host_ports()
}

#[tokio::test]
async fn the_checksum_of_an_object_goes_with_its_algorithm_and_without_a_type_for_a_single_part_object() {
    let (metadata, multipart) = get_crc_meta(config(), &ObjectInfo::default(), 0, None).await;
    assert!(metadata.is_empty() && !multipart, "an object without a checksum");

    let single = stored(hash::CHECKSUM_CRC32_C, hash::CHECKSUM_CRC32_C, 0);
    let (metadata, multipart) = get_crc_meta(config(), &single, 0, None).await;
    assert!(!multipart);
    let key = hash::CHECKSUM_CRC32_C.key();
    assert_eq!(metadata.get(xhttp::AMZ_CHECKSUM_ALGO).map(String::as_str), Some("CRC32C"));
    assert_eq!(metadata.len(), 2, "{metadata:?}");
    assert!(!metadata[&key].is_empty());
    assert!(!metadata.contains_key(xhttp::AMZ_CHECKSUM_TYPE));
}

#[tokio::test]
async fn a_multipart_checksum_of_the_whole_object_is_sent_with_its_type_and_a_composite_one_without() {
    let full = stored(hash::CHECKSUM_CRC32_C, hash::CHECKSUM_CRC32_C | hash::CHECKSUM_FULL_OBJECT | hash::CHECKSUM_MULTIPART, 3);
    let (metadata, multipart) = get_crc_meta(config(), &full, 0, None).await;
    assert!(multipart);
    assert_eq!(metadata.get(xhttp::AMZ_CHECKSUM_TYPE).map(String::as_str), Some(xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT), "without the type the target creates a composite upload and refuses the checksum of the object");
    assert_eq!(metadata.get(xhttp::AMZ_CHECKSUM_ALGO).map(String::as_str), Some("CRC32C"));
    assert!(metadata.contains_key(&hash::CHECKSUM_CRC32_C.key()));

    let composite = stored(hash::CHECKSUM_CRC32_C, hash::CHECKSUM_CRC32_C | hash::CHECKSUM_MULTIPART, 3);
    let (metadata, multipart) = get_crc_meta(config(), &composite, 0, None).await;
    assert!(multipart);
    assert!(!metadata.contains_key(xhttp::AMZ_CHECKSUM_TYPE), "{metadata:?}");
    assert_eq!(metadata.get(xhttp::AMZ_CHECKSUM_ALGO).map(String::as_str), Some("CRC32C"));
    assert!(metadata[&hash::CHECKSUM_CRC32_C.key()].ends_with("-3"), "the value tells the number of parts: {metadata:?}");

    let sha = stored(hash::CHECKSUM_SHA256, hash::CHECKSUM_SHA256 | hash::CHECKSUM_MULTIPART, 2);
    let (metadata, multipart) = get_crc_meta(config(), &sha, 0, None).await;
    assert!(multipart && !metadata.contains_key(xhttp::AMZ_CHECKSUM_TYPE), "only the algorithms that merge have a whole object checksum: {metadata:?}");
    assert_eq!(metadata.get(xhttp::AMZ_CHECKSUM_ALGO).map(String::as_str), Some("SHA256"));
}

fn failed_objects() -> MRFReplicateEntries {
    let mut entries = MRFReplicateEntries { version: MRF_META_VERSION, ..Default::default() };
    for (version, bucket, object, retries) in [("v-1", "one", "a", 0), ("v-2", "two", "b", 1), ("v-3", "one", "c", 2)] {
        entries.entries.insert(version.to_string(), MRFReplicateEntry { retry_count: retries, ..entry(bucket, object) });
    }
    entries
}

async fn reports_of(bucket: &str) -> Vec<(String, String, String, i32)> {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    send_mrf_reports(failed_objects(), (bucket.to_string(), "node-1".to_string()), sender, Ctx::background()).await;
    let mut rows = Vec::new();
    while let Some(report) = receiver.recv().await {
        assert_eq!(report.node_name, "node-1");
        rows.push((report.bucket, report.object, report.version_id, report.retry_count));
    }
    rows.sort();
    rows
}

#[tokio::test]
async fn the_failed_objects_of_a_bucket_are_reported_with_their_versions_and_retries() {
    assert_eq!(reports_of("one").await, vec![("one".to_string(), "a".to_string(), "v-1".to_string(), 0), ("one".to_string(), "c".to_string(), "v-3".to_string(), 2)]);
    assert_eq!(reports_of("").await.len(), 3, "no bucket asked for means every bucket");
    assert!(reports_of("nobody").await.is_empty());
}

#[tokio::test]
async fn the_report_of_failed_objects_stops_when_the_request_is_canceled_while_the_reader_is_slow() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    sender.send(admin_types::ReplicationMRF::default()).await.unwrap();
    let ctx = Ctx::background();
    let canceler = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        canceler.cancel();
    });
    let finished = tokio::time::timeout(Duration::from_secs(10), send_mrf_reports(failed_objects(), (String::new(), "node-1".to_string()), sender, ctx)).await;
    assert!(finished.is_ok(), "the sender does not wait for a reader that is gone");
    assert_eq!(receiver.recv().await.map(|report| report.object), Some(String::new()), "only what was in the queue before");
    assert!(receiver.recv().await.is_none());
}

#[tokio::test]
async fn an_item_is_sent_unless_the_context_is_canceled_first() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    assert!(send_unless_canceled(&sender, 1, &Ctx::background()).await);
    assert_eq!(receiver.recv().await, Some(1));

    sender.send(2).await.unwrap();
    let ctx = Ctx::background();
    ctx.cancel();
    assert!(!send_unless_canceled(&sender, 3, &ctx).await, "the queue is full and the context is canceled");
    assert_eq!(receiver.recv().await, Some(2));
}

/// A stream of the file of the failed objects that breaks at the first read.
struct BrokenStream;

impl tokio::io::AsyncRead for BrokenStream {
    fn poll_read(self: std::pin::Pin<&mut Self>, _context: &mut std::task::Context<'_>, _buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("the drive broke")))
    }
}

#[tokio::test]
async fn a_file_of_failed_objects_that_cannot_be_read_is_not_an_empty_list() {
    let error = ReplicationPool::read_mrf(Box::new(BrokenStream)).await.unwrap_err();
    assert!(error.to_string().contains("the drive broke"), "{error:#}");
}
