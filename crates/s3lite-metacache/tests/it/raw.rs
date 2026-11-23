//! `list_path_raw`: the multi-drive listing that reads a walk stream from every drive, tells agreeing entries from
//! disagreeing ones and ends on a quorum of failed drives. The drives are scripted doubles of the drive interface; the
//! listing code, the pipes between walker and reader and the metacache stream reader are the real ones.
use anyhow::anyhow;
use crate::common::{ctx, dir, live, names, obj};
use s3lite_metacache::cmd::{MetaCacheEntries, MetaCacheEntry};
use s3lite_metacache::cmd::metacache_set::{ListPathRawOptions, list_path_raw};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::drives::{ScriptedDrive, as_drive};
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::storage_errors::StorageError;
use std::sync::{Arc, Mutex};

type Disks = Vec<Option<Arc<dyn StorageAPI>>>;

/// What the callbacks of one listing saw.
#[derive(Default)]
struct Seen {
    agreed: Vec<String>,
    /// The name every drive offered in each partial group ("" for a drive that offered nothing).
    partial: Vec<Vec<String>>,
    /// The errors of the drives at the moment of each partial group.
    partial_errors: Vec<Vec<bool>>,
    /// The errors every `finished` call received.
    finished: Vec<Vec<Option<String>>>,
}

fn recording_options(disks: Disks, min_disks: i32) -> (ListPathRawOptions, Arc<Mutex<Seen>>) {
    let seen: Arc<Mutex<Seen>> = Arc::default();
    let agreed_seen = seen.clone();
    let partial_seen = seen.clone();
    let finished_seen = seen.clone();
    let options = ListPathRawOptions {
        disks,
        bucket: "bucket".to_string(),
        min_disks,
        agreed: Some(Box::new(move |entry: MetaCacheEntry| -> BoxFuture<'static, ()> {
            agreed_seen.lock().unwrap().agreed.push(entry.name);
            Box::pin(async {})
        })),
        partial: Some(Box::new(move |entries: &mut MetaCacheEntries, errors: &[Option<anyhow::Error>]| -> BoxFuture<'static, ()> {
            let mut seen = partial_seen.lock().unwrap();
            seen.partial.push(entries.iter().map(|entry| entry.name.clone()).collect());
            seen.partial_errors.push(errors.iter().map(Option::is_some).collect());
            Box::pin(async {})
        })),
        finished: Some(Box::new(move |errors: &[Option<anyhow::Error>]| {
            finished_seen.lock().unwrap().finished.push(errors.iter().map(|error| error.as_ref().map(|error| format!("{error:#}"))).collect());
        })),
        ..Default::default()
    };
    (options, seen)
}

fn names_of(groups: &[Vec<String>]) -> Vec<Vec<&str>> {
    groups.iter().map(|group| group.iter().map(String::as_str).collect()).collect()
}

async fn same_listing(name: &str, names: &[&str]) -> Arc<ScriptedDrive> {
    ScriptedDrive::listing(name, names.iter().map(|entry| if entry.ends_with('/') { dir(entry) } else { live(entry) }).collect()).await
}

