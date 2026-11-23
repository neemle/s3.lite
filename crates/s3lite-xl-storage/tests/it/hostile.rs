//! Panic paths and hostile input: no call panics on odd volume or path names, bad sizes or offsets, nothing is ever
//! created
//! outside the drive, a panicking engine hook unwinds to the caller without damaging the drive.
use crate::common::{Drive, TestEnv, ctx, open_drive, open_drive_on};
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StorageAPI, StoragePath, VersionLoc};
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::{DeleteOptions, FileInfo};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::Ordering;

/// Runs an async call to completion on the current multi-thread runtime, turning a panic into `Err(message)`.
fn guarded<T>(fut: impl std::future::Future<Output = T>) -> Result<T, String> {
    catch_panic(|| tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(fut)))
}

const HOSTILE_BASE_NAMES: &[&str] = &[
    "",
    ".",
    "..",
    "/",
    "//",
    "../ESCAPE-MARKER",
    "a/../../ESCAPE-MARKER",
    "a/./b/../../../ESCAPE-MARKER",
    "\0",
    "a\0b",
    "bucket-a/\0/x",
    "ESCAPE-MARKER/..",
    "...",
    " ",
    "\u{202e}rtl",
    "a\\..\\..\\ESCAPE-MARKER",
    "%2e%2e/ESCAPE-MARKER",
    "\n",
    "con",
    "aux.txt",
    "-",
    "--",
    "~",
];

fn hostile_names() -> Vec<String> {
    let mut hostile: Vec<String> = HOSTILE_BASE_NAMES
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
    hostile.push("x".repeat(255));
    hostile.push("x".repeat(256));
    hostile.push("x".repeat(70_000));
    hostile.push(format!("{}/f", "d/".repeat(3000)));
    hostile
}

fn assert_nothing_escaped(drive: &Drive) {
    let parent = drive.dir.parent().unwrap();
    for dir in std::fs::read_dir(parent).unwrap().flatten() {
        let n = dir.file_name().to_string_lossy().to_string();
        assert!(!n.contains("ESCAPE-MARKER"), "{n} was created outside the drive");
    }
    assert!(!drive.dir.join("..").join("ESCAPE-MARKER").exists());
}

fn name_label(name: &str) -> String {
    if name.len() > 40 {
        format!("{}..({} bytes)", &name[..8], name.len())
    } else {
        format!("{name:?}")
    }
}

async fn probe_volume_calls(api: &dyn StorageAPI, name: &str) {
    let _ = api.make_vol(&ctx(), name.to_string()).await;
    let _ = api.stat_vol(&ctx(), name.to_string()).await;
    let _ = api.delete_vol(&ctx(), name.to_string(), true).await;
}

async fn probe_file_calls(api: &dyn StorageAPI, vol: &str, path: &str) {
    let _ = api
        .write_all(&ctx(), vol.to_string(), path.to_string(), b"x".to_vec())
        .await;
    let _ = api.read_all(&ctx(), vol.to_string(), path.to_string()).await;
    let _ = api
        .append_file(&ctx(), vol.to_string(), path.to_string(), b"y".to_vec())
        .await;
    let _ = api
        .list_dir(&ctx(), String::new(), StoragePath::new(vol.to_string(), path.to_string()), -1)
        .await;
    let _ = api
        .stat_info_file(&ctx(), vol.to_string(), path.to_string(), false)
        .await;
    let _ = api
        .delete(&ctx(), vol.to_string(), path.to_string(), DeleteOptions::default())
        .await;
}

async fn probe_rename_and_read_calls(api: &dyn StorageAPI, vol: &str, path: &str) {
    let mv = RenameMove {
        src: StoragePath::new(vol.to_string(), path.to_string()),
        dst: StoragePath::new("bucket-a", "dst"),
    };
    let _ = api.rename_file(&ctx(), mv).await;
    let loc = VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(vol.to_string(), path.to_string()),
        version_id: String::new(),
    };
    let _ = api.read_version(&ctx(), loc, ReadOptions::default()).await;
    let _ = api.read_xl(&ctx(), vol.to_string(), path.to_string(), true).await;
}

