use super::*;
use s3lite_xl_storage::host::OsCall;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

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
            self.1.fetch_add(1, Ordering::Relaxed);
        }
        None
    }
    async fn walk_dir(&self, disk: &XlStorage, ctx: &Ctx, options: WalkDirOptions, output: WalkDirWriter) -> anyhow::Result<()> {
        xl_storage_walk_dir(disk, ctx, options, output).await
    }
}

async fn measure(label: &str, keys: Vec<String>) {
    let (directory, _) = LocalDirectory::drive();
    for key in &keys {
        directory.write_object(key);
    }
    let reads = Arc::new(AtomicUsize::new(0));
    let mut endpoint = new_endpoint(directory.0.to_str().unwrap()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let host = Arc::new(CountingHost(DefaultXlStorageHost::new(), reads.clone()));
    let drive = new_xl_storage(endpoint, false, host, SysDirs::standard()).unwrap();
    for recursive in [true, false] {
        let mut best = u128::MAX;
        let mut listed = 0;
        let mut read = 0;
        for _ in 0..7 {
            reads.store(0, Ordering::Relaxed);
            let options = WalkDirOptions { bucket: BUCKET.to_string(), recursive, ..Default::default() };
            let start = Instant::now();
            listed = listing(&drive, options).await.len();
            best = best.min(start.elapsed().as_micros());
            read = reads.load(Ordering::Relaxed);
        }
        println!("MEASURE {label} recursive={recursive} listed={listed} dir_entries_read={read} best_us={best}");
    }
}

#[tokio::test]
async fn measure_listing_cost() {
    measure("flat_2000_keys", (0..2000).map(|i| format!("p/obj{i}")).collect()).await;
    measure("500_chains_depth8", (0..500).map(|i| format!("k{i}/b/c/d/e/f/g/obj")).collect()).await;
    measure("one_key_depth64", vec![format!("{}obj", "l/".repeat(64))]).await;
}
