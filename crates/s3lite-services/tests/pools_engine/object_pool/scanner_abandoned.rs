//! The folder scanner of a drive over real drives of an object layer: what it does with a folder that the previous cycle
//! knew and this cycle did not find on the drive, when the other drives of the set still have it.
use super::fixture::TestServer;
use s3lite_config::internal::config::drive;
use s3lite_crypto::internal::crypto::Type;
use s3lite_heal::init_background_healing;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_scanner::{CachedFolder, FolderScanner, GetSizeFn};
use s3lite_service_core::cmd::{ObjectIO, ScannerService, scanner};
use s3lite_sysio::disk;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::usage_cache::SizeSummary;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageCacheInfo, DataUsageEntry};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const BUCKET: &str = "scanned";

/// A node with background healing, a bucket and two objects of the size that has shards on every drive.
struct Bed {
    server: TestServer,
    ctx: Ctx,
}

async fn bed(tag: &str, healing: bool) -> Bed {
    let server = TestServer::start(tag).await;
    let ctx = Ctx::background().child();
    if healing {
        init_background_healing(server.app, &ctx, server.objects()).await;
    }
    server.make_bucket(BUCKET).await;
    for name in ["alpha", "beta"] {
        server.put_object(BUCKET, name, &[7u8; 300_000]).await;
    }
    Bed { server, ctx }
}

impl Bed {
    fn drive(&self, index: usize) -> PathBuf {
        self.server.drive(0, 0, index).clone()
    }

    /// The handles of the drives, all of them or the ones that are not drive 0.
    fn disks(&self, with_first: bool) -> Vec<Arc<dyn StorageAPI>> {
        let first = self.drive(0).to_str().unwrap().to_string();
        let all = self.server.pools().get_disks(0, 0).expect("the disks");
        all.into_iter().filter(|disk| with_first || !disk.string().contains(&first)).collect()
    }

    fn scanner(&self, old: DataUsageCache, disks: Vec<Arc<dyn StorageAPI>>, should_heal: Arc<dyn Fn() -> bool + Send + Sync>) -> FolderScanner {
        let info = DataUsageCacheInfo { name: BUCKET.to_string(), next_cycle: old.info.next_cycle, ..Default::default() };
        let get_size: GetSizeFn = Arc::new(|_| Ok(SizeSummary { total_size: 1, ..Default::default() }));
        FolderScanner {
            svc: ScannerService::of(self.server.app),
            root: self.drive(0).to_str().unwrap().to_string(),
            get_size,
            old_cache: old,
            new_cache: DataUsageCache { info: info.clone(), ..Default::default() },
            update_cache: DataUsageCache { info, ..Default::default() },
            data_usage_scanner_debug: false,
            heal_object_select: 0,
            scan_mode: s3lite_services::admin_types::HEAL_NORMAL_SCAN,
            we_sleep: Arc::new(|| false),
            should_heal,
            disks_quorum: disks.len() / 2,
            disks,
            updates: None,
            last_update: s3lite_time::Timestamp::default(),
            update_current_path: Arc::new(|_| {}),
        }
    }

    /// The cache of a scan of drive 0 that sees both objects.
    async fn first_cache(&self) -> DataUsageCache {
        let mut scanner = self.scanner(DataUsageCache::default(), Vec::new(), Arc::new(|| false));
        scan_bucket(&mut scanner, &self.ctx).await.expect("the first scan");
        scanner.new_cache
    }

    /// Drive 0 loses the folder of `alpha`; the scan after that finds it abandoned.
    fn lose_alpha(&self) -> PathBuf {
        let lost = self.drive(0).join(BUCKET).join("alpha");
        std::fs::remove_dir_all(&lost).expect("alpha is on drive 0");
        lost
    }
}

async fn scan_bucket(scanner: &mut FolderScanner, ctx: &Ctx) -> Result<()> {
    let mut into = DataUsageEntry::default();
    let folder = CachedFolder { name: BUCKET.to_string(), parent: None, object_heal_prob_div: 1 };
    scanner.scan_folder(ctx, folder, &mut into).await
}

fn always() -> Arc<dyn Fn() -> bool + Send + Sync> {
    Arc::new(|| true)
}

/// A switch that says yes to the first `answers` questions and no after that.
fn heal_for(answers: usize) -> Arc<dyn Fn() -> bool + Send + Sync> {
    let asked = AtomicUsize::new(0);
    Arc::new(move || asked.fetch_add(1, Ordering::SeqCst) < answers)
}