async fn probe_hostile_name(api: &dyn StorageAPI, name: &str) {
    probe_volume_calls(api, name).await;
    for (vol, path) in [(name, "p"), ("bucket-a", name)] {
        probe_file_calls(api, vol, path).await;
        probe_rename_and_read_calls(api, vol, path).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hostile_volume_and_path_names_never_panic_and_never_escape() {
    let drive = open_drive("hostile");
    drive.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    let api = drive.api();
    for name in hostile_names() {
        let label = name_label(&name);
        let test_guarded = guarded(probe_hostile_name(api, &name))
            .unwrap_or_else(|error| panic!("panic on name {label}: {error}"));
        let _ = test_guarded;
    }
    assert_nothing_escaped(&drive);
    assert!(
        drive.path("bucket-a").is_dir(),
        "the real volume survived the hostile deletes"
    );
}

async fn probe_odd_stream_ranges(api: &dyn StorageAPI) {
    for (off, len) in [
        (-1i64, 10i64),
        (0, -1),
        (-5, -5),
        (i64::MAX, 1),
        (0, i64::MAX),
        (101, 1),
        (100, 0),
        (i64::MIN, i64::MAX),
    ] {
        let _ = api
            .read_file_stream(&ctx(), StoragePath::new("bucket-a", "f"), off, len)
            .await;
    }
}

async fn probe_read_file_at(api: &dyn StorageAPI, offset: i64, buffer: &mut [u8]) {
    let _ = api
        .read_file(
            &ctx(),
            StoragePath::new("bucket-a", "f"),
            FileSlice { offset, buf: buffer },
            None,
        )
        .await;
}

async fn probe_odd_read_offsets(api: &dyn StorageAPI) {
    for off in [-1i64, i64::MAX, i64::MIN, 100, 101] {
        let mut buffer = vec![0u8; 10];
        probe_read_file_at(api, off, &mut buffer).await;
        let mut empty: Vec<u8> = Vec::new();
        probe_read_file_at(api, off, &mut empty).await;
    }
}

async fn probe_odd_create_sizes(api: &dyn StorageAPI) {
    for size in [-1i64, 0, i64::MAX, i64::MIN, 1 << 40] {
        let data = [1u8; 8];
        let mut rd = &data[..];
        let source = FileSource { size, reader: &mut rd };
        let _ = api
            .create_file(
                &ctx(),
                String::new(),
                StoragePath::new("bucket-a", format!("created-{size}")),
                source,
            )
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn odd_sizes_and_offsets_never_panic() {
    let drive = open_drive("sizes");
    let api = drive.api();
    api.make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    api.write_all(&ctx(), "bucket-a".into(), "f".into(), vec![1u8; 100])
        .await
        .unwrap();

    let test_guarded = guarded(async {
        probe_odd_stream_ranges(api).await;
        probe_odd_read_offsets(api).await;
        probe_odd_create_sizes(api).await;
    });
    test_guarded.unwrap_or_else(|error| panic!("panic on an odd size or offset: {error}"));
    assert_eq!(
        api.read_all(&ctx(), "bucket-a".into(), "f".into()).await.unwrap(),
        vec![1u8; 100],
        "the file survived"
    );
}

fn garbage_version_info() -> FileInfo {
    let mut bad = FileInfo::default();
    bad.volume = "bucket-a".into();
    bad.name = "obj".into();
    bad.version_id = "not-a-uuid".into();
    bad.data_dir = "also-not-a-uuid".into();
    bad.size = -5;
    bad
}

fn negative_part_info() -> FileInfo {
    let mut neg = FileInfo::default();
    neg.volume = "bucket-a".into();
    neg.name = "obj".into();
    neg.parts = vec![s3lite_types::cmd::ObjectPartInfo {
        number: 1,
        size: -1,
        actual_size: -1,
        ..Default::default()
    }];
    neg
}

async fn probe_negative_part_info(api: &dyn StorageAPI) {
    let neg = negative_part_info();
    let check_parts = api
        .check_parts(&ctx(), "bucket-a".into(), "obj".into(), neg.clone())
        .await;
    assert!(check_parts.is_err(), "a negative part size is refused as corrupt metadata");
    let verify_file = api.verify_file(&ctx(), "bucket-a".into(), "obj".into(), neg).await;
    assert!(verify_file.is_err());
}

async fn probe_garbage_metadata(api: &dyn StorageAPI, bad: &FileInfo) {
    let w = api
        .write_metadata(&ctx(), String::new(), StoragePath::new("bucket-a", "obj"), bad.clone())
        .await;
    assert!(w.is_err(), "a version id that is not a uuid cannot be written");
    probe_negative_part_info(api).await;
    let _ = api
        .read_parts(
            &ctx(),
            "bucket-a".into(),
            vec!["../x".into(), String::new(), "nope/part.1.meta".into()],
        )
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn garbage_metadata_inputs_never_panic() {
    let drive = open_drive("garbagemeta");
    let api = drive.api();
    api.make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    let bad = garbage_version_info();
    let test_guarded = guarded(probe_garbage_metadata(api, &bad));
    test_guarded.unwrap_or_else(|error| panic!("panic on garbage metadata: {error}"));
    assert!(
        !drive.path("bucket-a/obj").exists(),
        "a refused write leaves nothing behind"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_scanner_hook_unwinds_to_the_caller_and_keeps_the_scan_count_balanced() {
    // A host of its own: the panic flag of the shared host would make every scan of every parallel test panic.
    let environment = TestEnv::new();
    let drive = open_drive_on(&environment, "panicscan");
    environment.panic_in_scanner.store(true, Ordering::SeqCst);
    let test_guarded = guarded(async {
        drive.xl.ns_scanner(
            &ctx(),
            s3lite_xl_storage::host::NsScanRequest {
                cache: Default::default(),
                updates: None,
                scan_mode: Default::default(),
                we_sleep: std::sync::Arc::new(|| false),
            },
        )
        .await
    });
    environment.panic_in_scanner.store(false, Ordering::SeqCst);
    assert_eq!(test_guarded.unwrap_err(), "scanner boom");
    assert_eq!(drive.xl.scanning.load(Ordering::SeqCst), 0);
    drive.api()
        .make_vol(&ctx(), "bucket-a".into())
        .await
        .expect("the drive is still usable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_walker_hook_unwinds_to_the_caller_and_leaves_the_drive_usable() {
    let environment = TestEnv::new();
    let drive = open_drive_on(&environment, "panicwalk");
    drive.api().make_vol(&ctx(), "bucket-a".into()).await.unwrap();
    environment.panic_in_walker.store(true, Ordering::SeqCst);
    let test_guarded = guarded(async {
        drive.xl.walk_dir(&ctx(), WalkDirOptions::default(), Box::new(tokio::io::sink()))
            .await
    });
    environment.panic_in_walker.store(false, Ordering::SeqCst);
    assert_eq!(test_guarded.unwrap_err(), "walker boom");
    drive.api()
        .write_all(&ctx(), "bucket-a".into(), "f".into(), b"ok".to_vec())
        .await
        .expect("the drive is still usable");
}
