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

mod stream_and_block_reads;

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
