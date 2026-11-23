//! Quorum arithmetic over per-drive answers: error reduction, common time / ETag / parity, the object quorum from
//! xl.meta copies, the disk shuffle and the part-size helper.
use crate::common::{apis, ctx, open_drives};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_erasure::cmd::{
    common_e_tag, common_parity, common_time, disk_count, eval_disks, list_object_parities, OBJECT_OP_IGNORED_ERRS, object_quorum_from_meta,
    reduce_errs, reduce_read_quorum_errs, reduce_write_quorum_errs, shuffle_check_parts, shuffle_disks, shuffle_with_dist, TIME_SENTINEL,
};
use s3lite_errkit::ErrMatch;
use s3lite_testkit::catch_panic;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{new_file_info, FileInfo, StorageError as SE};
use s3lite_types::domain::types::ErasureError;

fn some(entry: SE) -> Option<anyhow::Error> {
    Some(anyhow::Error::new(entry))
}

fn timestamp_at(sec: i64) -> Timestamp {
    Timestamp::from_unix(sec, 0).unwrap()
}

#[test]
fn reduce_errs_picks_the_most_frequent_answer_and_prefers_success_on_ties() {
    let mut errs = vec![
        None,
        some(SE::DiskNotFound),
        some(SE::DiskNotFound),
        None,
        some(SE::FileNotFound),
    ];
    let (n, entry) = reduce_errs(&mut errs, &[]);
    assert_eq!(n, 2);
    assert!(entry.is_none(), "a tie between success and an error is resolved to success");

    let mut errs = vec![some(SE::DiskNotFound), some(SE::DiskNotFound), None];
    let (n, entry) = reduce_errs(&mut errs, &[]);
    assert_eq!(n, 2);
    assert!(SE::DiskNotFound.matches(&entry.unwrap()));
}

#[test]
fn reduce_errs_skips_ignored_errors() {
    let mut errs = vec![
        some(SE::DiskNotFound),
        some(SE::DiskNotFound),
        some(SE::DiskNotFound),
        None,
    ];
    let (n, entry) = reduce_errs(&mut errs, &OBJECT_OP_IGNORED_ERRS);
    assert_eq!((n, entry.is_none()), (1, true), "offline drives do not vote");
}

#[test]
fn quorum_reducers_return_the_quorum_error_when_the_vote_is_too_thin() {
    let mut errs = vec![
        None,
        None,
        some(SE::FileNotFound),
        some(SE::FileNotFound),
        some(SE::DiskNotFound),
    ];
    let entry = reduce_read_quorum_errs(&ctx(), &mut errs, &[], 3).expect("2 votes are below quorum 3");
    assert!(ErasureError::ReadQuorum.matches(&entry), "{entry:?}");
    let entry = reduce_write_quorum_errs(&ctx(), &mut errs, &[], 3).expect("below write quorum");
    assert!(ErasureError::WriteQuorum.matches(&entry), "{entry:?}");
    assert!(
        reduce_read_quorum_errs(&ctx(), &mut errs, &[], 2).is_none(),
        "success wins a tie at quorum 2"
    );
}

#[test]
fn a_cancelled_context_beats_the_vote() {
    let test_ctx = ctx();
    test_ctx.cancel();
    let test_reduce_read_quorum_errs = reduce_read_quorum_errs(&test_ctx, &mut [None, None, None], &[], 1).expect("cancelled");
    assert!(s3lite_ctx::is_canceled(&test_reduce_read_quorum_errs), "{test_reduce_read_quorum_errs:?}");
}

#[test]
fn common_time_needs_quorum_ignores_the_sentinel_and_prefers_the_latest_of_a_tie() {
    let times = vec![timestamp_at(100), timestamp_at(100), timestamp_at(100), timestamp_at(200), TIME_SENTINEL.clone()];
    assert_eq!(common_time(&times, 3), timestamp_at(100));
    assert_eq!(common_time(&times, 4), *TIME_SENTINEL, "no time occurs 4 times");
    assert_eq!(
        common_time(&vec![TIME_SENTINEL.clone(); 4], 1),
        *TIME_SENTINEL,
        "only sentinels: nothing common"
    );
    assert_eq!(common_time(&[timestamp_at(100), timestamp_at(200), timestamp_at(100), timestamp_at(200)], 2), timestamp_at(200), "equally frequent: the latest wins");
    assert_eq!(common_time(&[timestamp_at(300), timestamp_at(100), timestamp_at(100), timestamp_at(200), timestamp_at(200)], 2), timestamp_at(200), "the latest of the most frequent, not the latest overall");
}

