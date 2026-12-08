//! The rules the pool layer decides by itself: which delete removes data, what a listing page keeps and where it
//! continues, which errors mean "ask the next pool", and who releases the lock a read took.
use super::delete_marker::{
    deletes_data, exclusive_put_reader, forward_entry, hand_over_read_lock, invalid_upload_id, is_unknown_upload,
    max_keys_plus_one, next_list_marker, pool_readable, rewrite_put_options, split_listing, truncate_to,
};
use super::pool_errs::PoolErrs;
use crate::internal::hash;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn read_body(body: &[u8]) -> GetObjectReader {
    GetObjectReader {
        reader: Box::new(std::io::Cursor::new(body.to_vec())),
        obj_info: ObjectInfo::default(),
        clean_up_fns: Vec::new(),
        once: std::sync::Once::new(),
    }
}

fn released_once(released: &Arc<AtomicBool>) -> Box<dyn FnOnce() + Send> {
    let released = released.clone();
    Box::new(move || released.store(true, Ordering::SeqCst))
}

#[test]
fn a_reader_of_stored_data_releases_the_lock_only_when_the_body_is_done() {
    let released = Arc::new(AtomicBool::new(false));
    let mut read = hand_over_read_lock(Some(released_once(&released)), Ok(read_body(b"the body"))).unwrap();

    assert!(!released.load(Ordering::SeqCst), "the body still has to be read, so the lock stays held");
    assert_eq!(read.clean_up_fns.len(), 1, "the reader was told to release the lock");

    read.close().unwrap();
    assert!(released.load(Ordering::SeqCst), "closing the reader releases the lock");
}

#[test]
fn an_inlined_object_and_a_failed_read_release_the_lock_at_once() {
    let released = Arc::new(AtomicBool::new(false));
    let mut inlined = read_body(b"");
    inlined.obj_info.inlined = true;
    let read = hand_over_read_lock(Some(released_once(&released)), Ok(inlined)).unwrap();

    assert!(released.load(Ordering::SeqCst), "the whole object is already in the information");
    assert!(read.clean_up_fns.is_empty(), "nothing is left to release later");

    let released = Arc::new(AtomicBool::new(false));
    let failed = match hand_over_read_lock(Some(released_once(&released)), Err(anyhow::anyhow!("the drive did not answer"))) {
        Err(failed) => failed,
        Ok(_) => panic!("a read that failed is still a failure"),
    };

    assert_eq!(failed.to_string(), "the drive did not answer");
    assert!(released.load(Ordering::SeqCst), "a read that failed cannot hold a lock");
}

#[test]
fn a_read_that_never_took_a_lock_leaves_the_locking_alone() {
    let read = hand_over_read_lock(None, Ok(read_body(b"the body"))).unwrap();
    assert!(read.clean_up_fns.is_empty());

    let failed = match hand_over_read_lock(None, Err(anyhow::anyhow!("the drive did not answer"))) {
        Err(failed) => failed,
        Ok(_) => panic!("a read that failed is still a failure"),
    };
    assert_eq!(failed.to_string(), "the drive did not answer");
}

fn to_delete(object: &str, version: &str) -> ObjectToDelete {
    ObjectToDelete {
        object_v: ObjectV { object_name: object.to_string(), version_id: version.to_string() },
        ..Default::default()
    }
}

#[test]
fn only_a_named_version_or_an_unversioned_bucket_loses_data_on_a_delete() {
    assert!(deletes_data(&to_delete("a.txt", "v1"), &ObjectOptions { versioned: true, ..Default::default() }), "a named version is gone whatever the bucket is");
    assert!(!deletes_data(&to_delete("a.txt", ""), &ObjectOptions { versioned: true, ..Default::default() }), "a versioned bucket adds a marker instead");
    assert!(deletes_data(&to_delete("a.txt", ""), &ObjectOptions::default()), "an unversioned bucket loses the object");
    assert!(!deletes_data(&to_delete("a.txt", ""), &ObjectOptions { version_suspended: true, ..Default::default() }), "a suspended bucket keeps the versions it wrote");
}

#[test]
fn the_prefix_rule_answers_for_a_delete_when_a_bucket_is_versioned_by_prefix() {
    let options = ObjectOptions {
        versioned: true,
        prefix_enabled_fn: Some(Arc::new(|name: &str| name.starts_with("keep/"))),
        ..Default::default()
    };

    assert!(!deletes_data(&to_delete("keep/a.txt", ""), &options), "this prefix is versioned, so a marker is written");
    assert!(deletes_data(&to_delete("plain/a.txt", ""), &options), "this prefix is not, so the data goes");
}

