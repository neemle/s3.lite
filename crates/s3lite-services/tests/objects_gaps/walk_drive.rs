//! The walk of one drive, the stream of entries a listing is built from: which objects count toward the limit, how the walk
//! ends when its caller cancels or goes away in the middle of a directory, and what it does with entries it cannot make sense of.
use crate::bed::set_of;
use crate::fixture::{BUCKET, Cluster, V1};
use s3lite_ctx::Ctx;
use s3lite_metacache::cmd::new_metacache_reader;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::erasure::WalkDirOptions;
use std::io::Cursor;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::AsyncWrite;

fn options(base_dir: &str) -> WalkDirOptions {
    WalkDirOptions { bucket: BUCKET.to_string(), base_dir: base_dir.to_string(), recursive: true, ..Default::default() }
}

/// The first drive of the first pool: a real drive behind the switchboard of the node.
fn first_drive(cluster: &Cluster) -> Arc<dyn StorageAPI> {
    (set_of(cluster, 0).get_disks)().into_iter().next().flatten().expect("a drive")
}

fn bucket_directory(cluster: &Cluster) -> PathBuf {
    PathBuf::from(&cluster.drive_paths()[0]).join(BUCKET)
}

/// What a walk produced: every entry with its name and whether it carries metadata (an object), and how the walk ended.
struct Walked {
    entries: Vec<(String, bool)>,
    outcome: anyhow::Result<()>,
}

impl Walked {
    fn objects(&self) -> Vec<&str> {
        self.entries.iter().filter(|(_, is_object)| *is_object).map(|(name, _)| name.as_str()).collect()
    }

    fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|(name, _)| name.as_str()).collect()
    }
}

async fn walk(drive: &Arc<dyn StorageAPI>, options: WalkDirOptions) -> Walked {
    let mut bytes: Vec<u8> = Vec::new();
    let outcome = drive.walk_dir(&Ctx::background(), options, &mut bytes).await;
    let mut reader = new_metacache_reader(Box::new(Cursor::new(bytes)));
    let mut entries = Vec::new();
    while let Ok(entry) = reader.next() {
        entries.push((entry.name.clone(), !entry.metadata.is_empty()));
    }
    Walked { entries, outcome }
}

/// A writer that does what `reaction` says as soon as the walk writes to it: the reader of the walk leaves, or cancels it.
struct Leaving {
    reaction: Box<dyn Fn() -> Option<std::io::Error> + Send>,
}

