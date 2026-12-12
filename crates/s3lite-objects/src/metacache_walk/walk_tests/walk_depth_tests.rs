//! What a listing reads of a drive must grow with the number of directories, not with the square of the depth of a key.
use super::*;
use s3lite_xl_storage::host::OsCall;
use std::sync::atomic::{AtomicUsize, Ordering};

const DEPTH: usize = 24;

/// The host of the walk tests, counting the directory entries the drive reads.
struct CountingHost(DefaultXlStorageHost, Arc<AtomicUsize>);

#[async_trait::async_trait]
impl XlStorageHost for CountingHost {
    fn is_cicd(&self) -> bool {
        true
    }

    fn is_erasure_sd(&self) -> bool {
        true
    }

    fn trace(&self) -> TraceBus {
        self.0.trace()
    }

    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }

    fn os_fault(&self, call: OsCall, _path: &str) -> Option<std::io::Error> {
        if call == OsCall::ReadDirEntry {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
        None
    }

    async fn walk_dir(&self, disk: &XlStorage, ctx: &Ctx, options: WalkDirOptions, output: WalkDirWriter) -> anyhow::Result<()> {
        xl_storage_walk_dir(disk, ctx, options, output).await
    }
}

#[tokio::test]
async fn a_recursive_listing_reads_a_deep_key_once_per_level() {
    let (directory, _) = LocalDirectory::drive();
    let key = format!("{}obj", "level/".repeat(DEPTH));
    directory.write_object(&key);
    let reads = Arc::new(AtomicUsize::new(0));
    let mut endpoint = new_endpoint(directory.0.to_str().unwrap()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let host = Arc::new(CountingHost(DefaultXlStorageHost::new(), reads.clone()));
    let drive = new_xl_storage(endpoint, false, host, SysDirs::standard()).unwrap();
    reads.store(0, Ordering::SeqCst);

    let options = WalkDirOptions { bucket: BUCKET.to_string(), recursive: true, ..Default::default() };
    let listed = listing(&drive, options).await;

    assert_eq!(listed.last().map(|entry| entry.name.clone()), Some(key));
    let read = reads.load(Ordering::SeqCst);
    assert!(read <= 5 * DEPTH, "{read} directory entries read for one key {DEPTH} levels deep");
}
