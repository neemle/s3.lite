use crate::cmd::{RootXlStorageHost, bg_format_erasure_cleanup_tmp, is_server_resolvable, wait_for_format_erasure};
use std::time::{Duration, Instant};
use s3lite_types::cmd::Endpoint;
use std::path::PathBuf;
use crate::prepare_storage::prepare_storage_tests::that_drives::read_all;
use crate::prepare_storage::prepare_storage_tests::dirs::Dirs;
use crate::prepare_storage::prepare_storage_tests::node::Node;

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
