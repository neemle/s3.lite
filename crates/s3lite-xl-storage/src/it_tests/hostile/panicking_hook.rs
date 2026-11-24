use crate::it_tests::common::*;
use s3lite_types::reloc::erasure::WalkDirOptions;
use std::sync::atomic::Ordering;
use crate::it_tests::hostile::probe_never::guarded;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_panicking_scanner_hook_unwinds_to_the_caller_and_keeps_the_scan_count_balanced() {
    // A host of its own: the panic flag of the shared host would make every scan of every parallel test panic.
    let environment = TestEnv::new();
    let drive = open_drive_on(&environment, "panicscan");
    environment.panic_in_scanner.store(true, Ordering::SeqCst);
    let test_guarded = guarded(async {
        drive.xl.ns_scanner(
            &ctx(),
            crate::host::NsScanRequest {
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
