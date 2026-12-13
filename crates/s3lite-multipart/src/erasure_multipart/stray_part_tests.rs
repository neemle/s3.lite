//! A drive that misses the retry of a part keeps the shard of the earlier upload. The completion must not
//! publish that shard beside the shards of the retry: it passes its own checksum and would be decoded with them.

use super::memory_drive_tests::{DriveFault, MemoryDrive};
use super::upload_lifecycle_tests::{BUCKET, OBJECT, erasure_set, sized_upload_body};
use super::super::*;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::cmd::engine_vocab::ReplicaContentGuardFn;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

struct Bed {
    set: ErasureObjects,
    drives: Vec<Arc<MemoryDrive>>,
    upload_id: String,
}

impl Bed {
    async fn start() -> Self {
        let (set, drives) = erasure_set();
        let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
        Self { set, drives, upload_id: started.upload_id }
    }

    async fn put(&self, part_id: i32, body: Vec<u8>, options: ObjectOptions) -> CompletePart {
        let part = PartRef { upload: UploadRef::new(BUCKET, OBJECT, &self.upload_id), part_id };
        let size = body.len() as i64;
        let stored = self.set.put_object_part(part, &mut sized_upload_body(body, size), options).await.unwrap();
        CompletePart { part_number: part_id, e_tag: stored.e_tag, ..Default::default() }
    }

    /// Uploads the part while one drive is away: it sees neither the cleanup nor the new shard.
    async fn put_without(&mut self, missing: usize, part_id: i32, body: Vec<u8>, options: ObjectOptions) -> CompletePart {
        let all = self.set.get_disks.clone();
        let mut disks = all();
        disks[missing] = None;
        self.set.get_disks = Arc::new(move || disks.clone());
        let part = self.put(part_id, body, options).await;
        self.set.get_disks = all;
        part
    }

    async fn complete(&self, parts: &[CompletePart]) -> ObjectInfo {
        let upload = UploadRef::new(BUCKET, OBJECT, &self.upload_id);
        self.set.complete_multipart_upload(upload, parts, ObjectOptions::default()).await.unwrap()
    }

    /// The drives that hold a shard of this part of the completed object.
    fn holders(&self, part_id: i32) -> Vec<usize> {
        let name = format!("/part.{part_id}");
        let holds = |drive: &Arc<MemoryDrive>| {
            drive.files_under(BUCKET, &format!("{OBJECT}/")).iter().any(|path| path.ends_with(&name))
        };
        (0..self.drives.len()).filter(|index| holds(&self.drives[*index])).collect()
    }
}

fn all_but(missing: usize) -> Vec<usize> {
    (0..4).filter(|index| *index != missing).collect()
}