#[test]
fn common_etag_needs_quorum_ignores_empty_and_keeps_the_first_of_a_tie() {
    let etags: Vec<String> = ["a", "a", "b", "", ""].iter().map(std::string::ToString::to_string).collect();
    assert_eq!(common_e_tag(&etags, 2), "a");
    assert_eq!(common_e_tag(&etags, 3), "");
    let tie: Vec<String> = ["b", "a", "a", "b"].iter().map(std::string::ToString::to_string).collect();
    assert_eq!(common_e_tag(&tie, 2), "b", "the etag seen first wins a tie");
    assert_eq!(common_e_tag(&[String::new(), String::new()], 0), "", "no etag at all");
}

#[test]
fn common_parity_requires_enough_shards_for_read_quorum() {
    // 6 drives, 4 of them say parity 2 (read quorum 4): accepted
    assert_eq!(common_parity(&[2, 2, 2, 2, -1, 3]), 2);
    // only 3 say parity 2 (needs 4): nothing usable
    assert_eq!(common_parity(&[2, 2, 2, -1, -1, 3]), -1);
    // parity 0 marks delete markers: a simple majority is enough
    assert_eq!(common_parity(&[0, 0, 0, 0]), 0);
    assert_eq!(common_parity(&[0, 0, 0, 1, 2, 3]), -1, "three of six is no majority of delete markers");
    // two parities with a quorum each: the one with more copies wins
    assert_eq!(common_parity(&[3, 3, 3, 4, 4, -1]), 3);
    assert_eq!(common_parity(&[]), -1);
}

fn metas(n: usize, data: isize, parity: isize) -> Vec<FileInfo> {
    (0..n)
        .map(|i| {
            let mut file_info = new_file_info("obj", data, parity);
            file_info.volume = "bucket".to_string();
            file_info.name = "obj".to_string();
            file_info.size = 100;
            file_info.erasure.index = i + 1;
            file_info.data_dir = "00000000-0000-0000-0000-000000000001".to_string();
            file_info
        })
        .collect()
}

#[test]
fn object_quorum_comes_from_the_common_parity() {
    let ms = metas(6, 4, 2);
    let mut errs: Vec<Option<anyhow::Error>> = (0..6).map(|_| None).collect();
    assert_eq!(list_object_parities(&ms, &errs), vec![2; 6]);
    let (rq, wq) = object_quorum_from_meta(&ctx(), &ms, &mut errs, 2).unwrap();
    assert_eq!((rq, wq), (4, 4));

    // an even split adds one to the write quorum
    let ms = metas(4, 2, 2);
    let mut errs: Vec<Option<anyhow::Error>> = (0..4).map(|_| None).collect();
    assert_eq!(object_quorum_from_meta(&ctx(), &ms, &mut errs, 2).unwrap(), (2, 3));
}

#[test]
fn object_quorum_fails_without_enough_valid_copies() {
    let ms = metas(6, 4, 2);
    let mut errs: Vec<Option<anyhow::Error>> = (0..6).map(|_| None).collect();
    for i in 0..4 {
        errs[i] = some(SE::FileNotFound);
    }
    assert!(object_quorum_from_meta(&ctx(), &ms, &mut errs, 2).is_err());

    // all answers are fine but none carries valid erasure info
    let blank = vec![FileInfo::default(); 6];
    let mut none: Vec<Option<anyhow::Error>> = (0..6).map(|_| None).collect();
    assert!(object_quorum_from_meta(&ctx(), &blank, &mut none, 2).is_err());
}

#[test]
fn parity_zero_expects_every_copy() {
    let ms = metas(4, 4, 0);
    let mut errs: Vec<Option<anyhow::Error>> = (0..4).map(|_| None).collect();
    assert_eq!(object_quorum_from_meta(&ctx(), &ms, &mut errs, 0).unwrap(), (4, 4));
    errs[0] = some(SE::DiskNotFound);
    assert!(object_quorum_from_meta(&ctx(), &ms, &mut errs, 0).is_err());
}

