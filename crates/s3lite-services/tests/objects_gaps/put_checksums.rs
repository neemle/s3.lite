//! The checksum and the etag a put stores with the object: the checksum a replication source hands over, the one the client
//! sent (also as a trailer), the one the server computes while it reads the body, and the encryption of the stored checksum.
use crate::drive_set::DriveSet;
use crate::parts::{body_carrying, checksum_of};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::{encrypt, set};
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::support::reader_of;
use base64::Engine;
use s3lite_services::internal::hash;
use std::sync::Arc;

const BUCKET: &str = "bkt";
const BODY: &[u8] = b"the body of the object whose checksum is stored";

fn stored_form(mut checksum: hash::Checksum) -> Vec<u8> {
    checksum.append_to(Vec::new(), None)
}

fn replicated(header: &str) -> ObjectOptions {
    ObjectOptions { user_defined: [(REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), header.to_string())].into_iter().collect(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replicated_object_keeps_the_checksum_of_its_source_and_never_stores_the_header_that_carried_it() {
    let set = DriveSet::start("pc-replicated").await;
    let source = [7u8, 1, 2, 3, 4, 5, 6, 8, 9];
    let header = base64::engine::general_purpose::STANDARD.encode(source);

    let stored = set.set.put_object(BUCKET, "carried", &mut reader_of(BODY), replicated(&header)).await.expect("put");

    assert_eq!(stored.checksum, source, "the checksum of the source is the checksum of the object");
    assert!(!stored.user_defined.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER), "the header that carried it is not stored: {:?}", stored.user_defined);
    let read_back = set.set.get_object_info(BUCKET, "carried", ObjectOptions::default()).await.expect("info");
    assert_eq!(read_back.checksum, source);

    let broken = set.set.put_object(BUCKET, "broken", &mut reader_of(BODY), replicated("not base64 at all!")).await.expect("put");
    assert!(broken.checksum.is_empty(), "a checksum that does not decode is dropped, the object is stored without one");
    assert!(!broken.user_defined.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_checksum_the_client_sent_is_stored_unless_the_object_already_carries_one() {
    let set = DriveSet::start("pc-wanted").await;
    let sent = checksum_of(hash::CHECKSUM_CRC32_C, BODY);

    let stored = set.set.put_object(BUCKET, "sent", &mut body_carrying(BODY, Some(&sent)), ObjectOptions { want_checksum: Some(sent.clone()), ..Default::default() }).await.expect("put");
    assert_eq!(stored.checksum, stored_form(sent.clone()), "the type and the value of the checksum");

    let handed_over = [9u8; 5];
    let header = base64::engine::general_purpose::STANDARD.encode(handed_over);
    let options = ObjectOptions { want_checksum: Some(sent.clone()), ..replicated(&header) };
    let kept = set.set.put_object(BUCKET, "kept", &mut body_carrying(BODY, Some(&sent)), options).await.expect("put");
    assert_eq!(kept.checksum, handed_over, "the checksum of a replication source stands in place of the one the request names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checksum_that_came_as_a_trailer_is_read_from_the_reader_when_the_object_is_stored() {
    let set = DriveSet::start("pc-trailer").await;
    let arrived = checksum_of(hash::CHECKSUM_CRC32_C, BODY);
    // The request announced a trailing checksum: only its type is known when the options are made.
    let announced = hash::Checksum { type_: hash::CHECKSUM_CRC32_C | hash::CHECKSUM_TRAILING, raw: vec![0; 4], ..Default::default() };

    let stored = set.set.put_object(BUCKET, "trailer", &mut body_carrying(BODY, Some(&arrived)), ObjectOptions { want_checksum: Some(announced), ..Default::default() }).await.expect("put");

    assert_eq!(stored.checksum, stored_form(arrived), "the value of the trailer, not the placeholder of the announcement");
}

/// A body whose reader computes the checksum of the type while the object is read.
fn body_with_server_side_checksum(kind: hash::ChecksumType) -> PutObjReader {
    let size = BODY.len() as i64;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(BODY.to_vec()))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
    reader.add_server_side_checksum_hasher(kind);
    new_put_obj_reader(Arc::new(reader))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_side_checksum_is_stored_and_one_that_the_reader_did_not_compute_refuses_the_put() {
    let set = DriveSet::start("pc-server-side").await;
    let wanted = ObjectOptions { want_server_side_checksum_type: hash::CHECKSUM_CRC32_C, ..Default::default() };

    let stored = set.set.put_object(BUCKET, "computed", &mut body_with_server_side_checksum(hash::CHECKSUM_CRC32_C), wanted.clone()).await.expect("put");
    assert_eq!(stored.checksum, stored_form(checksum_of(hash::CHECKSUM_CRC32_C, BODY)), "the checksum the server computed while it read the body");

    for (what, mut body) in [("no hasher on the reader", reader_of(BODY)), ("another type than the one wanted", body_with_server_side_checksum(hash::CHECKSUM_SHA256))] {
        let refused = set.set.put_object(BUCKET, "refused", &mut body, wanted.clone()).await.expect_err(what);
        assert!(format!("{refused:#}").contains("server-side checksum missing, invalid, or mismatched"), "{what}: {refused:#}");
    }
    let absent = set.set.get_object_info(BUCKET, "refused", ObjectOptions::default()).await;
    assert!(absent.is_err(), "a put that is refused stores nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stored_checksum_passes_through_the_encryption_function_of_the_request() {
    let set = DriveSet::start("pc-encrypted").await;
    let sent = checksum_of(hash::CHECKSUM_CRC32_C, BODY);
    let names: Arc<parking_lot::Mutex<Vec<String>>> = Arc::default();
    let recorder = names.clone();
    let encrypt: ObjectMetaEncryptFn = Arc::new(move |name: &str, plain: &[u8]| {
        recorder.lock().push(name.to_string());
        plain.iter().rev().copied().collect()
    });
    let options = ObjectOptions { want_checksum: Some(sent.clone()), encrypt_fn: Some(encrypt), ..Default::default() };

    let stored = set.set.put_object(BUCKET, "sealed", &mut body_carrying(BODY, Some(&sent)), options).await.expect("put");

    let mut expected = stored_form(sent);
    expected.reverse();
    assert_eq!(stored.checksum, expected);
    assert_eq!(*names.lock(), ["object-checksum"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_etag_to_preserve_replaces_the_etag_the_body_gives() {
    let set = DriveSet::start("pc-etag").await;

    let kept = set.set.put_object(BUCKET, "kept", &mut reader_of(BODY), ObjectOptions { preserve_e_tag: "0123456789abcdef0123456789abcdef-3".to_string(), ..Default::default() }).await.expect("put");
    let given = set.set.put_object(BUCKET, "given", &mut reader_of(BODY), ObjectOptions::default()).await.expect("put");

    assert_eq!(kept.e_tag, "0123456789abcdef0123456789abcdef-3");
    assert_ne!(given.e_tag, kept.e_tag);
    assert!(!given.e_tag.is_empty());
}
