use super::*;
use std::path::Path;

fn scratch(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("s3lite-speedtest-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn a_drive_is_written_and_read_back_and_the_failures_of_the_drive_are_the_errors_of_the_run() {
    let directory = scratch("files");
    let file = directory.join("perf");
    assert!(drive_perf_write(&file, 1000, 2500).unwrap() > 0, "the last block is short");
    assert!(drive_perf_read(&file, 1000, 2500).unwrap() > 0);
    // a file in a directory that is not there, a drive that takes no data, a file that is a directory
    assert!(drive_perf_write(&directory.join("nowhere/perf"), 1000, 10).is_err());
    assert!(drive_perf_write(Path::new("/dev/full"), 1000, 10).is_err(), "no space");
    assert!(drive_perf_write(Path::new("/dev/full"), 1000, 0).is_err(), "nothing written, but not synced");
    assert!(drive_perf_read(&directory.join("nowhere"), 1000, 10).is_err());
    assert!(drive_perf_read(&directory, 1000, 10).is_err(), "a directory is no file to read");

    let measured = drive_perf_one("drive-1".into(), directory.to_string_lossy().into_owned(), 1000, 2500);
    assert!(measured.error.is_empty() && measured.write_throughput > 0 && measured.read_throughput > 0);
    let failed = drive_perf_one("drive-2".into(), directory.join("nowhere").to_string_lossy().into_owned(), 1000, 2500);
    assert!(!failed.error.is_empty());
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1, "the files of the run are removed");
}

#[tokio::test]
async fn the_drives_are_benchmarked_together_or_one_after_the_other_and_a_run_that_is_stopped_or_broken_says_so() {
    let directory = scratch("run").to_string_lossy().into_owned();
    let drives = || vec![("a".to_string(), directory.clone()), ("b".to_string(), directory.clone())];
    let options = |serial: bool| admin_types::DriveSpeedTestOpts { serial, block_size: 1000, file_size: 2500 };

    let (results, error) = drive_perf_run(&CancellationToken::new(), drives(), &options(false)).await;
    assert_eq!((results.iter().map(|perf| perf.path.as_str()).collect::<Vec<_>>(), error.as_str()), (vec!["a", "b"], ""));
    let (results, error) = drive_perf_run(&CancellationToken::new(), drives(), &options(true)).await;
    assert_eq!((results.len(), error.as_str()), (2, ""));
    let (results, error) = drive_perf_run(&CancellationToken::new(), Vec::new(), &options(false)).await;
    assert!(results.is_empty() && error.is_empty());

    // a run that is stopped before it starts, with the default sizes (nothing is written)
    let stopped = CancellationToken::new();
    stopped.cancel();
    let (results, error) = drive_perf_run(&stopped, drives(), &admin_types::DriveSpeedTestOpts::default()).await;
    assert!(results.is_empty());
    assert_eq!(error, "context canceled");
    assert_eq!(drive_perf_run(&stopped, Vec::new(), &options(false)).await.1, "context canceled");

    // a benchmark that breaks (a block no memory can hold) ends the run with its error, in either order
    for serial in [true, false] {
        let broken = admin_types::DriveSpeedTestOpts { serial, block_size: u64::MAX, file_size: 10 };
        let (_, error) = drive_perf_run(&CancellationToken::new(), drives(), &broken).await;
        assert!(!error.is_empty(), "{serial}");
    }
}

#[tokio::test]
async fn the_speed_test_of_the_drives_of_a_node_names_its_endpoint_by_the_scheme_it_is_reached_with() {
    let app = AppState::new();
    let result = drive_speed_test(&app, &Ctx::background(), admin_types::DriveSpeedTestOpts { serial: false, block_size: 1000, file_size: 10 }).await;
    assert!(result.endpoint.starts_with("http://") && result.drive_perf.is_empty() && result.error.is_empty());
    app.cells.rt.is_tls.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(drive_speed_test(&app, &Ctx::background(), admin_types::DriveSpeedTestOpts::default()).await.endpoint.starts_with("https://"));
}