#[test]
fn shuffles_place_element_i_at_distribution_minus_one() {
    let dist = vec![3usize, 1, 2];
    assert_eq!(
        shuffle_with_dist(&["a", "b", "c"].map(String::from), &dist),
        vec!["b", "c", "a"]
    );
    assert_eq!(shuffle_check_parts(&[10, 20, 30], &dist), vec![20, 30, 10]);
    let ds = open_drives("shuf", 3);
    let disks = apis(&ds);
    let shuffled = shuffle_disks(&disks, &dist);
    assert!(std::sync::Arc::ptr_eq(
        shuffled[0].as_ref().unwrap(),
        disks[1].as_ref().unwrap()
    ));
    assert!(std::sync::Arc::ptr_eq(
        shuffled[2].as_ref().unwrap(),
        disks[0].as_ref().unwrap()
    ));
    assert_eq!(disk_count(&shuffled), 3);
}

#[test]
fn eval_disks_drops_drives_with_errors_and_counts_the_rest() {
    let ds = open_drives("eval", 3);
    let disks = apis(&ds);
    let errs = vec![None, some(SE::DiskNotFound), None];
    let ok = eval_disks(&disks, &errs);
    assert_eq!(disk_count(&ok), 2);
    assert!(ok[1].is_none());
    assert_eq!(disk_count(&disks), 3);
    assert_eq!(disk_count(&[None, None]), 0);
}

#[test]
fn eval_disks_with_mismatched_lengths_does_not_panic() {
    let ds = open_drives("evalm", 3);
    let disks = apis(&ds);
    let outcome = catch_panic(|| eval_disks(&disks, &[None]).len());
    assert!(outcome.is_ok(), "mismatched lengths must not panic");
}

#[test]
fn an_empty_distribution_keeps_the_order() {
    assert_eq!(shuffle_check_parts(&[10, 20, 30], &[]), vec![10, 20, 30]);
    assert_eq!(shuffle_with_dist(&["a", "b"].map(String::from), &[]), vec!["a", "b"]);
}

#[test]
fn every_kind_of_copy_votes_for_its_own_parity() {
    let mut copies = metas(6, 4, 2);
    let mut errs: Vec<Option<anyhow::Error>> = (0..6).map(|_| None).collect();
    errs[1] = some(SE::FileNotFound); // the drive could not read it
    copies[2] = FileInfo::default(); // no valid erasure info
    copies[3].deleted = true; // a delete marker takes the highest parity
    copies[4].size = 0; // so does a zero byte object
    let mut tiered = metas(6, 5, 1);
    tiered[5].transition_status = "complete".to_string(); // read quorum N/2+1 on the xl.meta, never below the own parity
    copies[5] = tiered.remove(5);
    assert_eq!(list_object_parities(&copies, &errs), vec![2, -1, -1, 3, 3, 2]);
}

#[test]
fn the_object_quorum_follows_the_common_parity_of_delete_markers_too() {
    let mut markers = metas(4, 2, 2);
    for marker in &mut markers {
        marker.deleted = true;
    }
    let mut errs: Vec<Option<anyhow::Error>> = (0..4).map(|_| None).collect();
    assert_eq!(object_quorum_from_meta(&ctx(), &markers, &mut errs, 2).unwrap(), (2, 3), "markers vote N/2, which equals the data blocks");
}

#[test]
fn an_error_that_ties_with_success_loses_wherever_it_comes_first() {
    let (count, error) = reduce_errs(&mut [some(SE::DiskNotFound), None], &[]);
    assert_eq!(count, 1);
    assert!(error.is_none(), "{error:?}");
}

#[test]
fn cancellations_vote_together_however_they_are_wrapped() {
    let canceled = || anyhow::Error::from(s3lite_ctx::CtxError::Canceled);
    let mut errs = vec![Some(canceled()), Some(canceled().context("while reading")), None];
    let (count, error) = reduce_errs(&mut errs, &[]);
    assert_eq!(count, 2);
    assert!(s3lite_ctx::is_canceled(&error.unwrap()));
}
