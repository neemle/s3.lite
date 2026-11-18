//! Panic paths and hostile input: no call panics on odd volume or path names, bad sizes or offsets, nothing is ever
//! created
//! outside the drive, a panicking engine hook unwinds to the caller without damaging the drive.
use crate::common::*;
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::{DeleteOptions, FileInfo};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::atomic::Ordering;

/// Runs an async call to completion on the current multi-thread runtime, turning a panic into `Err(message)`.
fn guarded<T>(fut: impl std::future::Future<Output = T>) -> Result<T, String> {
    catch_panic(|| tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(fut)))
}

fn hostile_names() -> Vec<String> {
    let mut v: Vec<String> = [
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
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect();
    v.push("x".repeat(255));
    v.push("x".repeat(256));
    v.push("x".repeat(70_000));
    v.push(format!("{}/f", "d/".repeat(3000)));
    v
}

fn assert_nothing_escaped(d: &Drive) {
    let parent = d.dir.parent().unwrap();
    for e in std::fs::read_dir(parent).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        assert!(!n.contains("ESCAPE-MARKER"), "{n} was created outside the drive");
    }
    assert!(!d.dir.join("..").join("ESCAPE-MARKER").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hostile_volume_and_path_names_never_panic_and_never_escape() {
    let d = open_drive("hostile");
    d.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    let api = d.api();
    for name in hostile_names() {
        let label = if name.len() > 40 {
            format!("{}..({} bytes)", &name[..8], name.len())
        } else {
            format!("{name:?}")
        };
        let r = guarded(async {
            let _ = api.make_vol(&ctx(), name.clone()).await;
            let _ = api.stat_vol(&ctx(), name.clone()).await;
            let _ = api.delete_vol(&ctx(), name.clone(), true).await;
            for (vol, path) in [(name.clone(), "p".to_string()), ("bucket-a".to_string(), name.clone())] {
                let _ = api.write_all(&ctx(), vol.clone(), path.clone(), b"x".to_vec()).await;
                let _ = api.read_all(&ctx(), vol.clone(), path.clone()).await;
                let _ = api.append_file(&ctx(), vol.clone(), path.clone(), b"y".to_vec()).await;
                let _ = api
                    .list_dir(&ctx(), String::new(), StoragePath::new(vol.clone(), path.clone()), -1)
                    .await;
                let _ = api.stat_info_file(&ctx(), vol.clone(), path.clone(), false).await;
                let _ = api
                    .delete(&ctx(), vol.clone(), path.clone(), DeleteOptions::default())
                    .await;
                let mv = RenameMove {
                    src: StoragePath::new(vol.clone(), path.clone()),
                    dst: StoragePath::new("bucket-a", "dst"),
                };
                let _ = api.rename_file(&ctx(), mv).await;
                let loc = VersionLoc {
                    origvolume: String::new(),
                    path: StoragePath::new(vol.clone(), path.clone()),
                    version_id: String::new(),
                };
                let _ = api.read_version(&ctx(), loc, ReadOptions::default()).await;
                let _ = api.read_xl(&ctx(), vol.clone(), path.clone(), true).await;
            }
        })
        .unwrap_or_else(|p| panic!("panic on name {label}: {p}"));
        let _ = r;
    }
    assert_nothing_escaped(&d);
    assert!(
        d.path("bucket-a").is_dir(),
        "the real volume survived the hostile deletes"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn odd_sizes_and_offsets_never_panic() {
    let d = open_drive("sizes");
    let api = d.api();
    api.make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    api.write_all(&ctx(), "bucket-a".into(), "f".into(), vec![1u8; 100])
        .await
        .unwrap();

    let r = guarded(async {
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
        for off in [-1i64, i64::MAX, i64::MIN, 100, 101] {
            let mut buffer = vec![0u8; 10];
            let _ = api
                .read_file(
                    &ctx(),
                    StoragePath::new("bucket-a", "f"),
                    FileSlice {
                        offset: off,
                        buf: &mut buffer,
                    },
                    None,
                )
                .await;
            let mut empty: Vec<u8> = Vec::new();
            let _ = api
                .read_file(
                    &ctx(),
                    StoragePath::new("bucket-a", "f"),
                    FileSlice {
                        offset: off,
                        buf: &mut empty,
                    },
                    None,
                )
                .await;
        }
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
    });
    r.unwrap_or_else(|p| panic!("panic on an odd size or offset: {p}"));
    assert_eq!(
        api.read_all(&ctx(), "bucket-a".into(), "f".into()).await.unwrap(),
        vec![1u8; 100],
        "the file survived"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn garbage_metadata_inputs_never_panic() {
    let d = open_drive("garbagemeta");
    let api = d.api();
    api.make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    let mut bad = FileInfo::default();
    bad.volume = "bucket-a".into();
    bad.name = "obj".into();
    bad.version_id = "not-a-uuid".into();
    bad.data_dir = "also-not-a-uuid".into();
    bad.size = -5;
    let r = guarded(async {
        let w = api
            .write_metadata(&ctx(), String::new(), StoragePath::new("bucket-a", "obj"), bad.clone())
            .await;
        assert!(w.is_err(), "a version id that is not a uuid cannot be written");
        let mut neg = FileInfo::default();
        neg.volume = "bucket-a".into();
        neg.name = "obj".into();
        neg.parts = vec![s3lite_types::cmd::ObjectPartInfo {
            number: 1,
            size: -1,
            actual_size: -1,
            ..Default::default()
        }];
        let c = api
            .check_parts(&ctx(), "bucket-a".into(), "obj".into(), neg.clone())
            .await;
        assert!(c.is_err(), "a negative part size is refused as corrupt metadata");
        let v = api.verify_file(&ctx(), "bucket-a".into(), "obj".into(), neg).await;
        assert!(v.is_err());
        let _ = api
            .read_parts(
                &ctx(),
                "bucket-a".into(),
                vec!["../x".into(), String::new(), "nope/part.1.meta".into()],
            )
            .await;
    });
    r.unwrap_or_else(|p| panic!("panic on garbage metadata: {p}"));
    assert!(
        !d.path("bucket-a/obj").exists(),
        "a refused write leaves nothing behind"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_scanner_hook_unwinds_to_the_caller_and_keeps_the_scan_count_balanced() {
    // A host of its own: the panic flag of the shared host would make every scan of every parallel test panic.
    let e = TestEnv::new();
    let d = open_drive_on(&e, "panicscan");
    e.panic_in_scanner.store(true, Ordering::SeqCst);
    let r = guarded(async {
        d.xl.ns_scanner(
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
    e.panic_in_scanner.store(false, Ordering::SeqCst);
    assert_eq!(r.unwrap_err(), "scanner boom");
    assert_eq!(d.xl.scanning.load(Ordering::SeqCst), 0);
    d.api()
        .make_vol(&ctx(), "bucket-a".into())
        .await
        .expect("the drive is still usable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_walker_hook_unwinds_to_the_caller_and_leaves_the_drive_usable() {
    let e = TestEnv::new();
    let d = open_drive_on(&e, "panicwalk");
    d.api().make_vol(&ctx(), "bucket-a".into()).await.unwrap();
    e.panic_in_walker.store(true, Ordering::SeqCst);
    let r = guarded(async {
        d.xl.walk_dir(&ctx(), WalkDirOptions::default(), Box::new(tokio::io::sink()))
            .await
    });
    e.panic_in_walker.store(false, Ordering::SeqCst);
    assert_eq!(r.unwrap_err(), "walker boom");
    d.api()
        .write_all(&ctx(), "bucket-a".into(), "f".into(), b"ok".to_vec())
        .await
        .expect("the drive is still usable");
}
