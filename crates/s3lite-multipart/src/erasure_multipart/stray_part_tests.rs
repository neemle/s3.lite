//! A drive that misses the retry of a part keeps the shard of the earlier upload. The completion must not
//! publish that shard beside the shards of the retry: it passes its own checksum and would be decoded with them.

use super::memory_drive_tests::MemoryDrive;
use super::upload_lifecycle_tests::{BUCKET, OBJECT, erasure_set, sized_upload_body};
use super::super::*;
use std::sync::{Arc, Mutex};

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drives_that_missed_retries_of_different_parts_keep_their_other_parts() {
    let mut bed = Bed::start().await;
    bed.put(1, vec![1; 5 << 20], Default::default()).await;
    bed.put(2, b"first tail".to_vec(), Default::default()).await;
    let first = bed.put_without(0, 1, vec![2; 5 << 20], Default::default()).await;
    let second = bed.put_without(1, 2, b"other tail".to_vec(), Default::default()).await;
    bed.complete(&[first, second]).await;
    assert_eq!(bed.holders(1), all_but(0));
    assert_eq!(bed.holders(2), all_but(1));
    assert!(bed.drives.iter().all(|drive| drive.metadata(BUCKET, OBJECT).is_some()));
}