fn queued_heals(set: &ErasureObjects) -> Arc<Mutex<Vec<String>>> {
    let queued = Arc::new(Mutex::new(Vec::new()));
    let record = queued.clone();
    let hook = Box::new(move |op: PartialOperation| record.lock().unwrap().push(op.object));
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(hook)));
    queued
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shard_of_an_earlier_upload_with_other_content_is_not_published() {
    for missing in 0..4 {
        let mut bed = Bed::start().await;
        let queued = queued_heals(&bed.set);
        bed.put(1, b"first photo".to_vec(), Default::default()).await;
        let retry = bed.put_without(missing, 1, b"other photo".to_vec(), Default::default()).await;
        bed.complete(&[retry]).await;
        assert_eq!(bed.holders(1), all_but(missing), "drive {missing} published its earlier shard");
        assert_eq!(*queued.lock().unwrap(), [OBJECT], "no heal for drive {missing}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shard_of_an_earlier_upload_under_the_same_e_tag_is_not_published() {
    let options = ObjectOptions { preserve_e_tag: "d41d8cd98f00b204e9800998ecf8427e".into(), ..Default::default() };
    for missing in 0..4 {
        let mut bed = Bed::start().await;
        bed.put(1, b"first".to_vec(), options.clone()).await;
        let retry = bed.put_without(missing, 1, b"second upload".to_vec(), options.clone()).await;
        let object = bed.complete(&[retry]).await;
        assert_eq!(object.size, 13, "the completion took the earlier upload's size, drive {missing}");
        assert_eq!(bed.holders(1), all_but(missing), "drive {missing} published its earlier shard");
    }
}

/// Every file the drives hold for open uploads.
fn staged(bed: &Bed) -> Vec<Vec<String>> {
    bed.drives.iter().map(|drive| drive.files_under(bed.set.sys().multipart(), "")).collect()
}

async fn refused(bed: &Bed, parts: &[CompletePart]) {
    let held = staged(bed);
    let upload = UploadRef::new(BUCKET, OBJECT, &bed.upload_id);
    let error = bed.set.complete_multipart_upload(upload, parts, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
    assert_eq!(staged(bed), held, "the refused completion removed staged files");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drives_that_missed_different_parts_refuse_the_completion_until_a_part_is_sent_again() {
    let mut bed = Bed::start().await;
    bed.put(1, vec![1; 5 << 20], Default::default()).await;
    bed.put(2, b"first tail".to_vec(), Default::default()).await;
    let first = bed.put_without(0, 1, vec![2; 5 << 20], Default::default()).await;
    let second = bed.put_without(1, 2, b"other tail".to_vec(), Default::default()).await;
    refused(&bed, &[first.clone(), second]).await;
    let again = bed.put(2, b"other tail".to_vec(), Default::default()).await;
    bed.complete(&[first, again]).await;
    assert_eq!((bed.holders(1), bed.holders(2)), (all_but(0), all_but(0)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_whose_part_metadata_cannot_be_read_keeps_its_shard() {
    let mut bed = Bed::start().await;
    bed.put(1, b"first photo".to_vec(), Default::default()).await;
    let retry = bed.put_without(0, 1, b"other photo".to_vec(), Default::default()).await;
    bed.drives[1].set_fault(Some(DriveFault::ReadPartMetadata(StorageError::FaultyDisk)));
    refused(&bed, std::slice::from_ref(&retry)).await;
    bed.drives[1].set_fault(None);
    bed.complete(&[retry]).await;
    assert_eq!(bed.holders(1), all_but(0));
}

/// A replica guard that reports it was reached and holds the completion there until it is released.
fn paused_guard() -> (ReplicaContentGuardFn, oneshot::Receiver<()>, oneshot::Sender<()>) {
    let (reached, is_reached) = oneshot::channel();
    let (release, released) = oneshot::channel::<()>();
    let ends = Arc::new(Mutex::new(Some((reached, released))));
    let guard: ReplicaContentGuardFn = Arc::new(move |_, _, _, _, _| {
        let (reached, released) = ends.lock().unwrap().take().unwrap();
        Box::pin(async move {
            reached.send(()).unwrap();
            released.await.unwrap();
            Ok(())
        })
    });
    (guard, is_reached, release)
}

// In a later set or pool the caller's upload lock is not the one the part upload takes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retry_cannot_replace_a_part_while_its_completion_runs() {
    let mut bed = Bed::start().await;
    let wait = Duration::from_millis(100);
    Arc::get_mut(&mut bed.set.deps).unwrap().operation_timeout = new_dynamic_timeout(wait, wait);
    let parts = [bed.put(1, b"first photo".to_vec(), Default::default()).await];
    let (guard, is_reached, release) = paused_guard();
    let options = ObjectOptions { replication_request: true, replica_content_guard: Some(guard), ..Default::default() };
    let upload = UploadRef::new(BUCKET, OBJECT, &bed.upload_id);
    let retry = async {
        is_reached.await.unwrap();
        let mut body = sized_upload_body(b"other photo".to_vec(), 11);
        let part = PartRef { upload, part_id: 1 };
        let retried = bed.set.put_object_part(part, &mut body, ObjectOptions::default()).await;
        release.send(()).unwrap();
        retried
    };
    let (completed, retried) = tokio::join!(bed.set.complete_multipart_upload(upload, &parts, options), retry);
    completed.unwrap();
    let error = retried.expect_err("the retry replaced the part under its completion");
    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
    let left: Vec<String> = bed.drives.iter().flat_map(|drive| drive.files_under(bed.set.sys().tmp(), "")).collect();
    assert!(left.is_empty(), "the refused retry left its temporary shards: {left:?}");
}

// Uploads of one part are told apart by their time, and the latest one wins a tie.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_takes_its_time_when_it_is_published() {
    let bed = Bed::start().await;
    let lock = bed.set.new_ns_lock(BUCKET, &path_join(&[OBJECT, &bed.upload_id, "1"]));
    let held = lock.get_lock(&GLOBAL_CONTEXT, &bed.set.deps.operation_timeout).await.unwrap();
    let part = PartRef { upload: UploadRef::new(BUCKET, OBJECT, &bed.upload_id), part_id: 1 };
    let mut body = sized_upload_body(b"photo".to_vec(), 5);
    let upload = bed.set.put_object_part(part, &mut body, ObjectOptions::default());
    let release = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let released = utc_now();
        lock.unlock_exclusive(held);
        released
    };
    let (stored, released) = tokio::join!(upload, release);
    assert!(stored.unwrap().last_modified >= released, "the time was read before the part was published");
}
