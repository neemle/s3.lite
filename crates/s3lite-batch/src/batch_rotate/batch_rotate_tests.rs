use super::*;
use crate::is_batch_job_unavailable;

#[test]
fn a_time_is_unset_at_the_epoch_and_in_the_year_one_and_set_otherwise() {
    assert!(is_unset(&Timestamp::from_unix(0, 0).unwrap()));
    assert!(is_unset(&Timestamp::from_unix(-62_135_596_800, 0).unwrap()), "the year one is the zero time of the reference");
    assert!(!is_unset(&Timestamp::now()));
}

#[test]
fn an_object_that_is_being_moved_is_an_outage_of_the_job_and_any_other_error_stays_as_it_is() {
    let moving: Error = ERR_BATCH_ROTATE_MOVING.clone().into();
    assert!(is_batch_job_unavailable(&moving_as_unavailable(moving)));
    assert!(!is_batch_job_unavailable(&moving_as_unavailable(anyhow::anyhow!("a drive failed"))));
}

#[tokio::test]
async fn without_a_pool_layer_a_version_is_the_one_that_was_read() {
    let ctx = Ctx::background();
    let version = ObjectInfo { name: "key".into(), ..Default::default() };
    assert_eq!(batch_authoritative_version(None, &ctx, "bucket", "key", version.clone()).await.unwrap().name, "key");
    assert_eq!(batch_authoritative_read(None, &ctx, ObjRef { bucket: "bucket", object: "key" }, version).await.unwrap().name, "key");
}

#[test]
fn a_reader_tagged_by_another_is_tagged_with_the_etag_of_that_one() {
    use crate::batch_rotate::batch_rotate_tagged::BatchRotateTagged;
    use crate::internal::hash::{self, AnyReader};
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec()))));
    let tag = std::sync::Arc::new(hash::new_reader(&Ctx::background(), source, hash::Options { size: 3, actual_size: 3, ..Default::default() }).unwrap());
    let tagged = BatchRotateTagged { inner: Box::new(std::io::Cursor::new(b"other bytes".to_vec())), tag: tag.clone() };
    assert!(tagged.is_tagger());
    assert_eq!(tagged.tagger_e_tag().map(|etag| etag.to_string()), Some(tag.e_tag().to_string()));
}

use crate::batch_objects_tests::BatchObjects;

// The pool layer of a bucket whose version has copies in more than one pool.
struct Pools {
    logical: String,
    read: Option<(ObjectInfo, i64)>,
    moving: bool,
    read_error: bool,
}

#[async_trait::async_trait]
impl BatchRotatePools for Pools {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        Ok(ObjectInfo { name: self.logical.clone(), ..Default::default() })
    }

    async fn batch_authoritative_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        Ok(ObjectInfo { name: self.logical.clone(), ..Default::default() })
    }

    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        if self.read_error {
            return Err(anyhow::anyhow!("the meta volume of the pool is down"));
        }
        Ok(self.read.clone())
    }

    async fn open_pool_source(&self, _: usize, _: &str, _: &str, _: ObjectOptions) -> Result<crate::GetObjectReader> {
        Err(anyhow::anyhow!("the pools were not asked to open a copy"))
    }

    fn pool_is_moving(&self, _: usize) -> bool { self.moving }

    async fn copy_in_pool(&self, _: usize, _: &str, _: &str, _: ObjectInfo, _: ObjectOptions, _: ObjectOptions) -> Result<()> {
        Err(anyhow::anyhow!("the pools were not asked to rewrite a copy"))
    }
}

#[tokio::test]
async fn with_a_pool_layer_the_merged_version_and_the_pool_of_the_copy_come_from_the_pools() {
    let ctx = Ctx::background();
    let pools = Pools { logical: "as-all-copies".to_string(), read: Some((ObjectInfo { name: "key".into(), version_id: "v7".into(), ..Default::default() }, 2)), moving: false, read_error: false };
    let version = ObjectInfo { name: "key".into(), ..Default::default() };

    let logical = batch_authoritative_version(Some(&pools), &ctx, "bucket", "key", version.clone()).await.expect("the pool layer merges the version");
    assert_eq!(logical.name, "as-all-copies", "the version as all its copies describe it is answered by the pool layer");
    let read = batch_authoritative_read(Some(&pools), &ctx, ObjRef { bucket: "bucket", object: "key" }, version).await.expect("the pool layer merges an opened version too");
    assert_eq!(read.name, "as-all-copies", "a version opened for reading is merged the same way");

    let api = BatchObjects::default();
    let (info, pool) = batch_rotate_read(Some(&pools), &ctx, &api, "bucket", "key", ObjectOptions::default()).await.expect("the rotation reads the copy the pools name");
    assert_eq!((info.version_id.as_str(), pool), ("v7", 2), "the rotation rewrites the copy of one named pool, not whatever the routing of the key returns");
    assert!(api.infos_read.lock().unwrap().is_empty(), "the pools answer the read, so the object layer is not asked for it: {:?}", api.infos_read.lock().unwrap());
}

