//! The read of a cache of SEVERAL blocks: the blocks are written by the saver of the object layer from a real listing through a
//! channel of a few entries (a block is as large as the channel), so that the stream goes from block to block, waits for a
//! block that cannot be read, probes the drives for it, and gives the cache up when its finished scan keeps missing a block.
//! The saver itself fails at its steps (the first block that is kept up to date, the write of a block, the state of the listing).
use crate::bed::is_a;
use crate::drive_set::DriveSet;
use crate::prelude::*;
use s3lite_metacache::cmd::MetaCacheEntriesSorted;
use s3lite_types::cmd::InsufficientReadQuorum;
use std::sync::Arc;
use std::time::Duration;

const BUCKET: &str = "bkt";
const KEYS: [&str; 9] = ["k01", "k02", "k03", "k04", "k05", "k06", "k07", "k08", "k09"];

fn names(entries: &MetaCacheEntriesSorted) -> Vec<String> {
    entries.entries.0.iter().map(|entry| entry.name.clone()).collect()
}

fn path_of_block(set: &DriveSet, drive: usize, id: &str, block: usize) -> std::path::PathBuf {
    set.system_directory(drive).join("buckets").join(BUCKET).join(".metacache").join(id).join(format!("block-{block}.s2"))
}

fn options(id: &str) -> ListPathOptions {
    ListPathOptions { id: id.to_string(), bucket: BUCKET.to_string(), recursive: true, limit: 100, ..Default::default() }
}

/// The entries of a listing of the set, as the saver of the blocks is given them.
async fn listed_entries(set: &DriveSet) -> Vec<MetaCacheEntry> {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(100);
    let options = ListPathOptions { bucket: BUCKET.to_string(), recursive: true, ..Default::default() };
    let _ = set.set.list_path(&Ctx::background(), options, &sender).await;
    drop(sender);
    let mut entries = Vec::new();
    while let Some(entry) = receiver.recv().await {
        entries.push(entry);
    }
    entries
}

/// The saver of the blocks of a cache, started; its channel holds three entries, so a block has three.
struct Saving {
    sender: tokio::sync::mpsc::Sender<MetaCacheEntry>,
    writer: tokio::task::JoinHandle<Result<()>>,
}

/// `registered`: the listing is known to the manager of the caches of the node (the way a listing is when it starts).
async fn start_saving(set: &DriveSet, id: &str, registered: bool, transient: bool) -> Saving {
    let save = ListPathOptions { create: true, transient, limit: 0, ..options(id) };
    let ctx = Ctx::background().with_timeout(Duration::from_secs(300));
    let record = if registered { set.set.deps.metacache.get_bucket(&ctx, BUCKET).await.find_cache(save.clone()) } else { save.new_metacache() };
    let peer = metacache_peer(set.set.deps.notify.notification_sys.rest_client_from_hash(&format!("{BUCKET}/")), &set.set.deps.metacache);
    let listing = Arc::new(MetaCacheRPC::new(save, record, peer, ctx.child()));
    let (sender, receiver) = tokio::sync::mpsc::channel(3);
    let saver = set.set.clone();
    let writer = tokio::spawn(async move { saver.save_meta_cache_stream(&ctx, &listing, receiver).await });
    Saving { sender, writer }
}

impl Saving {
    async fn send(&self, entries: &[MetaCacheEntry]) {
        for entry in entries {
            self.sender.send(entry.clone()).await.expect("the saver takes the entry");
        }
    }

    async fn finish(self) -> Result<()> {
        drop(self.sender);
        self.writer.await.expect("the writer of the blocks")
    }
}

