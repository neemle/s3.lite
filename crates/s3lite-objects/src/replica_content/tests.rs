//! When a replicated version may replace a protected stored one: only when it changes neither the protection (retention,
//! customer-key encryption and its framing) nor a single byte of the data. The content of both is read and compared, never the
//! ETag or the checksum a sender asserts.
use super::*;
use anyhow::{Result, anyhow};
use crate::replica_content::{lookup_options, verify_locked_replica};
use s3lite_ports::cmd::engine_vocab::ReplicaContentOpenFn;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{legal_hold_key, mode_key, retain_until_key, stored_object_lock_state};
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use s3lite_types::prelude::Error;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::crypto;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::readers::GetObjectReader;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A reader of an object over `reader`, whose clean-up adds to `closed`.
fn counted(reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, closed: Arc<AtomicUsize>) -> GetObjectReader {
    let clean_up: Box<dyn FnOnce() + Send> = Box::new(move || {
        closed.fetch_add(1, Ordering::SeqCst);
    });
    GetObjectReader { reader, obj_info: ObjectInfo::default(), clean_up_fns: vec![clean_up], once: std::sync::Once::new() }
}

/// A content source: how often it was opened and how often a reader it gave was closed.
#[derive(Clone, Default)]
struct Counters {
    opened: Arc<AtomicUsize>,
    closed: Arc<AtomicUsize>,
}

impl Counters {
    fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    fn closed(&self) -> usize {
        self.closed.load(Ordering::SeqCst)
    }

    /// An opener of a reader over the bytes.
    fn serving(&self, bytes: Vec<u8>) -> ReplicaContentOpenFn {
        let counters = self.clone();
        Arc::new(move || {
            counters.opened.fetch_add(1, Ordering::SeqCst);
            let reader = counted(Box::new(std::io::Cursor::new(bytes.clone())), counters.closed.clone());
            Box::pin(async move { Ok(reader) })
        })
    }

    /// An opener that fails.
    fn failing(&self, message: &'static str) -> ReplicaContentOpenFn {
        let counters = self.clone();
        Arc::new(move || {
            counters.opened.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Err(anyhow!(message)) })
        })
    }
}

const FAR_FUTURE: &str = "2999-01-01T00:00:00Z";

fn metadata(entries: &[(String, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.clone(), value.to_string())).collect()
}

/// A stored version protected by a legal hold.
fn held() -> ObjectInfo {
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), version_id: "version-1".to_string(), user_defined: metadata(&[(legal_hold_key(), "ON")]), ..Default::default() }
}

/// A stored version under a COMPLIANCE retention until the given time.
fn compliant(until: &str) -> ObjectInfo {
    let mut stored = held();
    stored.user_defined = metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), until)]);
    stored
}

fn with_user_defined(mut object: ObjectInfo, entries: &[(&str, &str)]) -> ObjectInfo {
    for (key, value) in entries {
        object.user_defined.insert(key.to_string(), value.to_string());
    }
    object
}

fn is_locked(error: &Error) -> bool {
    error.downcast_ref::<ObjectLocked>().is_some()
}

async fn verify(incoming: &ObjectInfo, stored: &ObjectInfo, incoming_bytes: &[u8], stored_bytes: &[u8]) -> (Result<()>, Counters, Counters) {
    let (incoming_counters, stored_counters) = (Counters::default(), Counters::default());
    let outcome = verify_locked_replica(&Ctx::background(), incoming, stored, incoming_counters.serving(incoming_bytes.to_vec()), stored_counters.serving(stored_bytes.to_vec())).await;
    (outcome, incoming_counters, stored_counters)
}

#[tokio::test]
async fn a_version_nothing_protects_is_replaced_without_reading_either_content() {
    let stored = ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), ..Default::default() };
    let (outcome, incoming, stored_reads) = verify(&ObjectInfo::default(), &stored, b"new", b"old").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
}

#[tokio::test]
async fn a_delete_marker_protects_nothing() {
    let mut marker = held();
    marker.delete_marker = true;
    let (outcome, incoming, stored_reads) = verify(&ObjectInfo::default(), &marker, b"new", b"old").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
}

