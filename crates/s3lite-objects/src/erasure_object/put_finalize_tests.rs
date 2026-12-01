//! What the staged object is stamped with before the commit: the checksum that is stored,
//! the ETag a replicated write keeps or drops, and the locked version a write may not replace.
use crate::erasure_object::put_object::PutObject;
use crate::erasure_object::staged_object::StagedObject;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::hash;
use crate::object_version_revision_tests::object_info;
use crate::prelude::HashMap;
use crate::restore_generation_tests::{erasure_set, missing_version};
use crate::*;
use s3lite_service_core::cmd::BucketObjectLockQueries;
use std::io::Read;
use std::sync::Arc;

// A put of "report.csv" into the set of the test, before any of its steps ran.
fn put_on<'set>(set: &'set ErasureObjects, options: ObjectOptions) -> PutObject<'set> {
    PutObject { erasure_objects: set, bucket: "reports", object: "report.csv", options, precondition_lock: None, temp_object: None }
}

// The four drive set of a bucket that holds nothing yet.
fn empty_set() -> ErasureObjects {
    erasure_set((0..4).map(|_| missing_version()).collect())
}

// A staged object of a two plus two set with nothing written into it yet.
fn staged() -> StagedObject {
    StagedObject {
        user_defined: HashMap::new(),
        file_info: object_info(),
        parts_metadata: Vec::new(),
        online_disks: Vec::new(),
        inline_buffers: Vec::new(),
        write_quorum: 2,
        temp_object: "staged-object".to_string(),
        size: 4,
    }
}

// The logical stream of a body, read to its end so that its readers hold their final values.
fn drained_reader(bytes: &[u8], server_side: hash::ChecksumType) -> Arc<hash::Reader> {
    let ctx = Ctx::background();
    let reader = Arc::new(
        hash::new_reader(
            &ctx,
            Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(bytes.to_vec())))),
            hash::Options { size: -1, actual_size: -1, ..Default::default() },
        )
        .unwrap(),
    );
    reader.add_server_side_checksum_hasher(server_side);
    let mut body = Vec::new();
    hash::ArcReaderIo(reader.clone()).read_to_end(&mut body).unwrap();
    reader
}

// The object lock configuration of a bucket, as the overwrite checks of a write read it.
struct LockConfigured {
    lock_enabled: bool,
}

s3lite_service_core::impl_hub_any!(LockConfigured);

#[async_trait::async_trait]
impl BucketObjectLockQueries for LockConfigured {
    async fn get_value(&self, _: &str) -> anyhow::Result<objectlock::Retention> {
        Ok(objectlock::Retention { lock_enabled: self.lock_enabled, ..Default::default() })
    }
}

// A set whose bucket has Object Lock turned on.
fn locked_set() -> ErasureObjects {
    let set = empty_set();
    set.deps.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(LockConfigured { lock_enabled: true })));
    set
}

#[test]
fn a_trailing_checksum_the_stream_never_delivered_keeps_the_announced_value() {
    let set = empty_set();
    let announced = hash::Checksum {
        type_: hash::CHECKSUM_CRC32 | hash::CHECKSUM_TRAILING,
        encoded: "the-announced-value".to_string(),
        raw: vec![1, 2, 3, 4],
        want_parts: 0,
    };
    let put = put_on(&set, ObjectOptions { want_checksum: Some(announced.clone()), ..Default::default() });
    let reader = PutObjReader { reader: None, raw_reader: None, checksum_reader: Some(drained_reader(b"quantity,price\n", hash::CHECKSUM_NONE)), seal_md5_fn: None };

    let stored = put.object_checksum(&reader, None).unwrap().unwrap();

    let mut expected = announced;
    assert_eq!(stored, expected.append_to(Vec::new(), None), "with no trailer to read back, the checksum the request announced is what gets stored");
}

#[test]
fn a_server_side_checksum_of_another_algorithm_refuses_the_write() {
    let set = empty_set();
    let put = put_on(&set, ObjectOptions { want_server_side_checksum_type: hash::CHECKSUM_CRC32_C, ..Default::default() });
    let reader = PutObjReader { reader: None, raw_reader: None, checksum_reader: Some(drained_reader(b"quantity,price\n", hash::CHECKSUM_SHA256)), seal_md5_fn: None };

    let error = put.server_side_checksum(&reader).err().unwrap();

    let message = error.to_string();
    assert!(message.contains("mismatched"), "the stream computed another algorithm than the write asked for: {message}");
    assert!(message.contains("CRC32C"), "the refusal names the algorithm the write wanted: {message}");
}

#[test]
fn a_replicated_sse_s3_write_drops_the_etag_the_source_announced() {
    let set = empty_set();
    let reader = PutObjReader { reader: None, raw_reader: Some(drained_reader(b"quantity,price\n", hash::CHECKSUM_NONE)), checksum_reader: None, seal_md5_fn: None };
    let options = ObjectOptions { preserve_e_tag: "the-incoming-etag".to_string(), replication_request: true, ..Default::default() };

    let mut local = staged();
    put_on(&set, ObjectOptions::default()).finalize_user_defined(&mut local, &reader, false);
    let local_etag = local.user_defined.get("etag").cloned().unwrap();

    let mut encrypted = staged();
    put_on(&set, options.clone()).finalize_user_defined(&mut encrypted, &reader, true);
    let etag = encrypted.user_defined.get("etag").cloned().unwrap();
    assert_ne!(etag, "the-incoming-etag", "an SSE-S3 replica does not carry the etag the source announced");
    assert_eq!(etag, local_etag, "it is stamped with the etag of the bytes this node stored, exactly as a local write of the same body");

    let mut unencrypted = staged();
    put_on(&set, options).finalize_user_defined(&mut unencrypted, &reader, false);
    assert_eq!(unencrypted.user_defined.get("etag").map(String::as_str), Some("the-incoming-etag"), "without SSE-S3 the replicated etag is kept as it arrived");
}

#[tokio::test]
async fn an_in_place_write_never_replaces_a_version_the_lock_protects() {
    let set = locked_set();
    let stored: GetObjectInfoFn = Arc::new(|_, _, _, _| {
        Box::pin(async {
            Ok(ObjectInfo { user_defined: HashMap::from([(legal_hold_key(), "ON".to_string())]), ..Default::default() })
        })
    });
    let put = put_on(&set, ObjectOptions { replica_object_info: Some(stored), ..Default::default() });

    for version_id in ["", NULL_VERSION_ID] {
        let error = put.check_overwrite_allowed(version_id).await.err().unwrap();
        let locked = error.downcast_ref::<ObjectLocked>().unwrap();
        assert_eq!((locked.bucket.as_str(), locked.version_id.as_str()), ("reports", NULL_VERSION_ID), "the null version of the bucket is the one that is protected: {error:#}");
    }
}

#[tokio::test]
async fn a_replica_that_reconciles_the_lock_is_not_asked_about_the_null_version() {
    let set = locked_set();
    let stored: GetObjectInfoFn = Arc::new(|_, _, _, _| {
        Box::pin(async {
            Ok(ObjectInfo { user_defined: HashMap::from([(legal_hold_key(), "ON".to_string())]), ..Default::default() })
        })
    });
    let put = put_on(&set, ObjectOptions { replica_lock_reconcile: true, replica_object_info: Some(stored), ..Default::default() });

    put.check_overwrite_allowed(NULL_VERSION_ID).await.unwrap();
}
