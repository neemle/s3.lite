//! What the block writer of a metacache listing stores, and what it does when the metadata of
//! the first block of the listing cannot be updated.

use super::*;
use crate::restore_generation_tests::drive::MetadataDrive;
use crate::restore_generation_tests::erasure_set;
use crate::metacache::Metacache;
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_metacache::peer::MetacachePeer;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use std::sync::Mutex;

struct NoOwner {
    listings: Mutex<Vec<Metacache>>,
}

#[async_trait::async_trait]
impl MetacachePeer for NoOwner {
    async fn update_metacache_listing(&self, _: &Ctx, cache: Metacache) -> Result<Metacache> {
        self.listings.lock().unwrap().push(cache.clone());
        Ok(cache)
    }

    async fn get_metacache_listing(&self, _: &Ctx, _: ListPathOptions) -> Result<Metacache> {
        Ok(Metacache::default())
    }
}

// A four drive set of empty drives and the writer of the blocks of a listing over it.
fn listing_writer(transient: bool) -> (BlockSaver, Vec<Arc<MetadataDrive>>) {
    let drives: Vec<Arc<MetadataDrive>> = (0..4)
        .map(|_| Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let disks = drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect();
    let options = ListPathOptions { bucket: "reports".into(), id: "monthly-listing".into(), transient, ..Default::default() };
    let owner = Arc::new(NoOwner { listings: Mutex::new(Vec::new()) });
    let listing = Arc::new(MetaCacheRPC::new(options, Metacache::default(), owner, Ctx::background()));
    (BlockSaver { set: Arc::new(erasure_set(disks)), listing, ctx: Ctx::background() }, drives)
}

fn block(n: i32, data: &[u8]) -> MetacacheBlock {
    MetacacheBlock { data: data.to_vec(), n, first: "a".into(), last: "z".into(), eos: n == 1 }
}

#[tokio::test]
async fn an_empty_first_block_of_a_transient_listing_is_not_written() {
    let (writer, drives) = listing_writer(true);
    let mut first = block(0, &[]);

    writer.save_block(&mut first).await.unwrap();

    for drive in &drives {
        assert!(drive.renamed_infos().is_empty(), "a transient listing must not store an empty first block");
    }
}

#[tokio::test]
async fn a_persistent_listing_stores_a_first_block_without_content() {
    let (writer, _drives) = listing_writer(false);
    let mut first = block(0, &[]);

    writer.save_block(&mut first).await.unwrap();

    // The next block updates the metadata of the first one: an empty block is really stored.
    let mut second = block(1, b"index");
    writer.save_block(&mut second).await.unwrap();
}

#[tokio::test]
async fn an_empty_later_block_of_a_transient_listing_is_still_written() {
    let (writer, _drives) = listing_writer(true);
    let mut first = block(0, b"index");
    writer.save_block(&mut first).await.unwrap();

    let mut second = block(1, &[]);
    writer.save_block(&mut second).await.unwrap();
}

#[tokio::test]
async fn a_later_block_reports_the_first_block_that_no_drive_has() {
    let (writer, _drives) = listing_writer(true);
    let mut second = block(1, b"index");

    let error = writer.save_block(&mut second).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "{error:#}");
}

#[tokio::test(start_paused = true)]
async fn a_writer_that_never_reaches_the_write_quorum_gives_up_after_five_retries() {
    let (writer, drives) = listing_writer(true);
    for drive in &drives {
        drive.refuse_metadata_updates(StorageError::DiskNotFound);
    }
    let mut second = block(1, b"index");

    let error = writer.save_block(&mut second).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "{error:#}");
}

#[tokio::test]
async fn a_first_block_that_no_drive_will_take_the_metadata_of_is_reported_at_once() {
    let (writer, drives) = listing_writer(true);
    for drive in &drives {
        drive.refuse_metadata_updates_with(move || ObjectNotFound { bucket: "reports".into(), object: ".metacache/monthly-listing.0".into(), ..Default::default() }.into());
    }
    let mut second = block(1, b"index");

    let error = writer.save_block(&mut second).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some(), "the object of the first block is gone: {error:#}");
    for drive in &drives {
        assert_eq!(drive.update_attempts(), 1, "a missing object is not retried, the listing is cancelled");
    }
}

#[tokio::test]
async fn a_first_block_on_a_broken_backend_is_reported_without_retrying_the_update() {
    let (writer, drives) = listing_writer(true);
    for drive in &drives {
        drive.refuse_metadata_updates(StorageError::CorruptedBackend);
    }
    let mut second = block(1, b"index");

    let error = writer.save_block(&mut second).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::CorruptedBackend), "{error:#}");
    for drive in &drives {
        assert_eq!(drive.update_attempts(), 1, "every drive answered the same failure, so the answer is the failure");
    }
}

#[tokio::test(start_paused = true)]
async fn a_first_block_that_cannot_be_read_back_is_updated_again_and_again() {
    let (writer, drives) = listing_writer(true);
    for drive in &drives {
        drive.refuse_metadata_updates_with(move || InsufficientReadQuorum { bucket: "reports".into(), object: ".metacache/monthly-listing.0".into(), ..Default::default() }.into());
    }
    let mut second = block(1, b"index");

    let error = writer.save_block(&mut second).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some(), "the quorum could not read the block back: {error:#}");
    for drive in &drives {
        assert_eq!(drive.update_attempts(), 6, "a read quorum failure is retried five times before giving up");
    }
}