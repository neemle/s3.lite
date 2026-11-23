//! The host contract: every drive keeps the host it was opened with, the sinks the drive writes to, and the engine
//! hooks it calls.
use crate::common::{
    Drive, DrivePosition, TestEnv, ctx, endpoint, env, format_json, host, open_at, open_drive,
    open_drive_on, open_formatted, open_formatted_on, sys,
};
use s3lite_ports::ports::storage::StorageAPI;
use async_trait::async_trait;
use s3lite_admin_types as admin_types;
use s3lite_ports::ports::storage::{NSScannerOpts, StoragePath};
use s3lite_types::cmd::{new_file_info, StorageError as SE};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// A host that only differs from the defaults by the node name it reports (and CI mode, so the temporary directory
/// may sit on the root disk).
struct Named(DefaultXlStorageHost, &'static str);
#[async_trait]
impl XlStorageHost for Named {
    fn is_cicd(&self) -> bool {
        true
    }
    fn local_node_name(&self) -> String {
        self.1.to_string()
    }
    fn trace(&self) -> s3lite_xl_storage::host::TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &s3lite_xl_storage::cmd::OsMetrics {
        self.0.os_metrics()
    }
}

fn drive_of(host: Arc<dyn XlStorageHost>, tag: &str) -> Drive {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-it-host-{}-{}", tag, std::process::id()));
    let xl = s3lite_xl_storage::cmd::new_xl_storage(endpoint(&directory, 0, 0, 0), false, host, sys()).expect("newXLStorage");
    let disk = s3lite_xl_storage::cmd::new_xl_storage_disk_id_check(xl.clone(), false);
    Drive { dir: directory, xl, disk }
}

fn os_ops(named: &Named) -> u64 {
    named.os_metrics().report().life_time_ops.map_or(0, |operations| operations.values().sum())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_drive_keeps_the_host_it_was_opened_with() {
    let first = Arc::new(Named(DefaultXlStorageHost::new(), "node-a"));
    let second = Arc::new(Named(DefaultXlStorageHost::new(), "node-b"));
    assert_eq!((os_ops(&first), os_ops(&second)), (0, 0));

    let da = drive_of(first.clone(), "a");
    assert_eq!(da.xl.host.local_node_name(), "node-a");
    assert!(os_ops(&first) > 0, "opening a drive makes its system volumes: counted by its own host");
    assert_eq!(os_ops(&second), 0, "the counters of host b did not move");

    let db = drive_of(second.clone(), "b");
    assert_eq!(db.xl.host.local_node_name(), "node-b");
    assert!(os_ops(&second) > 0);
    assert!(!Arc::ptr_eq(&first.trace(), &second.trace()), "one bus per host");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn storage_calls_publish_trace_events_with_the_node_name_of_the_environment() {
    let env = TestEnv::new();
    let drive = open_drive_on(&env, "trace");
    let (sender, mut receiver) = mpsc::channel::<admin_types::TraceInfo>(64);
    let done = CancellationToken::new();
    env.bus
        .subscribe(admin_types::TRACE_STORAGE, sender, done.clone(), None)
        .unwrap();

    // The bus belongs to this test alone: no other test's storage calls can fill the channel (a full channel drops events).
    drive.api().make_vol(&ctx(), "trace-vol".into()).await.unwrap();
    drive.api()
        .write_all(&ctx(), "trace-vol".into(), "f".into(), b"abc".to_vec())
        .await
        .unwrap();

    let mut funcs = Vec::new();
    while !(funcs.contains(&"storage.MakeVol".to_string()) && funcs.contains(&"storage.WriteAll".to_string())) {
        let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(10), receiver.recv()).await else {
            break;
        };
        if !ev.path.contains("trace-vol") {
            continue;
        }
        assert_eq!(ev.node_name, "node-1");
        assert_eq!(ev.trace_type, admin_types::TRACE_STORAGE);
        funcs.push(ev.func_name);
    }
    done.cancel();
    assert!(funcs.contains(&"storage.MakeVol".to_string()), "{funcs:?}");
    assert!(funcs.contains(&"storage.WriteAll".to_string()), "{funcs:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn os_calls_publish_os_trace_events_only_while_somebody_listens() {
    let env = TestEnv::new();
    let drive = open_drive_on(&env, "ostrace");
    assert_eq!(
        env.bus.num_subscribers(admin_types::TRACE_OS),
        0,
        "nobody listens: no event is built"
    );
    let (sender, mut receiver) = mpsc::channel::<admin_types::TraceInfo>(4096);
    let done = CancellationToken::new();
    env.bus.subscribe(admin_types::TRACE_OS, sender, done.clone(), None).unwrap();
    drive.api().make_vol(&ctx(), "bucket-os".into()).await.unwrap();
    let mut mine = None;
    while let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(10), receiver.recv()).await {
        if ev.path.contains("bucket-os") {
            mine = Some(ev);
            break;
        }
    }
    done.cancel();
    let ev = mine.expect("an os event for this drive");
    assert!(ev.func_name.starts_with("os."), "{}", ev.func_name);
    assert_eq!(ev.trace_type, admin_types::TRACE_OS);
    assert_eq!(ev.node_name, "node-1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_calls_the_format_and_cleanup_hooks_with_the_drive_path() {
    let test_env = env();
    let formatted = open_formatted(
        "hooks",
        &format_json("disk-a", &[&["disk-a"]], "SIPMOD+PARITY"),
        0,
        0,
        0,
    )
    .unwrap();
    let path = formatted.dir.to_str().unwrap().to_string();
    assert!(
        test_env.migrations.lock().unwrap().contains(&path),
        "format.json is read through the migration hook"
    );
    assert!(
        !test_env.cleanups.lock().unwrap().contains(&path),
        "no cleanup without the clean-up flag"
    );

    let dir2 = std::env::temp_dir().join(format!("s3lite-xl-it-cleanup-{}", std::process::id()));
    let d2 = open_at(dir2, 0, 0, 0, true);
    assert!(
        test_env.cleanups
            .lock()
            .unwrap()
            .contains(&d2.dir.to_str().unwrap().to_string()),
        "cleanup hook ran for the drive"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_scanner_hook_runs_through_the_wrapper_and_the_updates_channel_is_released() {
    let env = TestEnv::new();
    let drive = open_drive_on(&env, "scanhook");
    let (sender, mut receiver) = mpsc::channel(4);
    let options = NSScannerOpts {
        updates: Some(sender),
        scan_mode: admin_types::HealScanMode::default(),
        should_sleep: Box::new(|| false),
    };
    drive.api()
        .ns_scanner(&ctx(), DataUsageCache::default(), options)
        .await
        .unwrap();
    assert_eq!(env.scans.load(Ordering::SeqCst), 1, "this host's hook ran once");
    assert!(receiver.recv().await.is_none(), "the sender is dropped when the scan is over");
    assert_eq!(drive.xl.scanning.load(Ordering::SeqCst), 0, "no scan is running any more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_scan_never_reaches_the_hook_and_still_releases_the_channel() {
    let env = TestEnv::new();
    let drive = open_drive_on(&env, "scancancel");
    let test_ctx = ctx().child();
    test_ctx.cancel();
    let (sender, mut receiver) = mpsc::channel(4);
    let options = NSScannerOpts {
        updates: Some(sender),
        scan_mode: admin_types::HealScanMode::default(),
        should_sleep: Box::new(|| false),
    };
    let error = drive
        .api()
        .ns_scanner(&test_ctx, DataUsageCache::default(), options)
        .await
        .unwrap_err();
    assert!(!error.to_string().is_empty());
    assert_eq!(env.scans.load(Ordering::SeqCst), 0, "the hook was not called");
    assert!(receiver.recv().await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_walker_hook_runs_through_the_wrapper_after_the_disk_id_check() {
    let env = TestEnv::new();
    let formatted_on = open_formatted_on(
        &env,
        "walkhook",
        &format_json("disk-a", &[&["disk-a"]], "SIPMOD+PARITY"),
        DrivePosition { pool: 0, set: 0, disk: 0 },
    )
    .unwrap();
    formatted_on.disk.set_disk_id("disk-a");
    let mut sink = tokio::io::sink();
    let mut options = WalkDirOptions::default();
    options.bucket = "bucket-a".into();
    options.disk_id = "disk-a".into();
    formatted_on.api().walk_dir(&ctx(), options.clone(), &mut sink).await.unwrap();
    assert_eq!(env.walks.load(Ordering::SeqCst), 1);

    options.disk_id = "some-other-disk".into();
    let error = formatted_on.api().walk_dir(&ctx(), options, &mut sink).await.unwrap_err();
    assert!(error.to_string().contains("does not match"), "{error:#}");
    assert_eq!(
        env.walks.load(Ordering::SeqCst),
        1,
        "a wrong disk ID is refused before the walker runs"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inline_data_is_copied_into_a_clean_buffer_from_the_environment_pool() {
    // The test environment hands out a buffer whose first byte is stale (0xAB): the object must not pick it up.
    let drive = open_drive("inline");
    drive.api().make_vol(&ctx(), "bucket-a".into()).await.unwrap();
    let file_info = inline_file_info();
    let mv = s3lite_ports::ports::storage::RenameMove {
        src: StoragePath::new(".minio.sys/tmp", "stage-inline"),
        dst: StoragePath::new("bucket-a", "small"),
    };
    drive.api().rename_data(&ctx(), mv, file_info, Default::default()).await.unwrap();
    assert_inline_data_reads_back(&drive).await;
    let _ = SE::FileNotFound;
}

/// A five byte object kept inline in the metadata of `bucket-a/small`.
fn inline_file_info() -> s3lite_types::cmd::FileInfo {
    let mut file_info = new_file_info("small", 2, 2);
    file_info.volume = "bucket-a".into();
    file_info.name = "small".into();
    file_info.data_dir = uuid::Uuid::new_v4().to_string();
    file_info.size = 5;
    file_info.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    file_info.erasure.index = 1;
    file_info.parts = vec![s3lite_types::cmd::ObjectPartInfo {
        number: 1,
        size: 5,
        actual_size: 5,
        ..Default::default()
    }];
    file_info.set_inline_data();
    file_info.data = Some(vec![5, 4, 3, 2, 1]);
    file_info
}

async fn assert_inline_data_reads_back(drive: &Drive) {
    let loc = s3lite_ports::ports::storage::VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new("bucket-a", "small"),
        version_id: String::new(),
    };
    let got = drive
        .api()
        .read_version(
            &ctx(),
            loc,
            ReadOptions {
                read_data: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(got.data.unwrap(), vec![5, 4, 3, 2, 1]);
}