#[tokio::test]
async fn a_protected_version_is_retransmitted_with_the_same_data_and_both_readers_are_closed() {
    let (outcome, incoming, stored_reads) = verify(&ObjectInfo::default(), &held(), b"same data", b"same data").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), incoming.closed()), (1, 1));
    assert_eq!((stored_reads.opened(), stored_reads.closed()), (1, 1));
    // Empty data is data too.
    verify(&ObjectInfo::default(), &held(), b"", b"").await.0.unwrap();
}

#[tokio::test]
async fn a_replica_with_other_data_is_refused_in_the_name_of_the_stored_version() {
    // The same length with one byte changed, a different length, and a prefix of the data.
    for replacement in [&b"same datA"[..], b"same data and more", b"same", b""] {
        let (outcome, incoming, stored_reads) = verify(&ObjectInfo { name: "other".to_string(), ..Default::default() }, &held(), replacement, b"same data").await;
        let error = outcome.unwrap_err();
        assert!(is_locked(&error), "{error:?}");
        assert_eq!(error.to_string(), "Object is WORM protected and cannot be overwritten: bucket/object(version-1)");
        assert_eq!((incoming.closed(), stored_reads.closed()), (1, 1), "the readers are closed after the comparison");
    }
}

#[tokio::test]
async fn data_longer_than_one_read_is_compared_to_its_last_byte() {
    let data: Vec<u8> = (0..(3 * 64 * 1024 + 17)).map(|index| (index % 251) as u8).collect();
    verify(&ObjectInfo::default(), &held(), &data, &data).await.0.unwrap();
    let mut changed = data.clone();
    *changed.last_mut().unwrap() ^= 1;
    let error = verify(&ObjectInfo::default(), &held(), &changed, &data).await.0.unwrap_err();
    assert!(is_locked(&error));
}

#[tokio::test]
async fn a_content_that_cannot_be_opened_or_read_is_an_error_and_not_a_pass() {
    let ctx = Ctx::background();
    let counters = Counters::default();
    let error = verify_locked_replica(&ctx, &ObjectInfo::default(), &held(), counters.failing("incoming is gone"), counters.serving(b"x".to_vec())).await.unwrap_err();
    assert_eq!(error.to_string(), "incoming is gone");
    assert_eq!(counters.opened(), 1, "the stored content is not read after the incoming one failed");
    let counters = Counters::default();
    let error = verify_locked_replica(&ctx, &ObjectInfo::default(), &held(), counters.serving(b"x".to_vec()), counters.failing("stored is gone")).await.unwrap_err();
    assert_eq!(error.to_string(), "stored is gone");
    assert_eq!(counters.closed(), 1, "the reader of the incoming content was closed");
}

#[tokio::test]
async fn a_reader_that_fails_midway_is_an_error_and_is_still_closed() {
    struct Broken;
    impl tokio::io::AsyncRead for Broken {
        fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::Error::other("the drive went away")))
        }
    }
    let closed = Arc::new(AtomicUsize::new(0));
    let flag = closed.clone();
    let open_broken: ReplicaContentOpenFn = Arc::new(move || {
        let reader = counted(Box::new(Broken), flag.clone());
        Box::pin(async move { Ok(reader) })
    });
    let error = verify_locked_replica(&Ctx::background(), &ObjectInfo::default(), &held(), open_broken, Counters::default().serving(Vec::new())).await.unwrap_err();
    assert!(error.to_string().contains("the drive went away"), "{error:?}");
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_replica_that_drops_an_unexpired_compliance_retention_is_refused_before_any_read() {
    let stored = compliant(FAR_FUTURE);
    let weakened = [
        // No retention at all, governance instead of compliance, an earlier date, a date that is not one.
        ObjectInfo::default(),
        ObjectInfo { user_defined: metadata(&[(mode_key(), "GOVERNANCE"), (retain_until_key(), FAR_FUTURE)]), ..Default::default() },
        ObjectInfo { user_defined: metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), "2998-01-01T00:00:00Z")]), ..Default::default() },
        ObjectInfo { user_defined: metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), "not a date")]), ..Default::default() },
    ];
    for incoming in &weakened {
        let (outcome, incoming_reads, stored_reads) = verify(incoming, &stored, b"data", b"data").await;
        assert!(is_locked(&outcome.unwrap_err()));
        assert_eq!((incoming_reads.opened(), stored_reads.opened()), (0, 0), "refused on the metadata alone");
    }
}