#[tokio::test]
async fn a_listing_without_drives_is_refused() {
    let error = list_path_raw(&ctx(), ListPathRawOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("0 drives provided"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_agree_deliver_every_entry_once_and_nothing_is_partial() {
    let drives = [same_listing("d0", &["a", "b/", "c"]).await, same_listing("d1", &["a", "b/", "c"]).await, same_listing("d2", &["a", "b/", "c"]).await];
    let (options, seen) = recording_options(drives.iter().map(as_drive).collect(), 2);
    list_path_raw(&ctx(), options).await.expect("a clean listing");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.agreed, ["a", "b/", "c"]);
    assert!(seen.partial.is_empty() && seen.finished.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_walk_request_of_the_options_reaches_every_drive() {
    let drives = [same_listing("d0", &["a"]).await, same_listing("d1", &["a"]).await];
    let (mut options, _) = recording_options(drives.iter().map(as_drive).collect(), 1);
    options.path = "dir/".to_string();
    options.recursive = true;
    options.filter_prefix = "pre".to_string();
    options.forward_to = "dir/m".to_string();
    options.per_disk_limit = 7;
    options.report_not_found = true;
    list_path_raw(&ctx(), options).await.unwrap();
    for drive in &drives {
        let requests = drive.requests();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!((request.bucket.as_str(), request.base_dir.as_str(), request.filter_prefix.as_str(), request.forward_to.as_str()), ("bucket", "dir/", "pre", "dir/m"));
        assert_eq!((request.recursive, request.report_not_found, request.limit), (true, true, 7));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_disagree_deliver_groups_in_name_order_with_the_drives_that_hold_each_name() {
    let drives = [same_listing("d0", &["a", "b"]).await, same_listing("d1", &["a", "c"]).await, same_listing("d2", &["b"]).await];
    let (options, seen) = recording_options(drives.iter().map(as_drive).collect(), 1);
    list_path_raw(&ctx(), options).await.unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen.agreed.is_empty(), "no entry is on every drive");
    assert_eq!(names_of(&seen.partial), [["a", "a", ""], ["b", "", "b"], ["", "c", ""]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_smaller_name_on_a_later_drive_replaces_the_group_of_the_earlier_drives() {
    let drives = [same_listing("d0", &["b"]).await, same_listing("d1", &["a"]).await];
    let (options, seen) = recording_options(drives.iter().map(as_drive).collect(), 1);
    list_path_raw(&ctx(), options).await.unwrap();
    assert_eq!(names_of(&seen.lock().unwrap().partial), [["", "a"], ["b", ""]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_name_with_different_versions_is_offered_as_one_partial_group() {
    let one = ScriptedDrive::listing("d0", vec![obj("k", &[(1, 100, false)])]).await;
    let two = ScriptedDrive::listing("d1", vec![obj("k", &[(1, 100, false), (2, 200, false)])]).await;
    let (options, seen) = recording_options(vec![as_drive(&one), as_drive(&two)], 1);
    list_path_raw(&ctx(), options).await.unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen.agreed.is_empty());
    assert_eq!(names_of(&seen.partial), [["k", "k"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_without_callbacks_just_consumes_the_streams() {
    let drives = [same_listing("d0", &["a", "b"]).await, same_listing("d1", &["a", "c"]).await];
    let options = ListPathRawOptions { disks: drives.iter().map(as_drive).collect(), min_disks: 1, ..Default::default() };
    list_path_raw(&ctx(), options).await.expect("callbacks are optional");
    let all_agree = ListPathRawOptions { disks: vec![as_drive(&same_listing("e0", &["a"]).await)], min_disks: 1, ..Default::default() };
    list_path_raw(&ctx(), all_agree).await.expect("callbacks are optional");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_drive_is_tolerated_within_the_quorum_and_reported_when_the_listing_ends() {
    let (d0, d1) = (same_listing("d0", &["a"]).await, same_listing("d1", &["a"]).await);
    let disks: Disks = vec![as_drive(&d0), as_drive(&d1), None];
    let (options, seen) = recording_options(disks, 2);
    list_path_raw(&ctx(), options).await.expect("two of three drives are enough");
    let seen = seen.lock().unwrap();
    assert_eq!(names_of(&seen.partial), [["a", "a", ""]], "a missing drive can never agree, so everything is partial");
    assert_eq!(seen.partial_errors, [[false, false, true]], "the missing drive is known to have failed");
    assert_eq!(seen.finished.len(), 1);
    let errors = &seen.finished[0];
    assert!(errors[0].is_none() && errors[1].is_none());
    let missing = errors[2].as_deref().expect("the missing drive reports why");
    assert!(missing.contains("drive: <nil> returned err"), "{missing}");
}

#[tokio::test(flavor = "multi_thread")]
async fn more_failed_drives_than_the_quorum_allows_end_the_listing_with_all_their_errors() {
    let healthy = same_listing("d0", &["a"]).await;
    let (first, second) = (ScriptedDrive::broken("d1", "first disk exploded"), ScriptedDrive::broken("d2", "second disk exploded"));
    let (options, seen) = recording_options(vec![as_drive(&healthy), as_drive(&first), as_drive(&second)], 2);
    let error = list_path_raw(&ctx(), options).await.unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("drive: d1 returned err") && text.contains("first disk exploded"), "{text}");
    assert!(text.contains("drive: d2 returned err") && text.contains("second disk exploded"), "{text}");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.finished.len(), 1, "the failure is reported to the finished callback too");
    assert!(seen.finished[0][0].is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_without_the_volume_end_the_listing_with_volume_not_found() {
    let drives = [ScriptedDrive::failing("d0", || StorageError::VolumeNotFound), ScriptedDrive::failing("d1", || StorageError::VolumeNotFound), ScriptedDrive::failing("d2", || StorageError::VolumeNotFound)];
    let (options, seen) = recording_options(drives.iter().map(as_drive).collect(), 2);
    let error = list_path_raw(&ctx(), options).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound), "{error:#}");
    assert!(seen.lock().unwrap().finished.is_empty(), "not finding the volume is not a failure of the drives");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_without_the_path_end_the_listing_with_file_not_found_unless_enough_have_it() {
    let no_path = |name: &str| ScriptedDrive::failing(name, || StorageError::FileNotFound);

    // every drive lacks the path
    let (options, _) = recording_options(vec![as_drive(&no_path("d0")), as_drive(&no_path("d1"))], 2);
    let error = list_path_raw(&ctx(), options).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "{error:#}");

    // two of four lack it and two listings are needed: exactly at the limit, the path does not exist
    let disks = vec![as_drive(&no_path("d2")), as_drive(&same_listing("d3", &["a"]).await), as_drive(&same_listing("d4", &["a"]).await), as_drive(&no_path("d5"))];
    let (options, _) = recording_options(disks, 2);
    assert!(s3lite_errkit::has(&list_path_raw(&ctx(), options).await.unwrap_err(), &StorageError::FileNotFound));

    // one of three lacks it and one listing is enough: that drive is just empty
    let disks = vec![as_drive(&no_path("d6")), as_drive(&same_listing("d7", &["a"]).await), as_drive(&same_listing("d8", &["a"]).await)];
    let (options, seen) = recording_options(disks, 1);
    list_path_raw(&ctx(), options).await.expect("a drive without the path is just empty");
    assert_eq!(names_of(&seen.lock().unwrap().partial), [["", "a", "a"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_dies_mid_stream_is_dropped_from_the_later_rounds() {
    let meta = live("a").metadata;
    let dying = ScriptedDrive::cut_short("d0", &[("a", &meta)], || StorageError::FaultyDisk);
    let healthy = same_listing("d1", &["a", "b", "c"]).await;
    let (options, seen) = recording_options(vec![as_drive(&dying), as_drive(&healthy)], 1);
    list_path_raw(&ctx(), options).await.expect("one healthy drive is enough");
    let seen = seen.lock().unwrap();
    assert_eq!((seen.agreed.clone(), names_of(&seen.partial)), (vec!["a".to_string()], vec![vec!["", "b"], vec!["", "c"]]), "both drives listed the first entry before one died");
    assert_eq!(names_of(&seen.partial), [["", "b"], ["", "c"]], "after the first round only the healthy drive lists");
    assert_eq!(seen.partial_errors, [[true, false], [true, false]]);
    let errors = &seen.finished[0];
    let dead = errors[0].as_deref().expect("the dying drive reports why");
    assert!(dead.contains("drive: d0 returned err"), "{dead}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_with_a_storage_error_is_replaced_by_the_first_online_fallback_drive() {
    let failing = ScriptedDrive::failing("d0", || StorageError::DiskNotFound);
    let healthy = same_listing("d1", &["a", "b"]).await;
    let offline = same_listing("f0", &["x"]).await.offline();
    let still_failing = ScriptedDrive::failing("f2", || StorageError::FaultyDisk);
    let spare = same_listing("f3", &["a", "b"]).await;
    let unused = same_listing("f4", &["z"]).await;
    let (mut options, seen) = recording_options(vec![as_drive(&failing), as_drive(&healthy)], 2);
    options.fallback_disks = vec![as_drive(&offline), None, as_drive(&still_failing), as_drive(&spare), as_drive(&unused)];
    list_path_raw(&ctx(), options).await.expect("the spare drive takes over");
    assert_eq!(seen.lock().unwrap().agreed, ["a", "b"], "both drives list the same entries");
    assert!(!offline.was_walked(), "an offline drive is not used as a fallback");
    assert!(still_failing.was_walked(), "a failing fallback is passed over");
    assert!(spare.was_walked());
    assert!(!unused.was_walked(), "the fallbacks after the working one stay unused");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_working_fallback_the_drive_stays_failed() {
    let failing = ScriptedDrive::failing("d0", || StorageError::DiskNotFound);
    let healthy = same_listing("d1", &["a"]).await;
    let (mut options, seen) = recording_options(vec![as_drive(&failing), as_drive(&healthy)], 1);
    options.fallback_disks = vec![None];
    list_path_raw(&ctx(), options).await.expect("one drive is enough");
    assert_eq!(seen.lock().unwrap().finished.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_storage_errors_hand_the_walk_to_a_fallback_drive() {
    let broken = ScriptedDrive::broken("d0", "not a storage error");
    let healthy = same_listing("d1", &["a"]).await;
    let spare = same_listing("f0", &["a"]).await;
    let (mut options, _) = recording_options(vec![as_drive(&broken), as_drive(&healthy)], 1);
    options.fallback_disks = vec![as_drive(&spare)];
    list_path_raw(&ctx(), options).await.unwrap();
    assert!(!spare.was_walked());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_canceled_context_stops_the_listing_with_its_error() {
    let drives = [same_listing("d0", &["a", "b", "c"]).await, same_listing("d1", &["a", "b", "c"]).await];
    let context = Ctx::background().child();
    let (mut options, _) = recording_options(drives.iter().map(as_drive).collect(), 1);
    let canceler = context.clone();
    options.agreed = Some(Box::new(move |_entry: MetaCacheEntry| -> BoxFuture<'static, ()> {
        canceler.cancel();
        Box::pin(async {})
    }));
    let error = list_path_raw(&context, options).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("cancel"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_never_answer_are_released_when_the_listing_ends() {
    let hanging = ScriptedDrive::hanging("d0");
    let broken = ScriptedDrive::broken("d1", "gone");
    let (options, _) = recording_options(vec![as_drive(&hanging), as_drive(&broken)], 2);
    let context = Ctx::background().child();
    let canceler = context.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        canceler.cancel();
    });
    let error = list_path_raw(&context, options).await.unwrap_err();
    assert!(format!("{error:#}").contains("drive: d0 returned err"), "the hanging drive ended with the cancellation: {error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_without_the_volume_is_tolerated_while_enough_drives_have_it() {
    let missing = ScriptedDrive::failing("d0", || StorageError::VolumeNotFound);
    let drives = [same_listing("d1", &["a"]).await, same_listing("d2", &["a"]).await, same_listing("d3", &["a"]).await];
    let mut disks: Disks = vec![as_drive(&missing)];
    disks.extend(drives.iter().map(as_drive));
    let (options, seen) = recording_options(disks, 2);
    list_path_raw(&ctx(), options).await.expect("three of four drives list");
    assert_eq!(names_of(&seen.lock().unwrap().partial), [["", "a", "a", "a"]]);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_drives_are_tolerated_without_a_finished_callback() {
    let healthy = same_listing("d0", &["a"]).await;
    let broken = ScriptedDrive::broken("d1", "gone");
    let options = ListPathRawOptions { disks: vec![as_drive(&healthy), as_drive(&broken)], min_disks: 1, ..Default::default() };
    list_path_raw(&ctx(), options).await.expect("one drive is enough");
}
