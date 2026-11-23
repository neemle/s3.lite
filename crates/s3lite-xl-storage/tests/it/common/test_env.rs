use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::{Arc, LazyLock, Mutex};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{Endpoint, new_endpoint};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::cmd::{OsMetrics, XlStorage, XlStorageDiskIDCheck, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The host of every drive of this binary: CI mode (the temporary directory may sit on the root disk), a node
/// name, one shared trace bus and recording engine hooks.
pub struct TestEnv {
    pub bus: TraceBus,
    pub os: OsMetrics,
    pub scans: AtomicUsize,
    pub walks: AtomicUsize,
    pub migrations: Mutex<Vec<String>>,
    pub cleanups: Mutex<Vec<String>>,
    pub panic_in_scanner: AtomicBool,
    pub panic_in_walker: AtomicBool,
}

#[async_trait]
impl XlStorageHost for TestEnv {
    fn is_cicd(&self) -> bool {
        true
    }
    fn local_node_name(&self) -> String {
        "node-1".to_string()
    }
    fn trace(&self) -> TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        let mut buffer = Vec::with_capacity(cap.max(64));
        buffer.push(0xAB); // a recycled pool buffer may hold stale bytes; callers must clear it
        buffer
    }
    async fn ns_scanner(
        &self,
        disk: &Arc<XlStorage>,
        _ctx: &Ctx,
        request: NsScanRequest,
    ) -> anyhow::Result<DataUsageCache> {
        self.scans.fetch_add(1, Ordering::SeqCst);
        if self.panic_in_scanner.load(Ordering::SeqCst) {
            panic!("scanner boom");
        }
        // The scan count of the drive is visible to the hook while it runs.
        assert_eq!(
            disk.scanning.load(Ordering::SeqCst),
            1,
            "the drive counts a scan in progress while the hook runs"
        );
        drop(request.updates);
        Ok(request.cache)
    }
    async fn walk_dir(&self, _: &XlStorage, _: &Ctx, _opts: WalkDirOptions, wr: WalkDirWriter) -> anyhow::Result<()> {
        self.walks.fetch_add(1, Ordering::SeqCst);
        if self.panic_in_walker.load(Ordering::SeqCst) {
            panic!("walker boom");
        }
        drop(wr);
        Ok(())
    }
    fn format_migrate(&self, export: &str, sys_dirs: &SysDirs) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        self.migrations.lock().unwrap().push(export.to_string());
        let path = Path::new(export).join(sys_dirs.meta()).join("format.json");
        let data = std::fs::read(&path)?;
        Ok((data, std::fs::metadata(&path)?))
    }
    fn cleanup_tmp(&self, disk_path: &str, _sys: &SysDirs) {
        self.cleanups.lock().unwrap().push(disk_path.to_string());
    }
}

impl TestEnv {
/// A host of its own. A test that counts hook calls, listens on the trace bus or flips the panic flags needs one:
    /// the counters, the bus and the flags of [`TEST_ENV`] are shared by every test running in parallel.
    pub fn new() -> Arc<TestEnv> {
        Arc::new(TestEnv {
            bus: s3lite_kernel::domain::kernel::pubsub::new(8),
            os: OsMetrics::default(),
            scans: AtomicUsize::new(0),
            walks: AtomicUsize::new(0),
            migrations: Mutex::new(Vec::new()),
            cleanups: Mutex::new(Vec::new()),
            panic_in_scanner: AtomicBool::new(false),
            panic_in_walker: AtomicBool::new(false),
        })
    }
}