#[tokio::test]
async fn a_replica_that_keeps_or_extends_the_compliance_retention_is_compared_by_its_data() {
    let stored = compliant(FAR_FUTURE);
    for until in [FAR_FUTURE, "2999-06-01T00:00:00Z"] {
        let incoming = ObjectInfo { user_defined: metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), until)]), ..Default::default() };
        verify(&incoming, &stored, b"data", b"data").await.0.unwrap();
        let error = verify(&incoming, &stored, b"datb", b"data").await.0.unwrap_err();
        assert!(is_locked(&error), "{until}");
    }
}

#[tokio::test]
async fn a_compliance_retention_that_cannot_be_read_is_never_weakened() {
    // Held, so that the version is protected, with a compliance mode whose date is garbage.
    let stored = with_user_defined(held(), &[(&mode_key(), "COMPLIANCE"), (&retain_until_key(), "garbage")]);
    let (outcome, incoming, stored_reads) = verify(&stored, &stored, b"data", b"data").await;
    assert!(is_locked(&outcome.unwrap_err()));
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
}

fn ssec_object(actual_size: i64) -> ObjectInfo {
    ObjectInfo {
        bucket: "bucket".to_string(),
        name: "object".to_string(),
        size: actual_size + 32,
        actual_size: Some(actual_size),
        user_defined: metadata(&[
            (legal_hold_key(), "ON"),
            (crypto::META_IV.to_string(), "iv"),
            (crypto::META_ALGORITHM.to_string(), "algorithm"),
            (crypto::META_SEALED_KEY_SSEC.to_string(), "sealed key"),
        ]),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_replica_that_adds_or_removes_customer_key_encryption_is_refused() {
    let (outcome, incoming, stored_reads) = verify(&ssec_object(10), &held(), b"data", b"data").await;
    assert!(is_locked(&outcome.unwrap_err()));
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
    let (outcome, _, _) = verify(&ObjectInfo::default(), &ssec_object(10), b"data", b"data").await;
    assert!(is_locked(&outcome.unwrap_err()));
}

#[tokio::test]
async fn the_same_ciphertext_under_the_same_seal_is_the_same_object() {
    let (outcome, incoming, stored_reads) = verify(&ssec_object(10), &ssec_object(10), b"ciphertext", b"ciphertext").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), stored_reads.opened()), (1, 1));
    let error = verify(&ssec_object(10), &ssec_object(10), b"ciphertexT", b"ciphertext").await.0.unwrap_err();
    assert!(is_locked(&error));
}

#[tokio::test]
async fn the_same_ciphertext_with_another_seal_or_size_is_not_the_same_object() {
    let stored = ssec_object(10);
    let tampered = [
        ssec_object(11),
        with_user_defined(ssec_object(10), &[(crypto::META_IV, "another iv")]),
        with_user_defined(ssec_object(10), &[(crypto::META_ALGORITHM, "another algorithm")]),
        with_user_defined(ssec_object(10), &[(crypto::META_SEALED_KEY_SSEC, "another key")]),
        with_user_defined(ssec_object(10), &[(&format!("{RESERVED_METADATA_PREFIX}compression"), "scheme")]),
    ];
    for incoming in &tampered {
        let (outcome, incoming_reads, stored_reads) = verify(incoming, &stored, b"ciphertext", b"ciphertext").await;
        assert!(is_locked(&outcome.unwrap_err()));
        assert_eq!((incoming_reads.opened(), stored_reads.opened()), (0, 0), "refused on the metadata alone");
    }
}

#[tokio::test]
async fn an_object_whose_actual_size_cannot_be_told_is_not_the_same_object() {
    let unreadable = |object: ObjectInfo| ObjectInfo { actual_size: None, ..with_user_defined(object, &[(&format!("{RESERVED_METADATA_PREFIX}actual-size"), "not a number")]) };
    // Either side.
    assert!(is_locked(&verify(&unreadable(ssec_object(10)), &ssec_object(10), b"c", b"c").await.0.unwrap_err()));
    assert!(is_locked(&verify(&ssec_object(10), &unreadable(ssec_object(10)), b"c", b"c").await.0.unwrap_err()));
}

