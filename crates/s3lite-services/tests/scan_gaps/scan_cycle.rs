//! The cycles of the scanner loop when the records of the scanner cannot be read or written, and on a node with a single
//! drive, which keeps no record of the heal.
use s3lite_config::internal::config::drive;
use s3lite_iam::IamStoreSlots;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_scanner::init_data_scanner;
use s3lite_service_core::cmd::{ObjectIO, ScannerService, read_config};
use s3lite_xl_storage::host::XlStorageHost;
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
use crate::support::BUCKET;
use s3lite_ctx::Ctx;
use s3lite_testkit::drive_faults::{DriveFaults, Op, Rule};
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const BLOOM_CYCLE_PATH: &str = "buckets/.bloomcycle.bin";
const HEAL_INFO_PATH: &str = "buckets/.background-heal.json";

fn cycles_run(server: &TestServer) -> u64 {
    server.app.scanner.scanner_metrics.lifetime(ScannerMetricScanCycle)
}

async fn run_until(server: &TestServer, cycles: u64) {
    let started = Instant::now();
    while cycles_run(server) < cycles {
        assert!(started.elapsed() < Duration::from_secs(120), "the scanner did not run {cycles} cycles: {}", cycles_run(server));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn start_scanner(server: &TestServer) -> Ctx {
    let stop = Ctx::background().child();
    server.app.scanner.scanner_cycle.store(50_000_000, Ordering::SeqCst);
    init_data_scanner(ScannerService::of(server.app), stop.clone(), server.objects());
    stop
}

async fn record_exists(server: &TestServer, path: &str) -> bool {
    read_config(&Ctx::background(), &server.objects(), path).await.is_ok()
}

fn fail_everything_on_all_drives(faults: &Arc<DriveFaults>, ops: &[Op]) {
    for drive in 0..4 {
        for op in ops {
            faults.inject(Rule::failing(*op, drive));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cycles_go_on_when_the_records_of_the_scanner_cannot_be_read_or_written() {
    let (server, faults) = TestServer::start_faulty("gaps-cycle-faults").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", b"data").await;
    let stop = start_scanner(&server);

    // the records cannot be read: a cycle starts from nothing
    fail_everything_on_all_drives(&faults, &[Op::ReadVersion, Op::ReadXl]);
    let before = cycles_run(&server);
    run_until(&server, before + 2).await;
    faults.clear();

    // the records cannot be written: a cycle completes and its count is lost
    fail_everything_on_all_drives(&faults, &[Op::RenameData, Op::WriteMetadata]);
    let before = cycles_run(&server);
    run_until(&server, before + 3).await;
    faults.clear();

    // and the drives that work again are used again
    let before = cycles_run(&server);
    run_until(&server, before + 2).await;
    stop.cancel();
    assert!(faults.calls(Op::ReadXl) > 0, "the records are read through the drives");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_with_one_drive_runs_its_cycles_and_keeps_no_record_of_the_scan_mode() {
    let server = TestServer::start("gaps-cycle-single").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", b"data").await;
    server.app.cells.rt.is_erasure_sd.store(true, Ordering::SeqCst);
    let stop = start_scanner(&server);

    run_until(&server, 2).await;
    stop.cancel();

    assert!(record_exists(&server, BLOOM_CYCLE_PATH).await, "the count of the cycles is stored");
    assert!(!record_exists(&server, HEAL_INFO_PATH).await, "a single drive does not heal: the mode of the scan is not recorded");
}
