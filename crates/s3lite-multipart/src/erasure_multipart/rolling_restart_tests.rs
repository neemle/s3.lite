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
use std::sync::Arc;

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

    async fn read(&self) -> Vec<u8> {
        let (object, headers) = (ObjectRef::new(BUCKET, OBJECT), http::HeaderMap::new());
        let mut reader =
            self.set.get_object_n_info(object, None, &headers, ObjectOptions::default()).await.unwrap();
        let body = s3lite_rt::io::read_all(&mut reader).await.unwrap();
        let _ = reader.close();
        body
    }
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
