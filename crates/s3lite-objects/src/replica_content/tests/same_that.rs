use crate::prelude::*;
use crate::*;
use crate::replica_content::Arc;
use crate::replica_content::HashMap;
use crate::verify_locked_replica;
use crate::internal::crypto;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::readers::GetObjectReader;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::replica_content::tests::counters::Counters;
use crate::replica_content::tests::constants::FAR_FUTURE;

/// A reader of an object over `reader`, whose clean-up adds to `closed`.
pub(super) fn counted(reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>, closed: Arc<AtomicUsize>) -> GetObjectReader {
    let clean_up: Box<dyn FnOnce() + Send> = Box::new(move || {
        closed.fetch_add(1, Ordering::SeqCst);
    });
    GetObjectReader { reader, obj_info: ObjectInfo::default(), clean_up_fns: vec![clean_up], once: std::sync::Once::new() }
}

fn metadata(entries: &[(String, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(key, value)| (key.clone(), value.to_string())).collect()
}

/// A stored version protected by a legal hold.
pub(super) fn held() -> ObjectInfo {
    ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), version_id: "version-1".to_string(), user_defined: metadata(&[(legal_hold_key(), "ON")]), ..Default::default() }
}

/// A stored version under a COMPLIANCE retention until the given time.
pub(super) fn compliant(until: &str) -> ObjectInfo {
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

pub(super) fn is_locked(error: &Error) -> bool {
    error.downcast_ref::<ObjectLocked>().is_some()
}

pub(super) async fn verify(incoming: &ObjectInfo, stored: &ObjectInfo, incoming_bytes: &[u8], stored_bytes: &[u8]) -> (Result<()>, Counters, Counters) {
    let (incoming_counters, stored_counters) = (Counters::default(), Counters::default());
    let outcome = verify_locked_replica(&Ctx::background(), incoming, stored, incoming_counters.serving(incoming_bytes.to_vec()), stored_counters.serving(stored_bytes.to_vec())).await;
    (outcome, incoming_counters, stored_counters)
}

#[test]
fn replica_lookup_uses_null_or_explicit_version_without_taking_another_lock() {
    for (requested, selected) in [
        ("", "null"),
        ("11111111-1111-4111-8111-111111111111", "11111111-1111-4111-8111-111111111111"),
    ] {
        let incoming = ObjectInfo { version_id: requested.to_owned(), ..Default::default() };
        let options = lookup_options(&incoming);
        assert_eq!(options.version_id, selected);
        assert!(options.no_lock && options.no_audit_log && options.replication_request);
        assert!(!options.data_movement);
    }
}

fn replica_set_without_drives() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 3,
        default_parity_count: 1,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| panic!("this fixture does not access drives")),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

fn staged_metadata(incoming: ObjectInfo) -> crate::replica_content::StagedContent {
    crate::replica_content::StagedContent {
        erasure_objects: replica_set_without_drives(),
        bucket: "photos".to_owned(),
        object: encode_dir_object("reports/"),
        stage_bucket: "staging".to_owned(),
        stage_object: "fixed-stage".to_owned(),
        metadata: Vec::new(),
        disks: Vec::new(),
        options: ObjectOptions::default(),
        incoming,
        file_info: FileInfo::default(),
    }
}

#[test]
fn staged_replica_restores_metadata_from_shard_order_to_drive_order() {
    let mut staged = staged_metadata(ObjectInfo::default());
    staged.file_info.erasure.distribution = vec![3, 1, 2];
    staged.metadata = [
        ("first-shard", 13),
        ("second-shard", 21),
        ("third-shard", 34),
    ].into_iter().map(|(name, size)| FileInfo { name: name.into(), size, ..Default::default() }).collect();
    staged.disks = vec![None; 3];

    let (drives, metadata) = staged.drive_order();
    assert_eq!(drives.len(), 3);
    assert!(drives.iter().all(Option::is_none));
    let restored = metadata.iter().map(|info| (info.name.as_str(), info.size, info.erasure.index)).collect::<Vec<_>>();
    assert_eq!(restored, [("third-shard", 34, 3), ("first-shard", 13, 1), ("second-shard", 21, 2)]);
}

#[tokio::test]
async fn staged_replica_checks_declared_size_and_refuses_unreconciled_content() {
    let mut staged = staged_metadata(ObjectInfo {
        version_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        size: 25,
        parts: vec![
            ObjectPartInfo { number: 1, actual_size: 40, ..Default::default() },
            ObjectPartInfo { number: 2, actual_size: 60, ..Default::default() },
        ],
        user_defined: HashMap::from([
            (format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.to_owned()),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), "100".to_owned()),
        ]),
        ..Default::default()
    });
    assert!(staged.incoming.is_compressed());
    staged.check_declared_size().unwrap();
    let error = staged.open().await.err().expect("staged marker alone cannot replace data");
    let locked = error.downcast_ref::<ObjectLocked>().unwrap();
    assert_eq!((locked.bucket.as_str(), locked.object.as_str(), locked.version_id.as_str()),
        ("photos", "reports/", "11111111-1111-4111-8111-111111111111"));

    staged.options.replica_lock_reconcile = true;
    let actual_size = format!("{RESERVED_METADATA_PREFIX}actual-size");
    staged.incoming.user_defined.insert(actual_size.clone(), "99".to_owned());
    let error = staged.open().await.err().expect("the staged parts total 100");
    assert!(is_locked(&error));
    staged.incoming.user_defined.insert(actual_size, "unknown".to_owned());
    assert!(is_locked(&staged.check_declared_size().unwrap_err()));
}