#[tokio::test]
async fn drive_benchmark_measures_a_formatted_drive_and_identifies_a_drive_without_format_metadata() {
    use s3lite_types::cmd::endpoint::{Endpoint, EndpointServerPools, Endpoints, PoolEndpoints};

    let app = AppState::new();
    let scratch = std::env::temp_dir().join(format!("s3lite-speedtest-{}", uuid::Uuid::new_v4()));
    let formatted = scratch.join("formatted");
    let unformatted = scratch.join("unformatted");
    let sys = app.host_ports().node.sys_dirs();
    let meta = formatted.join(sys.meta());
    let tmp = formatted.join(sys.tmp());
    std::fs::create_dir_all(&meta).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir(&unformatted).unwrap();
    let marker = meta.join(FORMAT_CONFIG_FILE);
    std::fs::File::create(&marker).unwrap();
    let endpoints = [&formatted, &unformatted].map(|path| Endpoint {
        is_local: true,
        url: s3lite_urlkit::URL { path: path.to_str().unwrap().into(), ..Default::default() },
        ..Default::default()
    });
    *app.cells.rt.endpoints.write() = EndpointServerPools(vec![PoolEndpoints { endpoints: Endpoints(Vec::from(endpoints)), ..Default::default() }]);

    let result = drive_speed_test(&app, &Ctx::background(), admin_types::DriveSpeedTestOpts {
        block_size: 1024,
        file_size: 4096,
        ..Default::default()
    }).await;

    std::fs::remove_file(marker).unwrap();
    std::fs::remove_dir(tmp).unwrap();
    std::fs::remove_dir(meta).unwrap();
    std::fs::remove_dir(formatted).unwrap();
    std::fs::remove_dir(unformatted).unwrap();
    std::fs::remove_dir(scratch).unwrap();
    assert!(result.error.is_empty());
    let [measured, ignored] = result.drive_perf.as_slice() else { panic!("expected two drive results") };
    assert!(measured.path.ends_with("/formatted"));
    assert!(measured.error.is_empty() && measured.write_throughput > 0 && measured.read_throughput > 0);
    assert!(ignored.path.ends_with("/unformatted"));
    assert_eq!(ignored.error, StorageError::FaultyDisk.to_string());
}

#[tokio::test]
async fn a_cancelled_drive_worker_is_reported_by_the_collector() {
    let worker = tokio::spawn(std::future::pending::<admin_types::DrivePerf>());
    worker.abort();
    let mut results = Vec::new();
    let err = collect_drive_perf(vec![worker], &mut results).await.unwrap();
    assert!(err.contains("was cancelled"));
    assert!(results.is_empty());
}

#[tokio::test]
async fn a_drive_worker_cancelled_before_starting_returns_a_run_error_in_each_mode() {
    let drive = ("/volumes/archive".into(), "/volumes/archive/.s3lite.sys/tmp".into());
    let ctx = CancellationToken::new();
    for serial in [true, false] {
        let options = admin_types::DriveSpeedTestOpts { serial, block_size: 1024, file_size: 4096 };
        let (results, error) = drive_perf_run_with(&ctx, vec![drive.clone()], &options, |_, _, _, _| {
            let worker = tokio::spawn(std::future::pending::<admin_types::DrivePerf>());
            worker.abort();
            worker
        }).await;
        assert!(results.is_empty());
        assert!(error.contains("was cancelled"), "{error}");
    }
}

#[tokio::test]
async fn a_drive_benchmark_rejects_unrepresentable_block_sizes_before_starting() {
    let options = admin_types::DriveSpeedTestOpts { block_size: u64::MAX, file_size: 10, ..Default::default() };
    let (results, error) = drive_perf_run(&CancellationToken::new(), Vec::new(), &options).await;
    assert!(results.is_empty());
    assert_eq!(error, "drive benchmark block size exceeds the supported maximum");
}

#[test]
fn a_block_larger_than_the_benchmark_file_writes_only_the_requested_bytes() {
    let directory = scratch("short-last-block");
    let file = directory.join("perf");
    assert!(drive_perf_write(&file, 4096, 256).unwrap() > 0);
    assert_eq!(std::fs::read(&file).unwrap(), vec![0xa5; 256]);
    assert!(drive_perf_read(&file, 4096, 256).unwrap() > 0);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[cfg(target_pointer_width = "64")]
#[tokio::test]
async fn a_drive_benchmark_reports_when_a_supported_block_size_cannot_fit_in_memory() {
    let directory = scratch("unallocatable-block");
    // The request accepts the maximum signed block size, which exceeds the host address space.
    let block_size = isize::MAX as u64;
    let opts = admin_types::DriveSpeedTestOpts { block_size, file_size: block_size, ..Default::default() };
    let drives = vec![("drive-1".into(), directory.to_str().unwrap().into())];
    let (results, error) = drive_perf_run(&CancellationToken::new(), drives, &opts).await;
    assert!(error.is_empty());
    assert_eq!(results[0].path, "drive-1");
    let allocation_error = Vec::<u8>::new().try_reserve_exact(block_size as usize).unwrap_err().to_string();
    assert_eq!(results[0].error, allocation_error);

    let file = directory.join("ready");
    std::fs::write(&file, b"ready").unwrap();
    let error = drive_perf_read(&file, block_size as usize, block_size).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::Other);
    assert_eq!(error.to_string(), allocation_error);
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(directory).unwrap();
}