impl AsyncWrite for Leaving {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        match (self.reaction)() {
            Some(error) => Poll::Ready(Err(error)),
            None => Poll::Ready(Ok(buffer.len())),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Copies of the metadata of a stored object in `count` directories `<parent>/obj-NNNN` of the first drive, and an object
/// that sorts after them: a walk that is long enough to be interrupted in the directory.
async fn crowded_drive(tag: &str, parent: &str, count: usize) -> Cluster {
    let cluster = Cluster::start_unversioned(tag, 1).await;
    cluster.put_null(0, "seed", 10).await;
    let metadata = std::fs::read(bucket_directory(&cluster).join("seed").join("xl.meta")).expect("the metadata of the seed object");
    for index in 0..count {
        let directory = bucket_directory(&cluster).join(parent).join(format!("obj-{index:04}"));
        std::fs::create_dir_all(&directory).expect("directory");
        std::fs::write(directory.join("xl.meta"), &metadata).expect("metadata");
    }
    cluster.put_null(0, "zzz-after", 10).await;
    cluster
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_whose_latest_version_is_a_delete_marker_does_not_count_toward_the_limit_of_a_walk() {
    let cluster = Cluster::start("wd-limit", 1).await;
    cluster.put_version(0, "a", V1, 300).await;
    cluster.marker_in(0, "a", 200).await;
    for name in ["b", "c", "d"] {
        cluster.put_version(0, name, V1, 100).await;
    }
    let drive = first_drive(&cluster);

    let walked = walk(&drive, WalkDirOptions { limit: 2, ..options("") }).await;

    walked.outcome.as_ref().expect("the walk stops at its limit without an error");
    assert_eq!(walked.objects(), ["a", "b", "c"], "the hidden object is passed on without being counted: two visible objects were asked for");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walk_whose_context_is_canceled_while_it_streams_ends_with_the_cancellation() {
    let cluster = crowded_drive("wd-cancel", "dir", 700).await;
    let drive = first_drive(&cluster);
    let ctx = Ctx::background().child();
    let canceling = ctx.clone();
    let mut writer = Leaving {
        reaction: Box::new(move || {
            canceling.cancel();
            None
        }),
    };

    let outcome = drive.walk_dir(&ctx, options(""), &mut writer).await;

    let error = outcome.expect_err("the walk is canceled in the directory that precedes the last object");
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walk_whose_reader_leaves_in_the_middle_of_a_directory_ends_with_an_error_at_the_next_object() {
    let cluster = crowded_drive("wd-departed", "dir", 700).await;
    let drive = first_drive(&cluster);
    let mut writer = Leaving { reaction: Box::new(|| Some(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the reader went away"))) };

    let outcome = drive.walk_dir(&Ctx::background(), options(""), &mut writer).await;

    let error = outcome.expect_err("the stream could not be delivered");
    assert!(!s3lite_ctx::is_canceled(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_base_directory_that_holds_nothing_but_a_directory_named_like_the_metadata_file_is_empty() {
    let cluster = Cluster::start_unversioned("wd-fake-metadata", 1).await;
    std::fs::create_dir_all(bucket_directory(&cluster).join("fake").join("xl.meta")).expect("directory");
    let drive = first_drive(&cluster);

    let walked = walk(&drive, options("fake/")).await;

    walked.outcome.as_ref().expect("nothing to report, nothing wrong");
    assert!(walked.entries.is_empty(), "{:?}", walked.entries);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walk_of_a_file_where_a_directory_was_expected_lists_nothing() {
    let cluster = Cluster::start_unversioned("wd-file", 1).await;
    cluster.put_null(0, "plain", 10).await;
    std::fs::write(bucket_directory(&cluster).join("stray"), b"not a directory").expect("file");
    let drive = first_drive(&cluster);

    let walked = walk(&drive, options("stray/")).await;

    walked.outcome.as_ref().expect("a walk lists what it can: here nothing");
    assert!(walked.entries.is_empty(), "{:?}", walked.entries);
    let whole = walk(&drive, options("")).await;
    assert_eq!(whole.objects(), ["plain"], "the stray file is no object");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forward_marker_below_a_base_directory_without_a_slash_does_not_hide_its_content() {
    let cluster = Cluster::start_unversioned("wd-forward", 1).await;
    cluster.put_null(0, "d/e/f/g", 10).await;
    let drive = first_drive(&cluster);

    let walked = walk(&drive, WalkDirOptions { forward_to: "d/e/f/g".to_string(), ..options("d/e") }).await;

    walked.outcome.as_ref().expect("the walk");
    assert_eq!(walked.objects(), ["d/e/f/g"]);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_walk_skips_an_object_whose_metadata_cannot_be_opened_and_lists_the_others() {
    let cluster = Cluster::start_unversioned("wd-loop", 1).await;
    cluster.put_null(0, "good", 10).await;
    let broken = bucket_directory(&cluster).join("loop");
    std::fs::create_dir_all(&broken).expect("directory");
    // a link to itself: opening it fails with a loop of links
    std::os::unix::fs::symlink("xl.meta", broken.join("xl.meta")).expect("link");
    let drive = first_drive(&cluster);

    let walked = walk(&drive, options("")).await;

    walked.outcome.as_ref().expect("the walk");
    assert_eq!(walked.objects(), ["good"]);
    assert!(!walked.names().contains(&"loop/"), "{:?}", walked.names());
}