#[tokio::test]
async fn a_staged_replica_compressed_with_a_scheme_this_server_does_not_know_is_never_read() {
    let mut staged = staged_metadata(ObjectInfo {
        version_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        size: 25,
        parts: vec![
            ObjectPartInfo { number: 1, actual_size: 40, ..Default::default() },
            ObjectPartInfo { number: 2, actual_size: 60, ..Default::default() },
        ],
        user_defined: HashMap::from([
            (format!("{RESERVED_METADATA_PREFIX}compression"), "gzip-v9".to_owned()),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), "100".to_owned()),
        ]),
        ..Default::default()
    });
    staged.options.replica_lock_reconcile = true;
    assert!(staged.incoming.is_compressed(), "the peer says the object is compressed");
    staged.check_declared_size().unwrap();

    let error = staged.open().await.err().expect("the stored form of the stage cannot be resolved");
    assert_eq!(
        error.to_string(),
        "unknown compression scheme: gzip-v9",
        "the reader names the scheme it cannot decode instead of reading the stored bytes as plain"
    );
}

#[tokio::test]
async fn local_and_data_movement_stages_do_not_call_the_replica_guard() {
    let set = replica_set_without_drives();
    let guard: ReplicaContentGuardFn = Arc::new(|_, _, _, _, _| panic!("a local stage does not use the replica guard"));
    for replication_request in [false, true] {
        let options = ObjectOptions {
            replica_content_guard: Some(guard.clone()),
            replication_request,
            replica_lock_reconcile: replication_request,
            data_movement: replication_request,
            ..Default::default()
        };
        let staged = StagedReplica {
            bucket: "photos",
            object: "reports/monthly",
            stage_bucket: "staging",
            stage_object: "fixed-stage",
            metadata: &[],
            disks: &[],
            options: &options,
        };
        set.check_replica_content(&staged).await.unwrap();
    }
}

#[tokio::test]
async fn replicated_stage_passes_the_object_identity_and_open_outcome_to_the_guard() {
    let set = replica_set_without_drives();
    let options = ObjectOptions {
        replication_request: true,
        replica_content_guard: Some(Arc::new(|_, bucket, object, incoming, open| {
            Box::pin(async move {
                assert_eq!((bucket.as_str(), object.as_str()), ("photos", "reports/monthly"));
                assert_eq!((incoming.bucket.as_str(), incoming.name.as_str()), ("photos", "reports/monthly"));
                let error = open().await.err().expect("the marker stage has not reconciled protection");
                assert!(is_locked(&error));
                Err(error)
            })
        })),
        ..Default::default()
    };
    let staged = StagedReplica {
        bucket: "photos",
        object: "reports/monthly",
        stage_bucket: "staging",
        stage_object: "fixed-stage",
        metadata: &[],
        disks: &[],
        options: &options,
    };
    let error = set.check_replica_content(&staged).await.unwrap_err();
    let locked = error.downcast_ref::<ObjectLocked>().unwrap();
    assert_eq!((locked.bucket.as_str(), locked.object.as_str()), ("photos", "reports/monthly"));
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

pub(super) fn ssec_object(actual_size: i64) -> ObjectInfo {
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
pub(super) fn multipart(plain_sizes: &[i64], e_tag: &str) -> ObjectInfo {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_staged_copy_sealed_for_a_key_this_site_cannot_unseal_never_opens_its_stage() {
    // A replica of an SSE-S3 object: the stage is readable, but its content is sealed with the site key,
    // and this deployment has no KMS to unseal it. The reader of the stage is therefore never built, and
    // the pipe that was already started for it has to be closed again.
    let mut staged = staged_metadata(ObjectInfo {
        bucket: "bucket".to_owned(),
        name: "object".to_owned(),
        version_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        size: 120,
        parts: vec![ObjectPartInfo { number: 1, size: 120, actual_size: 88, ..Default::default() }],
        user_defined: metadata(&[(crypto::META_SEALED_KEY_S3.to_string(), "sealed-for-the-site-key")]),
        ..Default::default()
    });
    staged.options.replica_lock_reconcile = true;
    staged.file_info = FileInfo {
        size: 120,
        parts: vec![ObjectPartInfo { number: 1, size: 120, ..Default::default() }],
        ..Default::default()
    };

    let error = staged.open().await.err().expect("the stage holds an SSE-S3 object and this site has no KMS to read it");
    assert!(
        s3lite_errkit::has(&error, &s3lite_service_core::cmd::EncryptionError::KMSNotConfigured),
        "the replica is refused where its content is opened, not by a forged reader: {error:#}"
    );
}
