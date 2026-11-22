//! The start of the storage: what is reported about the endpoints that fail, the wait for the formats of the drives (the
//! first server formats them, the others wait for it, a lost quorum is waited for), the cleanup of a drive at start, and
//! the check that a peer answers.
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::cmd::Endpoint;
use s3lite_types::cmd::EndpointServerPools;
use s3lite_types::cmd::Endpoints;
use s3lite_types::domain::types::ErasureError;
use s3lite_service_core::cmd::Error;
use s3lite_erasure::cmd::FormatErasureV3;
use s3lite_service_core::cmd::FormatInitError;
use s3lite_service_core::cmd::FormatPool;
use std::collections::HashMap;
use s3lite_service_core::cmd::ObjectLayerDeps;
use s3lite_types::domain::types::PeerError;
use s3lite_types::domain::types::RequestError;
use s3lite_service_core::cmd::RootXlStorageHost;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use crate::bg_format_erasure_cleanup_tmp;
use s3lite_service_core::cmd::connect_load_init_formats;
use s3lite_service_core::cmd::is_server_resolvable;
use s3lite_service_core::cmd::log_format_wait;
use s3lite_service_core::cmd::offline_drives_error;
use s3lite_service_core::cmd::print_endpoint_error;
use s3lite_service_core::cmd::wait_for_format_erasure;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

thread_local! {
    static EXITS: std::cell::RefCell<Vec<i32>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// From now on a fatal log of this thread is recorded instead of ending the process.
fn catch_exits() {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| *logger::EXIT_FUNC.write() = Arc::new(|code| EXITS.with(|exits| exits.borrow_mut().push(code))));
    EXITS.with(|exits| exits.borrow_mut().clear());
}

fn exits() -> Vec<i32> {
    EXITS.with(|exits| exits.borrow().clone())
}

/// Temporary drives, removed with the value.
struct Dirs {
    paths: Vec<PathBuf>,
}