/// A customer-key multipart object whose parts hold the given numbers of plain bytes each (sealed in packages of the stream
/// cipher, 32 bytes more each).
fn multipart(plain_sizes: &[i64], e_tag: &str) -> ObjectInfo {
    let mut object = with_user_defined(ssec_object(plain_sizes.iter().sum()), &[(crypto::META_MULTIPART, "")]);
    object.e_tag = e_tag.to_string();
    object.parts = plain_sizes.iter().enumerate().map(|(index, plain)| ObjectPartInfo { number: index + 1, size: plain + 32, actual_size: *plain, ..Default::default() }).collect();
    object
}

#[tokio::test]
async fn multipart_customer_key_objects_are_the_same_only_with_the_same_parts() {
    let stored = multipart(&[1024, 2048], "abc-2");
    // Only the ETag of the sender differs: the parts are what counts.
    verify(&multipart(&[1024, 2048], "def-2"), &stored, b"c", b"c").await.0.unwrap();
    // Fewer parts, more parts and the same parts in another order, all of the same total size.
    for different in [multipart(&[3072], "abc-1"), multipart(&[1024, 1024, 1024], "abc-3"), multipart(&[2048, 1024], "abc-2")] {
        let (outcome, incoming_reads, _) = verify(&different, &stored, b"c", b"c").await;
        assert!(is_locked(&outcome.unwrap_err()));
        assert_eq!(incoming_reads.opened(), 0);
    }
    // The part numbers count too.
    let mut renumbered = multipart(&[1024, 2048], "abc-2");
    renumbered.parts[1].number = 5;
    assert!(is_locked(&verify(&renumbered, &stored, b"c", b"c").await.0.unwrap_err()));
}

#[tokio::test]
async fn an_object_is_not_the_same_when_it_is_multipart_on_one_side_only() {
    let parts = [1024, 2048];
    // The multipart marker of the encryption on one side only (the sizes agree, so the marker is what differs).
    let mut plain = ssec_object(3072);
    plain.e_tag = "abc-2".to_string();
    assert!(is_locked(&verify(&plain, &multipart(&parts, "abc-2"), b"c", b"c").await.0.unwrap_err()));
    assert!(is_locked(&verify(&multipart(&parts, "abc-2"), &plain, b"c", b"c").await.0.unwrap_err()));
    // The same marker, but one of them looks like a single-part upload by its ETag.
    let single = multipart(&parts, &"0123456789abcdef".repeat(2));
    assert!(is_locked(&verify(&single, &multipart(&parts, "abc-2"), b"c", b"c").await.0.unwrap_err()));
    assert!(is_locked(&verify(&multipart(&parts, "abc-2"), &single, b"c", b"c").await.0.unwrap_err()));
}

#[test]
fn the_lookup_options_address_the_null_version_unless_the_replica_names_one() {
    let options = lookup_options(&ObjectInfo::default());
    assert_eq!(options.version_id, NULL_VERSION_ID);
    assert!(options.no_lock && options.no_audit_log && options.replication_request);
    assert!(!options.versioned && !options.replica_lock_reconcile);
    let options = lookup_options(&ObjectInfo { version_id: "0b1c2d3e-0000-4000-8000-000000000001".to_string(), ..Default::default() });
    assert_eq!(options.version_id, "0b1c2d3e-0000-4000-8000-000000000001");
}

#[test]
fn the_retention_modes_these_tests_rely_on_are_the_ones_the_lock_reads() {
    // The metadata keys the tests write are the ones the stored state of a version is read from.
    let stored = compliant(FAR_FUTURE);
    let state = stored_object_lock_state(&stored.user_defined);
    assert_eq!(state.mode, objectlock::RET_COMPLIANCE.to_string());
    assert_eq!(state.retain_until, FAR_FUTURE);
    assert_eq!(stored_object_lock_state(&held().user_defined).legal_hold, "ON");
}