#[tokio::test]
async fn a_version_of_a_pool_that_is_being_moved_is_left_to_a_later_run() {
    let ctx = Ctx::background();
    let pools = Pools { logical: "as-all-copies".to_string(), read: Some((ObjectInfo { name: "key".into(), ..Default::default() }, 1)), moving: true, read_error: false };
    let api = BatchObjects::default();

    let error = batch_rotate_read(Some(&pools), &ctx, &api, "bucket", "key", ObjectOptions::default()).await.err().expect("a copy under a moving pool is not rewritten");
    assert!(s3lite_errkit::has(&error, &ERR_BATCH_ROTATE_MOVING), "the read says the version is being moved: {error}");
    assert!(api.infos_read.lock().unwrap().is_empty(), "the pool layer answers before the object layer is asked: {:?}", api.infos_read.lock().unwrap());
    assert!(is_batch_job_unavailable(&moving_as_unavailable(error)), "a moving version is an outage of the job for now, not a failure of the version");
}

#[test]
fn the_tags_and_the_expiry_of_a_version_survive_the_rewrite_of_its_metadata() {
    let mut object = ObjectInfo { name: "key".into(), user_tags: "pick=1".into(), expires: Timestamp::from_secs_nanos(1_893_456_000, 0), ..Default::default() };
    let expiry = object.expires_str();

    keep_tags_and_expiry(&mut object);

    assert_eq!(object.user_defined.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str), Some("pick=1"), "a rewrite that replaces the stored metadata keeps the tags of the version");
    assert_eq!(object.user_defined.get("expires").map(String::as_str), Some(expiry.as_str()), "and the date the version expires");
}

#[test]
fn a_version_without_tags_or_an_expiry_gains_neither() {
    let mut object = ObjectInfo { name: "key".into(), ..Default::default() };

    keep_tags_and_expiry(&mut object);

    assert!(object.user_defined.is_empty(), "nothing is invented for a version that carries neither: {:?}", object.user_defined);
}

#[test]
fn a_kms_context_that_is_not_text_is_refused() {
    let encoded = base64::engine::general_purpose::STANDARD.encode([0xff_u8, 0xfe, 0x00, 0x41]);

    let error = batch_key_rotate_context(&encoded).err().expect("bytes that are no text cannot be the associated data of a key");
    assert!(error.to_string().contains("KMS context must be valid UTF-8"), "the error says what is wrong with the stored context: {error}");
}

#[test]
fn a_reader_tagged_by_another_reads_the_bytes_of_the_reader_it_wraps() {
    use crate::batch_rotate::batch_rotate_tagged::BatchRotateTagged;
    use crate::internal::hash;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec()))));
    let tag = std::sync::Arc::new(hash::new_reader(&Ctx::background(), source, hash::Options { size: 3, actual_size: 3, ..Default::default() }).unwrap());
    let mut tagged = BatchRotateTagged { inner: Box::new(std::io::Cursor::new(b"cipher text".to_vec())), tag };
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut tagged, &mut read).expect("the wrapped reader answers");

    assert_eq!(read, b"cipher text", "the tag is metadata only: what a caller reads are the bytes of the reader inside");
}

#[test]
fn two_wrappers_of_one_hash_reader_walk_the_same_stream() {
    use crate::batch_rotate::batch_rotate_shared_hash::BatchRotateSharedHash;
    use crate::internal::hash;
    let shared = std::sync::Arc::new(hash::new_reader(&Ctx::background(), Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(b"shared bytes".to_vec())))), hash::Options { size: 12, actual_size: 12, ..Default::default() }).unwrap());
    let mut first = BatchRotateSharedHash(shared.clone());
    let mut second = BatchRotateSharedHash(shared);
    let mut head = [0u8; 6];
    let mut tail = [0u8; 6];
    std::io::Read::read_exact(&mut first, &mut head).expect("the first reader reads");
    std::io::Read::read_exact(&mut second, &mut tail).expect("the second reader reads");

    assert_eq!(&head, b"shared", "the first reader takes the bytes at the front of the stream");
    assert_eq!(&tail, b" bytes", "the second reader continues the same stream instead of restarting it");
}