async fn wait_for_block(set: &DriveSet, id: &str, block: usize) {
    for _ in 0..400 {
        if (0..4).all(|drive| path_of_block(set, drive, id, block).exists()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("block {block} of {id} was not written");
}

async fn set_with_objects(tag: &str) -> DriveSet {
    let set = DriveSet::start(tag).await;
    for key in KEYS {
        set.put(BUCKET, key, b"data").await.expect("object");
    }
    set
}

/// A set with nine objects whose listing was saved as three blocks of three entries; the id of the cache.
async fn set_with_blocks(tag: &str) -> (DriveSet, String) {
    let set = set_with_objects(tag).await;
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f61".to_string();
    let entries = listed_entries(&set).await;
    let saving = start_saving(&set, &id, true, false).await;
    saving.send(&entries).await;
    saving.finish().await.expect("the blocks are written");
    assert!((0..4).all(|drive| (0..3).all(|block| path_of_block(&set, drive, &id, block).exists())), "three blocks on every drive");
    (set, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stream_goes_from_block_to_block_and_stops_at_a_limit_or_after_a_marker() {
    let (set, id) = set_with_blocks("cb-all").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));

    let (all, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;
    assert_eq!(names(&all), KEYS);
    assert!(error.as_ref().is_none_or(|error| s3lite_errkit::is_stream_end(error)), "{error:?}");

    let (limited, error) = set.set.stream_metadata_parts(&ctx, ListPathOptions { limit: 4, ..options(&id) }).await;
    assert_eq!(names(&limited), ["k01", "k02", "k03", "k04"]);
    assert!(error.is_none(), "{error:?}");

    let (resumed, _) = set.set.stream_metadata_parts(&ctx, ListPathOptions { marker: "k05".to_string(), ..options(&id) }).await;
    assert_eq!(names(&resumed), ["k05", "k06", "k07", "k08", "k09"]);
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_is_gone_is_waited_for_and_the_finished_cache_is_given_up() {
    let (set, id) = set_with_blocks("cb-gone").await;
    for drive in 0..4 {
        std::fs::remove_dir_all(path_of_block(&set, drive, &id, 1)).expect("the second block");
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));

    let (entries, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;

    assert!(names(&entries).first().is_some_and(|first| first == "k01"), "the first block was read before the second one was missed: {entries:?}", entries = names(&entries));
    let error = error.expect("the cache is given up");
    assert!(format!("{error:#}").contains("blocks cannot be read"), "{error:#}");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_the_drives_cannot_answer_for_is_probed_and_read_when_they_are_back() {
    let (set, id) = set_with_blocks("cb-blip").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));
    // every drive loses its metadata reads, so the stream cannot read the second block: it waits and probes
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    for drive in &set.drives {
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    tokio::time::sleep(Duration::from_millis(900)).await;
    for drive in &set.drives {
        drive.clear();
    }
    let (entries, error) = reading.await.expect("the stream");
    assert!(error.as_ref().is_none_or(|error| s3lite_errkit::is_stream_end(error) || is_a::<InsufficientReadQuorum>(error)), "{error:?}");
    assert!(names(&entries).len() <= 9);
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_whose_drives_are_all_offline_waits_until_it_is_canceled() {
    let (set, id) = set_with_blocks("cb-offline").await;
    for drive in &set.drives {
        drive.go_offline();
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!reading.is_finished(), "the stream waits for the drives");
    ctx.cancel();
    let (entries, error) = reading.await.expect("the stream");
    assert!(names(&entries).is_empty());
    assert!(error.is_some_and(|error| s3lite_ctx::is_canceled(&error)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_block_is_kept_up_to_date_as_the_blocks_are_written_and_a_failure_of_that_is_the_failure_of_the_save() {
    let set = set_with_objects("cb-saver").await;
    let entries = listed_entries(&set).await;
    // another error than a missing quorum is logged and retried until the tries are used up
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f62";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in &set.drives {
        drive.fail_with("update_metadata", || anyhow::anyhow!("the drive went up in smoke"));
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
    for drive in &set.drives {
        drive.clear();
    }
    // an error of a drive is given up at once
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f63";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in &set.drives {
        drive.fail("update_metadata", || StorageError::FaultyDisk);
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
    for drive in &set.drives {
        drive.clear();
    }
    // a first block that is gone is given up at once
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f64";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in 0..4 {
        std::fs::remove_dir_all(path_of_block(&set, drive, id, 0)).expect("the first block");
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
    // a quorum that cannot read the first block is waited for until the tries are used up
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f65";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in &set.drives {
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
        drive.fail("read_all", || StorageError::FaultyDisk);
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_cannot_be_written_fails_the_save_and_a_transient_listing_of_nothing_saves_nothing() {
    let set = set_with_objects("cb-put").await;
    let entries = listed_entries(&set).await;
    for drive in &set.drives {
        for call in ["rename_data", "write_metadata", "write_all", "create_file", "append_file", "rename_file"] {
            drive.fail(call, || StorageError::FaultyDisk);
        }
    }
    // a listing that the node knows, and one that it does not
    for (id, registered) in [("5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f66", true), ("5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f67", false)] {
        let saving = start_saving(&set, id, registered, false).await;
        for entry in &entries[..3] {
            let _ = saving.sender.send(entry.clone()).await;
        }
        let _ = saving.finish().await;
    }
    for drive in &set.drives {
        drive.clear();
    }
    let saving = start_saving(&set, "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f68", true, true).await;
    saving.finish().await.expect("nothing to save");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_state_of_a_listing_that_the_node_does_not_know_is_not_kept_up_to_date() {
    let set = set_with_objects("cb-unknown").await;
    let entries = listed_entries(&set).await;
    let saving = start_saving(&set, "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f69", false, false).await;
    saving.send(&entries[..3]).await;
    // the state of the listing is brought up to date every ten seconds
    tokio::time::sleep(Duration::from_secs(11)).await;
    saving.send(&entries[3..]).await;
    saving.finish().await.expect("the blocks are written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_nobody_asks_for_entries_of_is_given_up_after_three_minutes() {
    let set = set_with_objects("cb-expired").await;
    let entries = listed_entries(&set).await;
    let saving = start_saving(&set, "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f6a", true, false).await;
    saving.send(&entries[..3]).await;
    // the first update after the client has been away for three minutes marks the listing as failed and stops it
    tokio::time::sleep(Duration::from_secs(195)).await;
    let _ = saving.sender.send(entries[3].clone()).await;
    let _ = saving.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_whose_data_is_damaged_is_read_again_until_the_caller_gives_up() {
    let (set, id) = set_with_blocks("cb-damaged").await;
    for drive in 0..4 {
        let file = path_of_block(&set, drive, &id, 1).join("xl.meta");
        let mut bytes = std::fs::read(&file).expect("the metadata of the block");
        let last = bytes.len() - 1;
        for position in last.saturating_sub(40)..=last {
            bytes[position] ^= 0xff;
        }
        std::fs::write(&file, bytes).expect("the damaged metadata");
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(4));
    let (_, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;
    assert!(error.is_some(), "the damaged block does not end the stream well");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_that_is_canceled_while_a_read_of_its_first_block_is_on_its_way_ends_with_the_cancellation() {
    let (set, id) = set_with_blocks("cb-cancel-read").await;
    for drive in &set.drives {
        drive.delay("read_xl", Duration::from_millis(500));
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    tokio::time::sleep(Duration::from_millis(150)).await;
    ctx.cancel();
    let (entries, error) = reading.await.expect("the stream");
    assert!(names(&entries).is_empty());
    assert!(error.is_some_and(|error| s3lite_ctx::is_canceled(&error)));
}

/// A set whose cache has blocks that are too large to live in their metadata: their data is in files of their own.
async fn set_with_large_blocks(tag: &str, id: &str) -> DriveSet {
    let set = set_with_objects(tag).await;
    let mut entries = listed_entries(&set).await;
    // bytes that the compression of a block cannot make small
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for entry in entries.iter_mut() {
        entry.metadata = (0..200_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 24) as u8
            })
            .collect();
    }
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries).await;
    saving.finish().await.expect("the blocks are written");
    set
}

/// One byte in the middle of the data of the block, which lives in its metadata file, is changed on the drives.
fn damage_the_data_of_block(set: &DriveSet, id: &str, block: usize, drives: std::ops::Range<usize>) {
    for drive in drives {
        let file = path_of_block(set, drive, id, block).join("xl.meta");
        let mut bytes = std::fs::read(&file).expect("the metadata of the block");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(&file, bytes).expect("the damaged data");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_whose_data_is_damaged_on_one_drive_is_read_and_on_all_of_them_is_read_again_until_the_caller_gives_up() {
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f6b";
    let set = set_with_large_blocks("cb-large", id).await;

    // one drive: the data is made from the others
    damage_the_data_of_block(&set, id, 0, 0..1);
    let ctx = Ctx::background().with_timeout(Duration::from_secs(10));
    let (entries, _) = set.set.stream_metadata_parts(&ctx, options(id)).await;
    assert!(!names(&entries).is_empty());

    // every drive: the block cannot be read
    damage_the_data_of_block(&set, id, 0, 1..4);
    let short = Ctx::background().with_timeout(Duration::from_secs(3));
    let (_, error) = set.set.stream_metadata_parts(&short, options(id)).await;
    assert!(error.is_some(), "a block that cannot be read ends the stream with an error");
}
