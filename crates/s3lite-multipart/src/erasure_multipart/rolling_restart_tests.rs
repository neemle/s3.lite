//! Completion on real drives when drives were away for single part uploads: what a drive reports about a part it never
//! got differs from what it reports about one it cannot vouch for.

use super::super::*;
use super::upload_lifecycle_tests::{BUCKET, OBJECT, enable_object_lock};
use crate::domain::kernel::sysdirs::SysDirs;
use crate::internal::hash;
use crate::sio;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const DRIVES: usize = 4;

/// The drive host: CI mode, so the temporary directory may sit on the root disk.
struct DriveHost(DefaultXlStorageHost);

impl XlStorageHost for DriveHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
}

struct Bed {
    set: ErasureObjects,
    directories: Vec<PathBuf>,
    upload_id: String,
}

impl Drop for Bed {
    fn drop(&mut self) {
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn endpoint(directory: &std::path::Path, disk: i64) -> Endpoint {
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    endpoint.pool_idx = 0;
    endpoint.set_idx = 0;
    endpoint.disk_idx = disk;
    endpoint
}

/// One formatted drive on the directory, with the bucket and the multipart volume made.
async fn formatted_drive(directory: &std::path::Path, index: usize, sys_dirs: &SysDirs) -> Arc<dyn StorageAPI> {
    let ids: Vec<String> = (0..DRIVES).map(|drive| format!("\"disk-{drive}\"")).collect();
    let format = format!(
        "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{index}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
        ids.join(",")
    );
    std::fs::create_dir_all(directory.join(".s3lite.sys")).unwrap();
    std::fs::write(directory.join(".s3lite.sys").join("format.json"), format).unwrap();
    let host: Arc<dyn XlStorageHost> = Arc::new(DriveHost(DefaultXlStorageHost::new()));
    let drive = new_xl_storage(endpoint(directory, index as i64), false, host, sys_dirs.clone()).expect("a drive");
    let disk = new_xl_storage_disk_id_check(drive, false);
    disk.set_disk_id(&format!("disk-{index}"));
    for volume in [BUCKET, ".s3lite.sys/multipart"] {
        let _ = disk.make_vol(&Ctx::background(), volume.to_string()).await; // the system volumes may exist already
    }
    disk
}

fn erasure_set(disks: Vec<Option<Arc<dyn StorageAPI>>>, sys_dirs: SysDirs) -> ErasureObjects {
    ErasureObjects {
        set_drive_count: DRIVES,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || disks.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone_with(sys_dirs),
    }
}

impl Bed {
    /// Four drives (parity 2) on temporary directories with one open upload.
    async fn start(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
        let (mut directories, mut disks) = (Vec::new(), Vec::new());
        for index in 0..DRIVES {
            let name = format!("s3lite-restart-{tag}-{}-{nanos}-{index}", std::process::id());
            let directory = std::env::temp_dir().join(name);
            disks.push(Some(formatted_drive(&directory, index, &sys_dirs).await));
            directories.push(directory);
        }
        let set = erasure_set(disks, sys_dirs);
        enable_object_lock(&set); // completion asks for the bucket's lock configuration
        let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
        Self { set, directories, upload_id: started.upload_id }
    }

    /// Uploads a part while one drive is away; `DRIVES` names no drive.
    async fn put_without(&mut self, missing: usize, part_id: i32, body: Vec<u8>) -> CompletePart {
        self.put_with(missing, part_id, body, ObjectOptions::default()).await
    }

    async fn put_with(&mut self, missing: usize, part_id: i32, body: Vec<u8>, options: ObjectOptions) -> CompletePart {
        let all = self.set.get_disks.clone();
        let mut disks = all();
        if let Some(slot) = disks.get_mut(missing) {
            *slot = None;
        }
        self.set.get_disks = Arc::new(move || disks.clone());
        let size = body.len() as i64;
        let sizes = hash::Options { size, actual_size: size, ..Default::default() };
        let source = Box::new(hash::PlainReader(Box::new(Cursor::new(body))));
        let reader = hash::new_reader(&Ctx::background(), source, sizes).unwrap();
        let part = PartRef { upload: UploadRef::new(BUCKET, OBJECT, &self.upload_id), part_id };
        let mut data = new_put_obj_reader(Arc::new(reader));
        let stored = self.set.put_object_part(part, &mut data, options).await.unwrap();
        self.set.get_disks = all;
        CompletePart { part_number: part_id, e_tag: stored.e_tag, ..Default::default() }
    }

    async fn complete(&self, parts: &[CompletePart]) {
        let upload = UploadRef::new(BUCKET, OBJECT, &self.upload_id);
        self.set.complete_multipart_upload(upload, parts, ObjectOptions::default()).await.unwrap();
    }

    async fn refused(&self, parts: &[CompletePart]) {
        let upload = UploadRef::new(BUCKET, OBJECT, &self.upload_id);
        let completed = self.set.complete_multipart_upload(upload, parts, ObjectOptions::default()).await;
        let error = completed.expect_err("success was reported with a part below write quorum");
        assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(), "{error:#}");
        let (object, headers) = (ObjectRef::new(BUCKET, OBJECT), http::HeaderMap::new());
        let read = self.set.get_object_n_info(object, None, &headers, ObjectOptions::default()).await;
        assert!(read.is_err(), "the refused object is visible");
    }

    /// The directory of the open upload on a drive.
    fn staged(&self, drive: usize) -> PathBuf {
        let upload = self.set.get_upload_id_dir(BUCKET, OBJECT, &self.upload_id);
        self.directories[drive].join(".s3lite.sys/multipart").join(upload)
    }

    /// Two parts: the first on every drive, the second missed by drive 0.
    async fn two_parts(&mut self) -> [CompletePart; 2] {
        let first = self.put_without(DRIVES, 1, vec![7u8; 5 << 20]).await;
        [first, self.put_without(0, 2, b"the tail".to_vec()).await]
    }

    async fn read(&self) -> Vec<u8> {
        let (object, headers) = (ObjectRef::new(BUCKET, OBJECT), http::HeaderMap::new());
        let mut reader =
            self.set.get_object_n_info(object, None, &headers, ObjectOptions::default()).await.unwrap();
        let body = s3lite_rt::io::read_all(&mut reader).await.unwrap();
        let _ = reader.close();
        body
    }

    /// The drives that hold a shard of this part of the completed object.
    fn holders(&self, part_id: i32) -> Vec<usize> {
        let holds = |index: &usize| {
            let object = self.directories[*index].join(BUCKET).join(OBJECT);
            let mut entries = std::fs::read_dir(object).into_iter().flatten().flatten();
            entries.any(|entry| entry.path().join(format!("part.{part_id}")).exists())
        };
        (0..DRIVES).filter(holds).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drives_that_were_away_for_different_parts_do_not_stop_the_completion() {
    let mut bed = Bed::start("rolling").await;
    let (head, tail) = (vec![7u8; 5 << 20], b"the tail".to_vec());
    let first = bed.put_without(0, 1, head.clone()).await;
    let second = bed.put_without(1, 2, tail.clone()).await;
    let queued = queued_heals(&bed.set);
    bed.complete(&[first, second]).await;
    // Before the read back: a read that finds a part missing queues a heal of its own.
    assert_eq!(*queued.lock().unwrap(), [OBJECT], "no heal for the drives that lack a part");
    assert_eq!(bed.read().await, [head, tail].concat());
    assert_eq!((bed.holders(1), bed.holders(2)), (vec![1, 2, 3], vec![0, 2, 3]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_kept_a_shard_but_lost_its_metadata_takes_no_part() {
    let mut bed = Bed::start("lost-meta").await;
    let body = b"one part only".to_vec();
    let part = bed.put_without(DRIVES, 1, body.clone()).await;
    for entry in std::fs::read_dir(bed.staged(0)).unwrap().flatten() {
        let _ = std::fs::remove_file(entry.path().join("part.1.meta"));
    }
    bed.complete(&[part]).await;
    assert_eq!(bed.read().await, body);
    assert!(!bed.holders(1).contains(&0), "a shard nothing vouches for was published");
}

fn queued_heals(set: &ErasureObjects) -> Arc<Mutex<Vec<String>>> {
    let queued = Arc::new(Mutex::new(Vec::new()));
    let record = queued.clone();
    let hook = Box::new(move |op: PartialOperation| record.lock().unwrap().push(op.object));
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(hook)));
    queued
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_holder_left_out_of_the_commit_does_not_count_for_its_parts() {
    let mut bed = Bed::start("left-out").await;
    let parts = bed.two_parts().await;
    // Drive 1 holds both parts but has lost its copy of the upload record.
    let record = bed.staged(1).join("xl.meta");
    let kept = std::fs::read(&record).unwrap();
    std::fs::remove_file(&record).unwrap();
    bed.refused(&parts).await;
    std::fs::write(&record, kept).unwrap();
    bed.complete(&parts).await;
}

/// What the first drive reports for a part it was never sent.
async fn report_of_an_unsent_part(bed: &Bed) -> String {
    let drive = (bed.set.get_disks)()[0].clone().unwrap();
    let volume = bed.set.sys().multipart().to_string();
    let paths = vec!["upload/data/part.1.meta".to_string()];
    let mut reports = drive.read_parts(&Ctx::background(), volume, paths).await.unwrap();
    reports.remove(0).unwrap().error
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_without_the_multipart_volume_does_not_say_a_part_is_absent() {
    let bed = Bed::start("volume").await;
    assert_eq!(report_of_an_unsent_part(&bed).await, ObjectPartInfo::FILE_ABSENT);
    std::fs::remove_dir_all(bed.directories[0].join(".s3lite.sys/multipart")).unwrap();
    assert_ne!(report_of_an_unsent_part(&bed).await, ObjectPartInfo::FILE_ABSENT);
}

/// One upload of a content as an encrypting handler makes it: a stream of its own, under the nonce it drew.
fn sealed(plain: &[u8], key: &[u8]) -> Vec<u8> {
    let config = sio::Config { key: key.to_vec(), ..Default::default() };
    let mut stream: sio::DareReader<_> = sio::encrypt_reader(Cursor::new(plain.to_vec()), config).unwrap();
    let mut sealed = Vec::new();
    stream.read_to_end(&mut sealed).unwrap();
    sealed
}

fn opened(stored: Vec<u8>, key: &[u8]) -> std::io::Result<Vec<u8>> {
    let config = sio::Config { key: key.to_vec(), ..Default::default() };
    let mut stream: sio::DareReader<_> = sio::decrypt_reader(Cursor::new(stored), config).unwrap();
    let mut plain = Vec::new();
    stream.read_to_end(&mut plain).map(|_| plain)
}

// The retry has the same content and, at its hardest, the same ETag: only the time tells the two uploads apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_identical_retry_of_an_encrypted_part_stays_readable_when_a_drive_missed_it() {
    let key = uuid::Uuid::new_v4().simple().to_string().into_bytes(); // made for this run
    let plain = vec![7u8; 100_000];
    let options = ObjectOptions { preserve_e_tag: "d41d8cd98f00b204e9800998ecf8427e".into(), ..Default::default() };
    for missing in 0..DRIVES {
        let mut bed = Bed::start(&format!("retry-{missing}")).await;
        let (first, retry) = (sealed(&plain, &key), sealed(&plain, &key));
        assert_ne!(first, retry, "every upload of a part draws its own nonce");
        bed.put_with(DRIVES, 1, first, options.clone()).await;
        let part = bed.put_with(missing, 1, retry, options.clone()).await;
        bed.complete(&[part]).await;
        let read = opened(bed.read().await, &key);
        let read = read.unwrap_or_else(|error| panic!("drive {missing} missed the retry: {error}"));
        assert_eq!(read, plain, "drive {missing} missed the retry");
    }
}