#[test]
fn an_async_object_reader_is_read_and_closed_through_the_sync_adapter() {
    use crate::batch_rotate::batch_rotate_src_reader::BatchRotateSrcReader;
    use std::sync::atomic::{AtomicBool, Ordering};
    let closed = std::sync::Arc::new(AtomicBool::new(false));
    let flag = closed.clone();
    let source = crate::GetObjectReader {
        reader: Box::new(std::io::Cursor::new(b"payload".to_vec())),
        obj_info: Default::default(),
        clean_up_fns: vec![Box::new(move || flag.store(true, Ordering::SeqCst))],
        once: std::sync::Once::new(),
    };
    let mut adapter = BatchRotateSrcReader(source);
    let mut read = String::new();
    std::io::Read::read_to_string(&mut adapter, &mut read).expect("the adapter drives the async reader");

    assert_eq!(read, "payload", "a sync caller of the hash reader gets the bytes of the object reader");
    drop(adapter);
    assert!(closed.load(Ordering::SeqCst), "the object reader is closed when the adapter that owns it is dropped");
}

#[tokio::test]
async fn a_pool_layer_that_names_no_pool_reads_the_copy_the_object_layer_returns() {
    let ctx = Ctx::background();
    let pools = Pools { logical: "as-all-copies".to_string(), read: None, moving: false, read_error: false };
    let api = BatchObjects::default();
    api.versions.lock().unwrap().insert("key".to_string(), ObjectInfo { name: "key".into(), version_id: "v-3".into(), ..Default::default() });

    let (info, pool) = batch_rotate_read(Some(&pools), &ctx, &api, "bucket", "key", ObjectOptions::default()).await.expect("a pool layer with one copy per key answers nothing, and the object layer answers");
    assert_eq!((info.version_id.as_str(), pool), ("v-3", -1), "with one copy per key the rotation rewrites whatever the object layer returns, wherever the key is routed");
    assert_eq!(*api.infos_read.lock().unwrap(), vec!["key?".to_string()], "the version is read through the object layer");
}

#[test]
fn a_kms_context_that_is_empty_or_null_needs_nothing_and_one_that_is_not_a_map_is_refused() {
    assert!(batch_key_rotate_context("").expect("no context at all is the empty context").0.is_empty(), "an absent context is not an error");

    let null = base64::engine::general_purpose::STANDARD.encode(b"null");
    assert!(batch_key_rotate_context(&null).expect("a null map is the empty context").0.is_empty(), "a context persisted as null reads back empty, not missing");

    let not_base64 = batch_key_rotate_context("not base64 !!").err().expect("bytes that are no base64 cannot be a stored context");
    assert!(!not_base64.to_string().is_empty(), "the decode error says what is wrong: {not_base64}");

    let not_a_map = base64::engine::general_purpose::STANDARD.encode(b"[1,2]");
    let error = batch_key_rotate_context(&not_a_map).err().expect("a stored context is a map of strings");
    assert!(!error.to_string().is_empty(), "the decode error says what is wrong: {error}");
}

#[tokio::test]
async fn a_pool_layer_that_cannot_read_its_copy_leaves_the_version_to_a_later_run() {
    let ctx = Ctx::background();
    let pools = Pools { logical: "as-all-copies".to_string(), read: None, moving: false, read_error: true };
    let api = BatchObjects::default();
    api.versions.lock().unwrap().insert("key".to_string(), ObjectInfo { name: "key".into(), version_id: "v-9".into(), ..Default::default() });

    let error = batch_rotate_read(Some(&pools), &ctx, &api, "bucket", "key", ObjectOptions::default()).await.expect_err("a pool that cannot read its copy does not hand the rotation a merged version instead");
    assert_eq!(error.to_string(), "the meta volume of the pool is down", "the outage of the pool is what the rotation reports: {error}");
    assert!(api.infos_read.lock().unwrap().is_empty(), "the object layer is not asked for a copy the pool layer offered to answer: {:?}", api.infos_read.lock().unwrap());
}
