//! The walk of one drive (the metacache stream a drive answers a listing with): what it reports for directories, objects,
//! prefixes, limits, forwarding and damaged or foreign files, and how it ends when the caller goes away.
use crate::common::text;
use crate::server::TestServer;
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::new_metacache_reader;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::erasure::WalkDirOptions;
use std::io::Cursor;
use std::sync::Arc;

/// What a walk produced: the entries (name, is an object) and how it ended.
struct Walked {
    entries: Vec<(String, bool)>,
    outcome: anyhow::Result<()>,
}

fn options(base_dir: &str, recursive: bool) -> WalkDirOptions {
    WalkDirOptions { bucket: "data".to_string(), base_dir: base_dir.to_string(), recursive, ..Default::default() }
}

async fn walk(drive: &Arc<dyn StorageAPI>, options: WalkDirOptions) -> Walked {
    walk_with(drive, options, &Ctx::background()).await
}

async fn walk_with(drive: &Arc<dyn StorageAPI>, options: WalkDirOptions, ctx: &Ctx) -> Walked {
    let mut bytes: Vec<u8> = Vec::new();
    let outcome = drive.walk_dir(ctx, options, &mut bytes).await;
    let mut reader = new_metacache_reader(Box::new(Cursor::new(bytes)));
    let mut entries = Vec::new();
    while let Ok(entry) = reader.next() {
        entries.push((entry.name.clone(), !entry.metadata.is_empty()));
    }
    Walked { entries, outcome }
}

fn names(walked: &Walked) -> Vec<&str> {
    walked.entries.iter().map(|(name, _)| name.as_str()).collect()
}