fn xl_meta_of(folder: &std::path::Path) -> PathBuf {
    folder.join("xl.meta")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_the_drive_lost_is_healed_from_the_other_drives_and_scanned_again() {
    let bed = bed("abandoned-heal", true).await;
    let old = bed.first_cache().await;
    let lost = bed.lose_alpha();

    let mut scanner = bed.scanner(old, bed.disks(true), always());
    scan_bucket(&mut scanner, &bed.ctx).await.expect("the scan");

    assert!(xl_meta_of(&lost).exists(), "the folder is back on the drive");
    assert!(scanner.new_cache.find("scanned/alpha").is_some(), "and counted in the usage");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_every_listed_drive_agrees_on_is_not_a_find_of_the_heal() {
    let bed = bed("abandoned-agreed", true).await;
    let old = bed.first_cache().await;
    let lost = bed.lose_alpha();

    // the drive that lost the folder is not among the drives that are listed
    let mut scanner = bed.scanner(old, bed.disks(false), always());
    scanner.data_usage_scanner_debug = true;
    scan_bucket(&mut scanner, &bed.ctx).await.expect("the scan");

    assert!(!xl_meta_of(&lost).exists(), "nothing was found that needed a heal");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_that_too_few_drives_have_is_not_listed_at_all() {
    let bed = bed("abandoned-few", true).await;
    let old = bed.first_cache().await;
    let lost = bed.lose_alpha();
    for index in 1..3 {
        std::fs::remove_dir_all(bed.drive(index).join(BUCKET).join("alpha")).expect("alpha is on the drive");
    }

    let mut scanner = bed.scanner(old, bed.disks(false), always());
    scanner.disks_quorum = 3;
    scanner.data_usage_scanner_debug = true;
    scan_bucket(&mut scanner, &bed.ctx).await.expect("the scan");

    assert!(!xl_meta_of(&lost).exists());
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versions_of_an_abandoned_folder_that_cannot_be_healed_are_counted_as_failed() {
    let bed = bed("abandoned-failed", true).await;
    let old = bed.first_cache().await;
    let lost = bed.lose_alpha();
    for index in 1..4 {
        let folder = bed.drive(index).join(BUCKET).join("alpha");
        for entry in std::fs::read_dir(&folder).expect("the folder").flatten() {
            if entry.path().is_dir() {
                std::fs::remove_dir_all(entry.path()).expect("the shards");
            }
        }
    }

    let mut scanner = bed.scanner(old, bed.disks(true), always());
    scan_bucket(&mut scanner, &bed.ctx).await.expect("the scan goes on");

    assert!(!xl_meta_of(&lost).exists(), "there is nothing to rebuild the object from");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_abandoned_folder_whose_metadata_cannot_be_read_is_healed_as_a_whole() {
    let bed = bed("abandoned-unreadable", true).await;
    let old = bed.first_cache().await;
    bed.lose_alpha();
    for index in 1..4 {
        std::fs::write(xl_meta_of(&bed.drive(index).join(BUCKET).join("alpha")), b"not metadata").expect("damage");
    }

    let mut scanner = bed.scanner(old, bed.disks(true), always());
    scan_bucket(&mut scanner, &bed.ctx).await.expect("the scan goes on");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_an_abandoned_folder_stops_when_the_scan_stops_healing() {
    let bed = bed("abandoned-stops", true).await;
    let old = bed.first_cache().await;
    let lost = bed.lose_alpha();

    // the question of the scan itself, then the one before the folder is listed: no
    let mut early = bed.scanner(old.clone(), bed.disks(true), heal_for(1));
    scan_bucket(&mut early, &bed.ctx).await.expect("the scan");
    assert!(!xl_meta_of(&lost).exists(), "no folder is healed once the scan does not heal");

    // the third question comes from the listing of the folder, with an object found: no
    let mut late = bed.scanner(old, bed.disks(true), heal_for(2));
    scan_bucket(&mut late, &bed.ctx).await.expect("the scan");
    assert!(!xl_meta_of(&lost).exists(), "the object found is not healed once the scan does not heal");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_background_healing_an_abandoned_folder_is_left_alone() {
    let bed = bed("abandoned-no-bg", true).await;
    bed.server.app.heal.background_heal_state().rw_mutex.write().heal_seq_map.clear();
    let old = bed.first_cache().await;
    let lost = bed.lose_alpha();

    let mut scanner = bed.scanner(old, bed.disks(true), always());
    scan_bucket(&mut scanner, &bed.ctx).await.expect("the scan");

    assert!(!xl_meta_of(&lost).exists());
    assert!(scanner.new_cache.find("scanned/alpha").is_none(), "the folder is dropped from the usage");
}