impl Dirs {
    fn new(tag: &str, count: usize) -> Dirs {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        let paths: Vec<PathBuf> = (0..count).map(|drive| std::env::temp_dir().join(format!("s3lite-prep-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for path in &paths {
            std::fs::create_dir_all(path).expect("a drive directory");
        }
        Dirs { paths }
    }

    fn strings(&self) -> Vec<String> {
        self.paths.iter().map(|path| path.to_string_lossy().to_string()).collect()
    }

    /// The drive is a regular file, which no storage can open.
    fn make_a_file(&self, drive: usize) {
        std::fs::remove_dir_all(&self.paths[drive]).expect("the directory");
        std::fs::write(&self.paths[drive], b"not a drive").expect("a file in place of the drive");
    }

    fn format_file(&self, drive: usize, deps: &ObjectLayerDeps) -> PathBuf {
        self.paths[drive].join(deps.sys.meta()).join("format.json")
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = std::fs::remove_dir_all(path);
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A node state over the drives: the dependencies of its object layer and the endpoints of one pool.
struct Node {
    deps: Arc<ObjectLayerDeps>,
    pools: EndpointServerPools,
}

impl Node {
    fn over(dirs: &Dirs) -> Node {
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.rt.is_cicd.store(true, Ordering::SeqCst);
        app.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths = dirs.strings();
        let layouts = vec![PoolDisksLayout { cmdline: paths.join(" "), layout: vec![paths.clone()] }];
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.rt.endpoints.write() = pools.clone();
        Node { deps: ObjectLayerDeps::from_state(app), pools }
    }

    fn pool(&self, first_disk: bool) -> FormatPool<'_> {
        let pool = &self.pools[0];
        FormatPool { first_disk, endpoints: &pool.endpoints, pool_count: 1, set_count: pool.set_count, set_drive_count: pool.drives_per_set, deployment_id: "" }
    }

    /// The signal that ends a wait for the formats, sent after `millis`.
    async fn stop_after(&self, millis: u64) {
        tokio::time::sleep(Duration::from_millis(millis)).await;
        self.deps.life.os_signal_ch.0.send(2).await.expect("the signal");
    }
}

fn read_all(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths.iter().map(|path| std::fs::read(path).expect("a file")).collect()
}

// ----------------------------------------------------------------------------- what is reported about an endpoint

fn counts(app: &AppState, endpoint: &Endpoint) -> HashMap<String, i64> {
    app.rt.print_endpoint_error_state.lock().get(&endpoint.string()).cloned().unwrap_or_default()
}

#[tokio::test]
async fn an_error_of_an_endpoint_is_printed_once_when_asked_once_and_again_after_two_more_occurrences_otherwise() {
    let dirs = Dirs::new("print", 2);
    let node = Node::over(&dirs);
    let (app, endpoint) = (node.deps.app, node.pools[0].endpoints[0].clone());
    let other = node.pools[0].endpoints[1].clone();
    let error = anyhow!("the drive does not answer");
    let call = |endpoint: &Endpoint, once: bool| print_endpoint_error(&app.rt, endpoint, &error, once);
    let count = || counts(app, &endpoint).get("the drive does not answer").copied();

    call(&endpoint, true);
    assert_eq!(count(), Some(1), "the first report counts the error");
    call(&endpoint, true);
    assert_eq!(count(), Some(1), "a report that is only made once is not repeated");

    // the reports that are not limited to one count up; the third occurrence is printed and the count goes back by two
    let mut seen = Vec::new();
    for _ in 0..6 {
        call(&endpoint, false);
        seen.push(count());
    }
    assert_eq!(seen, vec![Some(2), Some(3), Some(2), Some(3), Some(2), Some(3)]);

    // an endpoint that was not reported before starts to count at one, and another error of an endpoint is counted apart
    call(&other, false);
    assert_eq!(counts(app, &other).get("the drive does not answer"), Some(&1));
    print_endpoint_error(&app.rt, &endpoint, &anyhow!("another error"), false);
    assert_eq!(counts(app, &endpoint).get("another error"), Some(&1));
    assert_eq!(counts(app, &endpoint).get("the drive does not answer"), Some(&3));
}

#[test]
fn a_wait_for_the_formats_goes_on_for_every_error_that_a_later_try_can_cure_and_ends_for_any_other() {
    let started = Instant::now();
    let curable: Vec<Error> = vec![
        PeerError::NotFirstDisk.into(),
        PeerError::FirstDiskWait.into(),
        ErasureError::ReadQuorum.into(),
        ErasureError::WriteQuorum.into(),
        FormatInitError::ErasureV3ThisEmpty.into(),
        Error::from(ErasureError::ReadQuorum).context("wrapped (offline-drives=2/4)"),
    ];
    for error in curable {
        let text = format!("{error:#}");
        assert!(log_format_wait(error, 4, started).is_ok(), "{text}");
    }

    let refused = log_format_wait(anyhow!("the drives belong to another deployment"), 4, started).expect_err("an error that waiting does not cure");
    assert_eq!(refused.to_string(), "the drives belong to another deployment");
    assert!(log_format_wait(StorageError::DiskNotFound.into(), 4, started).is_err());
}

#[test]
fn the_quorum_error_names_the_drives_that_did_not_answer_and_stays_the_quorum_error() {
    let formats = vec![Some(FormatErasureV3::default()), None, None, Some(FormatErasureV3::default())];

    let error = offline_drives_error(ErasureError::ReadQuorum.into(), &formats);

    assert!(error.to_string().contains("(offline-drives=2/4)"), "{error:#}");
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "a node that starts before its peers keeps waiting only if the quorum error is in the chain");
}

// ----------------------------------------------------------------------------- the drives that cannot be used

#[tokio::test]
async fn the_drives_of_a_deployment_with_several_endpoints_that_cannot_be_used_are_reported_and_retried() {
    catch_exits();
    let dirs = Dirs::new("log-retry", 4);
    let node = Node::over(&dirs);
    let pool = node.pool(false);
    let errors: Vec<Option<Error>> = vec![None, Some(StorageError::DiskNotFound.into()), Some(StorageError::XLBackend.into()), Some(anyhow!("a broken drive"))];

    pool.log_drive_errors(&node.deps, false, &errors).await;
    // a drive that does not answer is looked for on the network when the report is verbose
    pool.log_drive_errors(&node.deps, true, &errors).await;
    pool.log_drive_error(&node.deps, true, 2, &StorageError::UnformattedDisk.into()).await;

    assert!(exits().is_empty(), "with other endpoints to wait for no drive is fatal: {:?}", exits());
}

#[tokio::test]
async fn a_deployment_of_one_endpoint_ends_when_its_drive_cannot_be_used() {
    catch_exits();
    let dirs = Dirs::new("log-fatal", 1);
    let node = Node::over(&dirs);
    let pool = node.pool(true);

    pool.log_drive_error(&node.deps, false, 0, &anyhow!("a broken drive")).await;
    assert_eq!(exits(), vec![1], "an unusable drive of a single endpoint is fatal");

    pool.log_drive_error(&node.deps, true, 0, &StorageError::DiskNotFound.into()).await;
    assert_eq!(exits(), vec![1, 1], "so is a drive that cannot be reached");

    pool.log_drive_error(&node.deps, true, 0, &StorageError::UnformattedDisk.into()).await;
    assert_eq!(exits(), vec![1, 1], "a drive that is only unformatted is not an error");
}

#[tokio::test]
async fn the_formats_of_drives_that_are_all_unreachable_are_reported_as_a_lack_of_quorum_with_their_count() {
    catch_exits();
    let dirs = Dirs::new("load-unreachable", 1);
    let node = Node::over(&dirs);
    let pool = node.pool(true);

    let error = connect_load_init_formats(&node.deps, true, &[None], &pool).await.expect_err("no format in quorum");

    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "{error:#}");
    assert!(error.to_string().contains("(offline-drives=1/1)"), "{error:#}");
    assert_eq!(exits(), vec![1], "the only drive of the deployment cannot be reached");
}

// ----------------------------------------------------------------------------- the wait for the formats

#[tokio::test]
async fn a_pool_without_endpoints_or_with_an_empty_shape_is_an_invalid_argument() {
    let dirs = Dirs::new("shape", 4);
    let node = Node::over(&dirs);
    let endpoints = node.pools[0].endpoints.clone();
    let empty = Endpoints::default();
    let shapes = [
        FormatPool { first_disk: true, endpoints: &empty, pool_count: 1, set_count: 1, set_drive_count: 4, deployment_id: "" },
        FormatPool { first_disk: true, endpoints: &endpoints, pool_count: 1, set_count: 0, set_drive_count: 4, deployment_id: "" },
        FormatPool { first_disk: true, endpoints: &endpoints, pool_count: 1, set_count: 1, set_drive_count: 0, deployment_id: "" },
    ];

    for pool in shapes {
        let error = wait_for_format_erasure(&node.deps, &pool).await.err().expect("refused");
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_server_formats_the_drives_and_a_later_start_reads_the_same_format_back() {
    let dirs = Dirs::new("format-first", 4);
    let node = Node::over(&dirs);

    let (disks, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");

    assert!(disks.iter().all(Option::is_some) && disks.len() == 4);
    assert_eq!((format.erasure.sets.len(), format.erasure.sets[0].len()), (1, 4));
    assert!(!format.format_meta_v1.id.is_empty());
    assert_eq!(node.deps.rt.deployment_id(), format.format_meta_v1.id, "the deployment ID is taken from the format");
    for drive in 0..4 {
        assert!(dirs.format_file(drive, &node.deps).exists(), "the format of drive {drive}");
    }

    let (_, again) = wait_for_format_erasure(&node.deps, &node.pool(false)).await.expect("the formats are read back");
    assert_eq!(again.format_meta_v1.id, format.format_meta_v1.id);
    assert_eq!(again.erasure.sets, format.erasure.sets);
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_whose_formats_name_no_deployment_end_the_start() {
    let dirs = Dirs::new("format-no-id", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    for drive in 0..4 {
        let file = dirs.format_file(drive, &node.deps);
        let text = std::fs::read_to_string(&file).expect("the format");
        assert!(text.contains(&format.format_meta_v1.id));
        std::fs::write(&file, text.replace(&format.format_meta_v1.id, "")).expect("the format has no deployment ID");
    }

    let error = wait_for_format_erasure(&node.deps, &node.pool(false)).await.err().expect("the start is refused");

    assert!(error.to_string().contains("deployment ID missing"), "{error:#}");
}

#[tokio::test]
async fn drives_that_are_all_the_same_unusable_thing_end_the_start_with_that_error() {
    let dirs = Dirs::new("format-files", 4);
    for drive in 0..4 {
        dirs.make_a_file(drive);
    }
    let node = Node::over(&dirs);

    let error = wait_for_format_erasure(&node.deps, &node.pool(true)).await.err().expect("the start is refused");

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotDir), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_not_first_waits_for_the_first_one_to_format_the_drives_until_it_is_stopped() {
    let dirs = Dirs::new("format-not-first", 4);
    let node = Node::over(&dirs);
    let pool = node.pool(false);

    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), node.stop_after(1500));

    let error = result.err().expect("the wait ends with the stop");
    assert!(error.to_string().contains("gracefully stopped"), "{error:#}");
    assert!(!dirs.format_file(0, &node.deps).exists(), "a server that is not the first formats nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_server_waits_for_the_other_drives_to_come_back_with_their_formats() {
    let dirs = Dirs::new("format-first-waits", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    let files: Vec<PathBuf> = (1..4).map(|drive| dirs.format_file(drive, &node.deps)).collect();
    let saved = read_all(&files);
    for file in &files {
        std::fs::remove_file(file).expect("a format is lost");
    }
    let pool = node.pool(true);
    let restore = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        for (file, content) in files.iter().zip(&saved) {
            std::fs::write(file, content).expect("the format is back");
        }
    };

    let started = Instant::now();
    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), restore);

    let (_, waited) = result.expect("the start goes on when the formats are back");
    assert_eq!(waited.format_meta_v1.id, format.format_meta_v1.id);
    assert!(started.elapsed() >= Duration::from_millis(1400), "it waited for the drives");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_without_a_quorum_of_readable_formats_waits_until_the_formats_are_back() {
    let dirs = Dirs::new("format-quorum", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    let files: Vec<PathBuf> = (1..3).map(|drive| dirs.format_file(drive, &node.deps)).collect();
    let saved = read_all(&files);
    for file in &files {
        std::fs::remove_file(file).expect("a format is lost");
    }
    dirs.make_a_file(3); // and a drive that cannot be opened: one readable format of four is no quorum
    let pool = node.pool(false);
    let restore = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        for (file, content) in files.iter().zip(&saved) {
            std::fs::write(file, content).expect("the format is back");
        }
    };

    let started = Instant::now();
    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), restore);

    let (disks, waited) = result.expect("the start goes on when a quorum of the formats can be read");
    assert_eq!(waited.format_meta_v1.id, format.format_meta_v1.id);
    assert!(disks[3].is_none(), "the drive that cannot be opened stays out");
    assert!(started.elapsed() >= Duration::from_millis(1400), "it waited for the formats");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_stay_unreachable_are_looked_up_on_the_network_every_ten_tries_while_the_start_waits() {
    let dirs = Dirs::new("format-unreachable", 4);
    for drive in 1..4 {
        dirs.make_a_file(drive);
    }
    let node = Node::over(&dirs);
    let pool = node.pool(true);
    let started = Instant::now();

    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), node.stop_after(11_500));

    let error = result.err().expect("the wait ends with the stop");
    assert!(error.to_string().contains("gracefully stopped"), "{error:#}");
    assert!(started.elapsed() >= Duration::from_secs(11), "the wait went through ten tries");
}

// ----------------------------------------------------------------------------- the cleanup of a drive

async fn gone_within(seconds: u64, paths: &[PathBuf]) -> bool {
    let started = Instant::now();
    while paths.iter().any(|path| path.exists()) {
        if started.elapsed() > Duration::from_secs(seconds) {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    true
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cleanup_of_a_drive_moves_the_temporary_files_aside_and_removes_them_with_the_files_of_the_write_check() {
    let dirs = Dirs::new("cleanup", 1);
    let node = Node::over(&dirs);
    let sys = &node.deps.sys;
    let drive = &dirs.paths[0];
    let tmp = drive.join(sys.tmp());
    let tmp_old = drive.join(format!("{}-old", sys.tmp()));
    std::fs::create_dir_all(tmp.join("unfinished-upload")).expect("a leftover");
    std::fs::write(tmp.join("unfinished-upload").join("part.1"), b"leftover").expect("a leftover file");
    std::fs::create_dir_all(tmp_old.join("older-run")).expect("an older leftover");
    let checks = [drive.join(".writable-check-1.tmp"), drive.join(".writable-check-2.tmp")];
    for check in &checks {
        std::fs::write(check, b"x").expect("a file of the write check");
    }
    std::fs::write(drive.join("keep.txt"), b"not a leftover").expect("another file");

    bg_format_erasure_cleanup_tmp(RootXlStorageHost::of(node.deps.app), &drive.to_string_lossy(), sys);

    assert!(gone_within(10, &[tmp.join("unfinished-upload"), tmp_old, checks[0].clone(), checks[1].clone()]).await, "the leftovers are removed in the background");
    assert!(drive.join(sys.trash()).is_dir(), "the trash directory exists afterwards");
    assert!(drive.join("keep.txt").exists(), "only the files of the write check are removed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cleanup_of_a_drive_that_is_not_there_makes_the_trash_directory_of_the_drive() {
    let dirs = Dirs::new("cleanup-missing", 1);
    let node = Node::over(&dirs);
    let missing = std::env::temp_dir().join(format!("s3lite-prep-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&missing);

    bg_format_erasure_cleanup_tmp(RootXlStorageHost::of(node.deps.app), &missing.to_string_lossy(), &node.deps.sys);

    assert!(missing.join(node.deps.sys.trash()).is_dir(), "the drive is made with its trash directory, as the drive of a new server is");
    let _ = std::fs::remove_dir_all(&missing);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cleanup_that_cannot_move_the_temporary_files_aside_leaves_them_and_still_makes_the_trash_directory() {
    let dirs = Dirs::new("cleanup-blocked", 1);
    let node = Node::over(&dirs);
    let sys = &node.deps.sys;
    let drive = &dirs.paths[0];
    let tmp = drive.join(sys.tmp());
    std::fs::create_dir_all(tmp.join("unfinished-upload")).expect("a leftover");
    // the place the leftovers are moved to is a file
    std::fs::write(drive.join(format!("{}-old", sys.tmp())), b"in the way").expect("a file in the way");

    bg_format_erasure_cleanup_tmp(RootXlStorageHost::of(node.deps.app), &drive.to_string_lossy(), sys);

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(tmp.join("unfinished-upload").exists(), "what could not be moved is not lost");
    assert!(drive.join(sys.trash()).is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cleanup_of_a_path_below_a_file_reports_that_the_trash_directory_cannot_be_made() {
    let dirs = Dirs::new("cleanup-below-file", 1);
    let node = Node::over(&dirs);
    let file = std::env::temp_dir().join(format!("s3lite-prep-file-{}", std::process::id()));
    std::fs::write(&file, b"a file, not a drive").expect("a file");

    bg_format_erasure_cleanup_tmp(RootXlStorageHost::of(node.deps.app), &file.join("drive").to_string_lossy(), &node.deps.sys);

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(file.is_file(), "the file is still a file");
    let _ = std::fs::remove_file(&file);
}

// ----------------------------------------------------------------------------- the check that a peer answers

/// Reads the request of a client and answers it with the status, or never answers.
async fn answer_once(mut stream: tokio::net::TcpStream, status: Option<u16>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buffer = [0u8; 2048];
    let _ = stream.read(&mut buffer).await;
    let Some(status) = status else {
        tokio::time::sleep(Duration::from_secs(30)).await;
        return;
    };
    let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// A server on loopback that answers every request with the status, or never answers.
async fn peer_that_answers(status: Option<u16>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address").to_string();
    let server = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answer_once(stream, status));
        }
    });
    (address, server)
}

fn endpoint_at(node: &Node, address: &str) -> Endpoint {
    let mut endpoint = node.pools[0].endpoints[0].clone();
    endpoint.url.scheme = "http".to_string();
    endpoint.url.host = address.to_string();
    endpoint
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_is_resolvable_when_it_answers_the_liveness_check_in_time() {
    let dirs = Dirs::new("resolvable", 1);
    let node = Node::over(&dirs);

    let (address, server) = peer_that_answers(Some(200)).await;
    is_server_resolvable(&node.deps.app.infra, &endpoint_at(&node, &address), Duration::from_secs(5)).await.expect("the peer answers");
    server.abort();

    let (silent, server) = peer_that_answers(None).await;
    let started = Instant::now();
    assert!(is_server_resolvable(&node.deps.app.infra, &endpoint_at(&node, &silent), Duration::from_millis(300)).await.is_err(), "a peer that does not answer in time");
    assert!(started.elapsed() < Duration::from_secs(5));
    server.abort();

    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port").local_addr().expect("an address").to_string();
    assert!(is_server_resolvable(&node.deps.app.infra, &endpoint_at(&node, &closed), Duration::from_secs(2)).await.is_err(), "nobody listens");
}