async fn server_with_tree(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.make_bucket("data").await;
    for key in ["a/1", "a/2", "a/sub/3", "b/1", "c", "d/e/f/g", "dirobject/"] {
        server.put_object("data", key, key.as_bytes()).await;
    }
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recursive_walk_reports_objects_and_the_directories_above_them_in_sorted_order() {
    let server = server_with_tree("walk-recursive").await;
    let drive = &server.drives(0, 0)[0];
    let walked = walk(drive, options("", true)).await;
    walked.outcome.as_ref().unwrap();
    let objects: Vec<&str> = walked.entries.iter().filter(|(_, is_object)| *is_object).map(|(name, _)| name.as_str()).collect();
    assert_eq!(objects, ["a/1", "a/2", "a/sub/3", "b/1", "c", "d/e/f/g", "dirobject/"]);
    assert!(names(&walked).contains(&"a/sub/") && names(&walked).contains(&"d/e/f/"), "the directories are reported too: {:?}", names(&walked));
    let mut sorted = names(&walked);
    sorted.sort();
    assert_eq!(sorted, names(&walked));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_that_is_not_recursive_stays_in_its_directory() {
    let server = server_with_tree("walk-flat").await;
    let drive = &server.drives(0, 0)[0];
    let walked = walk(drive, options("", false)).await;
    walked.outcome.as_ref().unwrap();
    assert_eq!(names(&walked), ["a/", "b/", "c", "d/", "dirobject/"]);
    let walked = walk(drive, options("a/", false)).await;
    assert_eq!(names(&walked), ["a/1", "a/2", "a/sub/"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_is_narrowed_by_a_prefix_a_forward_marker_and_a_limit() {
    let server = server_with_tree("walk-narrow").await;
    let drive = &server.drives(0, 0)[0];
    let walked = walk(drive, WalkDirOptions { filter_prefix: "su".to_string(), ..options("a/", true) }).await;
    assert_eq!(names(&walked).iter().filter(|name| !name.ends_with('/')).copied().collect::<Vec<_>>(), ["a/sub/3"]);
    let walked = walk(drive, WalkDirOptions { forward_to: "b/1".to_string(), ..options("", true) }).await;
    let objects: Vec<&str> = walked.entries.iter().filter(|(_, is_object)| *is_object).map(|(name, _)| name.as_str()).collect();
    assert_eq!(objects, ["b/1", "c", "d/e/f/g", "dirobject/"]);
    let walked = walk(drive, WalkDirOptions { forward_to: "a/sub/".to_string(), ..options("a/", true) }).await;
    assert!(names(&walked).contains(&"a/sub/3"));
    let walked = walk(drive, WalkDirOptions { limit: 2, ..options("", true) }).await;
    walked.outcome.as_ref().unwrap();
    assert_eq!(walked.entries.iter().filter(|(_, is_object)| *is_object).count(), 2, "the walk stops at the limit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_base_directory_of_a_directory_object_is_reported_as_the_object() {
    let server = server_with_tree("walk-dirobject").await;
    let drive = &server.drives(0, 0)[0];
    let walked = walk(drive, options("dirobject/", false)).await;
    walked.outcome.as_ref().unwrap();
    assert!(walked.entries.iter().any(|(name, is_object)| name == "dirobject/" && *is_object), "{:?}", walked.entries);
    let walked = walk(drive, options("c/", false)).await;
    assert!(text(Err::<(), _>(walked.outcome.unwrap_err())).contains("file not found"), "an object is no directory");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_of_something_that_is_not_there_is_empty_or_an_error_as_asked() {
    let server = server_with_tree("walk-missing").await;
    let drive = &server.drives(0, 0)[0];
    let walked = walk(drive, options("nothing/", true)).await;
    walked.outcome.as_ref().unwrap();
    assert!(walked.entries.is_empty());
    let walked = walk(drive, WalkDirOptions { report_not_found: true, ..options("nothing/", true) }).await;
    assert!(text(Err::<(), _>(walked.outcome.unwrap_err())).contains("file not found"));
    let walked = walk(drive, WalkDirOptions { bucket: "nobucket".to_string(), ..options("", true) }).await;
    assert!(walked.outcome.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_skips_files_that_are_no_objects_and_directories_with_nothing_in_them() {
    let server = server_with_tree("walk-foreign").await;
    for directory in &server.directories {
        let root = directory.join("data");
        std::fs::create_dir_all(root.join("foreign/empty")).unwrap();
        std::fs::write(root.join("foreign/notes.txt"), b"not an object").unwrap();
        std::fs::write(root.join("stray-file"), b"not an object").unwrap();
        std::fs::create_dir_all(root.join("damaged")).unwrap();
        std::fs::write(root.join("damaged/xl.meta"), b"").unwrap();
    }
    let drive = &server.drives(0, 0)[0];
    let walked = walk(drive, options("", true)).await;
    walked.outcome.as_ref().unwrap();
    let listed = names(&walked);
    assert!(!listed.contains(&"stray-file") && !listed.contains(&"foreign/notes.txt"));
    assert!(!listed.contains(&"foreign/empty/"), "an empty directory is not worth reporting: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_ends_with_the_error_of_a_canceled_context() {
    let server = server_with_tree("walk-cancel").await;
    let drive = &server.drives(0, 0)[0];
    let ctx = Ctx::background().child();
    ctx.cancel();
    let walked = walk_with(drive, options("", true), &ctx).await;
    assert!(walked.outcome.is_err());
}

/// A writer that accepts a few bytes and then fails, like a client that went away.
struct Departing {
    room: usize,
}

impl tokio::io::AsyncWrite for Departing {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        if self.room == 0 {
            return std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the reader went away")));
        }
        let taken = buffer.len().min(self.room);
        self.room -= taken;
        std::task::Poll::Ready(Ok(taken))
    }

    fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_walk_whose_reader_goes_away_ends_with_an_error() {
    let server = TestServer::start("walk-departed").await;
    server.make_bucket("data").await;
    for index in 0..700 {
        server.put_object("data", &format!("object-{index:04}"), b"x").await;
    }
    let drive = &server.drives(0, 0)[0];
    let mut writer = Departing { room: 64 };
    let outcome = drive.walk_dir(&Ctx::background(), options("", true), &mut writer).await;
    assert!(outcome.is_err(), "the stream could not be delivered");
}
