//! The listing of one erasure set: which drives it asks (all of a small set, some of a large one with the others kept as
//! a fallback) and what it does when no drive is left.
use crate::drive_set::DriveSet;
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_pool_listing::metacache_server_pool::ErasureServerPoolsMetacacheServerPool1;
use s3lite_pools::{ErasureObjects, ObjectLayerDeps, RootXlStorageHost};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{AppState, BucketMetadataStore, ObjectIO, host, new_ns_lock};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, PoolListing, RemoteTargetAdministration};
use s3lite_sysio::disk;
use s3lite_types::cmd::{endpoint, new_file_info};
use s3lite_types::cmd::endpoint::new_endpoint;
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
use crate::support::reader_of;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::XlStorageHost;
use std::path::PathBuf;
use std::sync::Arc;

const BUCKET: &str = "bkt";

struct Wide {
    set: Arc<ErasureObjects>,
    directories: Vec<PathBuf>,
}

impl Drop for Wide {
    fn drop(&mut self) {
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

/// The format file of the drive `index` of a set of `count`.
fn format_of(index: usize, count: usize) -> String {
    let ids: Vec<String> = (0..count).map(|drive| format!("\"disk-{drive}\"")).collect();
    format!(
        "{{\"version\":\"1\",\"format\":\"xl\",\"id\":\"deployment-1\",\"xl\":{{\"version\":\"3\",\"this\":\"disk-{index}\",\"sets\":[[{}]],\"distributionAlgo\":\"SIPMOD+PARITY\"}}}}",
        ids.join(",")
    )
}

/// One formatted drive of a set of `count` on the directory, with the volumes of the test made.
async fn formatted_drive(app: &'static AppState, directory: &std::path::Path, (index, count): (usize, usize), sys_dirs: &SysDirs) -> Arc<dyn StorageAPI> {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys").join("format.json"), format_of(index, count)).unwrap();
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).expect("local endpoint");
    endpoint.pool_idx = 0;
    endpoint.set_idx = 0;
    endpoint.disk_idx = index as i64;
    let host: Arc<dyn XlStorageHost> = Arc::new(RootXlStorageHost::of(app));
    let disk = new_xl_storage_disk_id_check(new_xl_storage(endpoint, false, host, sys_dirs.clone()).expect("a drive"), false);
    disk.set_disk_id(&format!("disk-{index}"));
    for volume in [BUCKET, ".minio.sys/multipart", ".minio.sys/tmp"] {
        let _ = disk.make_vol(&Ctx::background(), volume.to_string()).await;
    }
    disk
}

/// A set of `count` formatted drives (half of them parity) on temporary directories; the bucket exists.
async fn wide_set(tag: &str, count: usize) -> Wide {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let sys_dirs = SysDirs::new(".minio.sys").unwrap();
    // the host of the drives of a node: it walks the directories of a drive for a listing
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.rt.is_cicd.store(true, std::sync::atomic::Ordering::SeqCst);
    let (mut directories, mut drives): (Vec<PathBuf>, Vec<Option<Arc<dyn StorageAPI>>>) = (Vec::new(), Vec::new());
    for index in 0..count {
        let directory = std::env::temp_dir().join(format!("s3lite-wide-{tag}-{}-{nanos}-{index}", std::process::id()));
        drives.push(Some(formatted_drive(app, &directory, (index, count), &sys_dirs).await));
        directories.push(directory);
    }
    let set = ErasureObjects {
        set_drive_count: count,
        default_parity_count: count / 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || drives.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone_with(sys_dirs),
    };
    Wide { set: Arc::new(set), directories }
}

async fn listed_by(set: &Arc<ErasureObjects>, ask_disks: &str, versioned: bool) -> (Vec<String>, Result<()>) {
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<MetaCacheEntry>(100);
    let options = ListPathOptions { bucket: BUCKET.to_string(), recursive: true, ask_disks: ask_disks.to_string(), versioned, limit: 100, ..Default::default() };
    let outcome = set.list_path(&Ctx::background(), options, &sender).await;
    drop(sender);
    let mut names = Vec::new();
    while let Some(entry) = receiver.recv().await {
        names.push(entry.name);
    }
    (names, outcome)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_set_of_eight_drives_lists_the_same_objects_whichever_number_of_drives_it_asks() {
    let wide = wide_set("ask", 8).await;
    let modified = s3lite_time::Timestamp::now();
    for name in ["a", "b", "c"] {
        // the same empty object on every drive of the set
        let mut file_info = new_file_info(&format!("{BUCKET}/{name}"), 4, 4);
        (file_info.volume, file_info.name, file_info.mod_time, file_info.fresh) = (BUCKET.to_string(), name.to_string(), modified, true);
        for disk in (wide.set.get_disks)().into_iter().flatten() {
            disk.write_metadata(&Ctx::background(), String::new(), StoragePath::new(BUCKET, name), file_info.clone()).await.expect("metadata");
        }
    }
    for ask in ["strict", "optimal", "reduced", "disk", "auto"] {
        let (names, outcome) = listed_by(&wide.set, ask, false).await;
        assert!(outcome.is_ok() || s3lite_errkit::is_stream_end(outcome.as_ref().unwrap_err()), "{ask}: {outcome:?}");
        assert_eq!(names, ["a", "b", "c"], "list_quorum={ask}: the drives that are not asked are the fallback of the ones that are");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listing_of_a_set_without_a_single_drive_online_does_not_list_anything() {
    let set = DriveSet::start("lg-set-none").await;
    set.set.put_object(BUCKET, "obj", &mut reader_of(b"data"), ObjectOptions::default()).await.expect("object");
    for drive in &set.drives {
        drive.go_offline();
    }
    let (names, outcome) = listed_by(&set.set, "auto", false).await;
    assert!(names.is_empty(), "{names:?}");
    assert!(outcome.is_err() || names.is_empty(), "{outcome:?}");
}