#[test]
fn a_rewrite_keeps_the_metadata_of_the_stored_object_and_writes_under_the_lock_of_the_caller() {
    let source = ObjectInfo { user_defined: HashMap::from([("x-amz-meta-owner".to_string(), "ana".to_string())]), ..Default::default() };
    let destination = ObjectOptions {
        versioned: true,
        version_suspended: true,
        version_id: "v7".to_string(),
        m_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        preserve_e_tag: "etag-1".to_string(),
        replication_request: true,
        replica_lock_reconcile: true,
        data_movement: true,
        user_defined: HashMap::from([("x-amz-meta-owner".to_string(), "the request".to_string())]),
        ..Default::default()
    };

    let put = rewrite_put_options(&source, &destination);

    assert_eq!(put.user_defined.get("x-amz-meta-owner").map(String::as_str), Some("ana"), "the copy carries what the object stores, not what the request repeated");
    assert!(put.no_lock, "the caller holds the lock of the object already");
    assert_eq!((put.versioned, put.version_suspended), (true, true));
    assert_eq!(put.version_id, "v7");
    assert_eq!(put.m_time, destination.m_time);
    assert_eq!(put.preserve_e_tag, "etag-1");
    assert!(put.replication_request && put.replica_lock_reconcile && put.data_movement);
    assert!(put.server_side_encryption.is_none() && put.encrypt_fn.is_none() && put.index_cb.is_none(), "nothing of the destination request is invented for the write");
}

fn hash_reader(data: &[u8]) -> Arc<hash::Reader> {
    Arc::new(
        hash::new_reader(
            &Ctx::background(),
            Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec())))),
            hash::Options { size: data.len() as i64, sha256_hex: String::new(), actual_size: data.len() as i64, ..Default::default() },
        )
        .unwrap(),
    )
}

fn seal_md5() -> SealMD5CurrFn {
    Box::new(|current: &[u8]| current.to_vec())
}

#[test]
fn the_reader_of_a_source_is_handed_over_while_it_is_the_only_copy() {
    let inner = hash_reader(b"the bytes of the object");
    let mut source = ObjectInfo {
        put_obj_reader: Some(Arc::new(PutObjReader { reader: Some(inner), raw_reader: None, checksum_reader: None, seal_md5_fn: Some(seal_md5()) })),
        ..Default::default()
    };

    let taken = exclusive_put_reader(&mut source);

    assert!(taken.seal_md5_fn.is_some(), "the reader of the source is the reader of the write, sealing and all");
    assert!(source.put_obj_reader.is_none(), "the source gives up its reader");
}

#[test]
fn a_reader_another_holder_keeps_is_copied_without_the_sealing_step() {
    let inner = hash_reader(b"shared bytes");
    let shared = Arc::new(PutObjReader { reader: Some(inner.clone()), raw_reader: Some(inner), checksum_reader: None, seal_md5_fn: Some(seal_md5()) });
    let mut source = ObjectInfo { put_obj_reader: Some(shared.clone()), ..Default::default() };

    let copied = exclusive_put_reader(&mut source);

    assert!(!Arc::ptr_eq(&copied, &shared), "another holder keeps the original reader");
    assert!(Arc::ptr_eq(copied.reader.as_ref().unwrap(), shared.reader.as_ref().unwrap()), "the private copy reads the same stream");
    assert!(copied.seal_md5_fn.is_none(), "the sealing step is a Box that cannot be carried to the copy: the write of a shared reader is not sealed");
    assert!(source.put_obj_reader.is_none(), "the source still gives up its reader");
}

#[test]
fn a_listing_page_is_cut_only_when_it_is_over_its_limit() {
    let mut entries = (0..3).map(|index| ObjectInfo { name: format!("o{index}"), ..Default::default() }).collect::<Vec<_>>();

    assert!(truncate_to(&mut entries, 2), "the page is over the limit, so the caller knows it was cut");
    assert_eq!(entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), vec!["o0", "o1"]);

    assert!(!truncate_to(&mut entries, 0), "no limit keeps the whole page");
    assert!(!truncate_to(&mut entries, -1));
    assert!(!truncate_to(&mut entries, 5), "a page under the limit is kept as it is");
    assert_eq!(entries.len(), 2);
}

fn listed(name: &str, dir: bool, mod_time: Timestamp) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), is_dir: dir, mod_time, ..Default::default() }
}

#[test]
fn a_directory_stands_for_a_prefix_only_for_a_caller_that_asked_a_delimiter() {
    let zero = Timestamp::default();
    let entries = vec![listed("a/", true, zero), listed("b.txt", false, zero), listed("a/", true, Timestamp::from_secs_nanos(1_700_000_000, 0))];

    let (objects, prefixes) = split_listing("", &entries);
    assert!(prefixes.is_empty(), "without a delimiter the caller asked for every entry");
    assert_eq!(objects.len(), 3);

    let (objects, prefixes) = split_listing("/", &entries);
    assert_eq!(prefixes, vec!["a/".to_string()], "a directory with no time of its own is only a prefix");
    assert_eq!(objects.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), vec!["b.txt", "a/"], "a directory that carries a time is an object of its own");
}

#[test]
fn a_delimiter_that_is_not_the_slash_lists_each_prefix_once() {
    let zero = Timestamp::default();
    let entries = vec![listed("a/", true, zero), listed("a/", true, zero)];

    let (objects, prefixes) = split_listing("x", &entries);
    assert_eq!(prefixes, vec!["a/".to_string()], "the pool folds the repeated prefix itself");
    assert!(objects.is_empty());

    let (_, prefixes) = split_listing("/", &entries);
    assert_eq!(prefixes.len(), 2, "the scan of a slash delimiter already returns each prefix once, so the pool keeps what it got");
}

#[test]
fn the_page_size_of_a_listing_is_clamped_and_asks_for_one_more_entry() {
    assert_eq!(max_keys_plus_one(10, false), 10);
    assert_eq!(max_keys_plus_one(10, true), 11, "one entry more than the page shows whether the listing is truncated");
    assert_eq!(max_keys_plus_one(-1, false), MAX_OBJECT_LIST as i32, "a negative page size is not a request to list nothing");
    assert_eq!(max_keys_plus_one(i32::MAX, false), MAX_OBJECT_LIST as i32, "a page larger than the protocol is answered with the largest one");
    assert_eq!(max_keys_plus_one(MAX_OBJECT_LIST as i32, true), MAX_OBJECT_LIST as i32 + 1);
}

#[test]
fn the_marker_of_the_next_page_jumps_over_the_entries_a_rule_hid() {
    let options = ListPathOptions { id: String::new(), ..Default::default() };
    let last = ObjectInfo { name: "a/b.txt".to_string(), ..Default::default() };

    assert_eq!(next_list_marker(&last, "a/c.txt", &options), "a/c.txt[s3lite_cache:v2,return:]", "an entry an ILM rule hid is above the last one returned, so the next page starts after it");
    assert_eq!(next_list_marker(&last, "a/a.txt", &options), "a/b.txt[s3lite_cache:v2,return:]");
    assert_eq!(next_list_marker(&ObjectInfo::default(), "", &options), "", "an empty page does not move the marker at all");
}

#[test]
fn an_upload_no_pool_knows_is_told_apart_from_a_real_failure() {
    let unknown = invalid_upload_id(UploadRef::new("bkt", "obj", "up-1"));
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&unknown).is_some(), "{unknown:#}");
    assert!(is_unknown_upload::<u8>(&Err(unknown)), "the next pool has to be asked");
    assert!(!is_unknown_upload(&Ok(7u8)));
    assert!(!is_unknown_upload::<u8>(&Err(anyhow::anyhow!("the drive did not answer"))), "a failing drive is not an unknown upload");
}

fn cached(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), ..Default::default() }
}

#[tokio::test]
async fn a_forwarded_listing_skips_prefixes_and_stops_with_the_context() {
    let (out, mut got) = tokio::sync::mpsc::channel(1);

    forward_entry(out.clone(), Ctx::background(), cached("a/")).await;
    assert!(got.try_recv().is_err(), "a prefix is not an entry of the listing");

    forward_entry(out.clone(), Ctx::background().child(), cached("a/b.txt")).await;
    assert_eq!(got.try_recv().unwrap().name, "a/b.txt");

    forward_entry(out.clone(), Ctx::background().child(), cached("a/c.txt")).await;
    let stopped = Ctx::background().child();
    stopped.cancel();
    forward_entry(out, stopped, cached("a/d.txt")).await;

    assert_eq!(got.recv().await.unwrap().name, "a/c.txt", "the slot was still full, so the entry of the stopped listing was dropped");
    assert!(got.try_recv().is_err(), "nothing else was sent");
}

#[test]
fn a_pool_holds_a_readable_version_only_when_it_answered_without_an_error() {
    let pools = vec![
        PoolErrs { index: 0, err: None },
        PoolErrs { index: 1, err: Some(s3lite_errkit::Shared::new(anyhow::anyhow!("the set is offline"))) },
    ];

    assert!(pool_readable(&pools, 0));
    assert!(!pool_readable(&pools, 1), "a pool that reported an error has no readable version");
    assert!(!pool_readable(&pools, 2), "a pool that was not asked has no version at all");
}