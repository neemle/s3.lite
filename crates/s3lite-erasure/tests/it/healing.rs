//! Which drives hold the newest copy of an object (`list_online_disks`) and what state its parts are in on each of them
//! (`check_object_with_all_parts`), against real shard files that are corrupted, truncated or removed on disk.
use crate::common::{Drive, apis, ctx, open_drives, shard_io, version_of};
use s3lite_admin_types::{HealScanMode, HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN};
use s3lite_erasure::cmd::{
    check_object_with_all_parts, close_bitrot_writers, count_part_not_success, filter_online_disks_inplace, list_online_disks, new_bitrot_writer,
    new_erasure, read_all_file_info, write_all_metadata, EncodeSink, MetaTarget, PartsAudit, VersionSource, TIME_SENTINEL,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    FileInfo, StorageError as SE, CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS,
    CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use std::collections::HashMap;
use std::sync::Arc;

const BUCKET: &str = "bucket";
const OBJECT: &str = "obj";
const DATA_DIR: &str = "00000000-0000-0000-0000-000000000001";
const BLOCK: i64 = 128;
const SIZE: usize = 300;

type Disks = Vec<Option<Arc<dyn StorageAPI>>>;

fn timestamp_at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

fn some(error: SE) -> Option<anyhow::Error> {
    Some(anyhow::Error::new(error))
}

fn copies(secs: i64) -> Vec<FileInfo> {
    (0..6)
        .map(|index| {
            let mut copy = version_of(OBJECT, 100, secs);
            copy.erasure.index = index + 1;
            copy
        })
        .collect()
}

#[test]
fn the_drives_with_the_common_mod_time_and_a_valid_copy_stay_online() {
    let drives = open_drives("online", 6);
    let disks = apis(&drives);
    let mut metas = copies(1000);
    metas[3] = FileInfo { mod_time: timestamp_at(1000), ..Default::default() }; // the right time, no valid erasure info
    metas[4].mod_time = timestamp_at(900); // an older copy
    let mut errs: Vec<Option<anyhow::Error>> = (0..6).map(|_| None).collect();
    errs[5] = some(SE::DiskNotFound);
    let (online, mod_time, etag) = list_online_disks(&disks, &metas, &errs, 3);
    assert_eq!((mod_time, etag.as_str()), (timestamp_at(1000), ""));
    let present: Vec<bool> = online.iter().map(Option::is_some).collect();
    assert_eq!(present, vec![true, true, true, false, false, false]);
    assert!(Arc::ptr_eq(online[1].as_ref().unwrap(), disks[1].as_ref().unwrap()));
}

#[test]
fn without_a_common_mod_time_the_etag_of_the_copies_in_quorum_decides() {
    let drives = open_drives("online-etag", 6);
    let disks = apis(&drives);
    let mut metas = copies(0);
    for (index, meta) in metas.iter_mut().enumerate() {
        meta.mod_time = timestamp_at(1000 + index as i64); // no two copies agree on the time
        meta.version_id = String::new(); // the null version
    }
    metas[2].metadata.insert("etag".to_string(), "other".to_string());
    let mut errs: Vec<Option<anyhow::Error>> = (0..6).map(|_| None).collect();
    errs[0] = some(SE::FileNotFound);
    metas[0] = FileInfo::default(); // a drive that failed answers without metadata
    let (online, mod_time, etag) = list_online_disks(&disks, &metas, &errs, 4);
    assert_eq!((mod_time, etag.as_str()), (*TIME_SENTINEL, "etag-1"));
    let present: Vec<bool> = online.iter().map(Option::is_some).collect();
    assert_eq!(present, vec![false, true, false, true, true, true], "the copies with the common etag, not the failed one");

    // too many different versions: the etags do not count and nothing is online
    for (index, meta) in metas.iter_mut().enumerate() {
        meta.version_id = format!("00000000-0000-4000-8000-00000000000{index}");
    }
    let (online, mod_time, etag) = list_online_disks(&disks, &metas, &errs, 4);
    assert_eq!((mod_time, etag.as_str()), (*TIME_SENTINEL, ""));
    assert!(online.iter().all(Option::is_none));
}

#[test]
fn drives_with_an_older_xl_meta_format_leave_the_online_set() {
    let drives = open_drives("online-xlv1", 3);
    let mut online = apis(&drives);
    let metas: Vec<FileInfo> = (0..3).map(|index| FileInfo { xlv1: index == 2, ..version_of(OBJECT, 10, 1) }).collect();
    filter_online_disks_inplace(&version_of(OBJECT, 10, 1), &metas, &mut online);
    assert_eq!(online.iter().map(Option::is_some).collect::<Vec<_>>(), vec![true, true, false]);
}

#[test]
fn the_parts_that_are_not_a_success_are_counted() {
    assert_eq!(count_part_not_success(&[CHECK_PART_SUCCESS, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_UNKNOWN]), 3);
    assert_eq!(count_part_not_success(&[]), 0);
}

/// An object of `SIZE` bytes erasure coded onto six drives (shard files under the data dir) with its xl.meta on each.
struct Stored {
    drives: Vec<Drive>,
    disks: Disks,
}

impl Stored {
    fn part_path(&self, drive: usize) -> std::path::PathBuf {
        self.drives[drive].path(&format!("{BUCKET}/{OBJECT}/{DATA_DIR}/part.1"))
    }
}

async fn stored(tag: &str, size: usize) -> Stored {
    let drives = open_drives(tag, 6);
    for drive in &drives {
        drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    }
    let disks = apis(&drives);
    let erasure = new_erasure(&ctx(), 4, 2, BLOCK).unwrap();
    let file_path = format!("{OBJECT}/{DATA_DIR}/part.1");
    let length = erasure.shard_file_size(size as i64);
    let mut writers: Vec<_> = drives
        .iter()
        .map(|drive| {
            let spec = s3lite_erasure::cmd::ShardFileSpec { origvolume: BUCKET, volume: BUCKET, file_path: &file_path, length, shard_size: erasure.shard_size() };
            Some(new_bitrot_writer(drive.api(), &spec, shard_io()))
        })
        .collect();
    let data: Vec<u8> = (0..size).map(|index| (index * 7 % 251) as u8).collect();
    let mut source = std::io::Cursor::new(data);
    let mut buffer = vec![0u8; BLOCK as usize];
    erasure.encode_value(&ctx(), &mut source, EncodeSink { writers: &mut writers, quorum: 6 }, &mut buffer).await.unwrap();
    assert!(close_bitrot_writers(&mut writers).await.iter().all(Option::is_none));

    let mut file_info = version_of(OBJECT, size as i64, 1000);
    file_info.erasure.block_size = BLOCK;
    let files = vec![file_info; 6];
    let (_, error) = write_all_metadata(&ctx(), &disks, MetaTarget { origbucket: "", bucket: BUCKET, prefix: OBJECT, quorum: 4 }, &files).await;
    assert!(error.is_none(), "{error:?}");
    Stored { drives, disks }
}

/// What the audit works on: the drives, the xl.meta each of them answered and the error of that answer.
struct Inputs {
    online: Disks,
    metas: Vec<FileInfo>,
    errs: Vec<Option<anyhow::Error>>,
    latest: FileInfo,
    by_etag: bool,
}

async fn inputs(stored: &Stored) -> Inputs {
    let (metas, errs) = read_all_file_info(&ctx(), &stored.disks, &VersionSource { origbucket: "", bucket: BUCKET, object: OBJECT, version_id: "", read_data: false, healing: false }).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    Inputs { online: stored.disks.clone(), latest: metas[0].clone(), metas, errs, by_etag: false }
}

struct Audited {
    by_disk: HashMap<usize, Vec<i32>>,
    by_part: HashMap<usize, Vec<i32>>,
    online: Disks,
    metas: Vec<FileInfo>,
}

async fn audit(mut input: Inputs, scan_mode: HealScanMode) -> Audited {
    let audit = PartsAudit { latest_meta: &input.latest, filter_by_e_tag: input.by_etag, bucket: BUCKET, object: OBJECT, scan_mode };
    let (by_disk, by_part) = check_object_with_all_parts(&ctx(), &mut input.online, &mut input.metas, &input.errs, &audit).await;
    Audited { by_disk, by_part, online: input.online, metas: input.metas }
}

fn statuses(audited: &Audited) -> Vec<i32> {
    (0..6).map(|disk| audited.by_disk[&disk][0]).collect()
}

fn all(status: i32) -> Vec<i32> {
    vec![status; 6]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn intact_parts_are_a_success_on_every_drive_in_both_scan_modes() {
    let stored = stored("audit-ok", SIZE).await;
    for mode in [HEAL_NORMAL_SCAN, HEAL_DEEP_SCAN] {
        let audited = audit(inputs(&stored).await, mode).await;
        assert_eq!(statuses(&audited), all(CHECK_PART_SUCCESS), "{mode:?}");
        assert_eq!(audited.by_part[&0], all(CHECK_PART_SUCCESS));
        assert_eq!(audited.online.iter().filter(|disk| disk.is_some()).count(), 6);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_deep_scan_finds_a_flipped_byte() {
    let stored = stored("audit-flip", SIZE).await;
    let mut raw = std::fs::read(stored.part_path(2)).unwrap();
    raw[40] ^= 0x01;
    std::fs::write(stored.part_path(2), raw).unwrap();
    let normal = audit(inputs(&stored).await, HEAL_NORMAL_SCAN).await;
    assert_eq!(statuses(&normal), all(CHECK_PART_SUCCESS), "the normal scan only looks at the sizes");
    let deep = audit(inputs(&stored).await, HEAL_DEEP_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[2] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&deep), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_or_truncated_part_file_is_found_by_both_scan_modes() {
    let stored = stored("audit-gone", SIZE).await;
    std::fs::remove_file(stored.part_path(3)).unwrap();
    std::fs::OpenOptions::new().write(true).open(stored.part_path(5)).unwrap().set_len(10).unwrap();
    for mode in [HEAL_NORMAL_SCAN, HEAL_DEEP_SCAN] {
        let audited = audit(inputs(&stored).await, mode).await;
        assert_eq!(
            statuses(&audited),
            vec![CHECK_PART_SUCCESS, CHECK_PART_SUCCESS, CHECK_PART_SUCCESS, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_FILE_CORRUPT],
            "{mode:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_without_the_volume_fails_every_part_with_the_error_of_the_drive() {
    let stored = stored("audit-volume", SIZE).await;
    let before = inputs(&stored).await;
    std::fs::remove_dir_all(stored.drives[1].path(BUCKET)).unwrap();
    let audited = audit(before, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[1] = CHECK_PART_VOLUME_NOT_FOUND;
    assert_eq!(statuses(&audited), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offline_failed_and_outdated_drives_fail_all_their_parts() {
    let stored = stored("audit-meta", SIZE).await;
    let mut input = inputs(&stored).await;
    input.online[4] = None; // offline
    input.errs[5] = some(SE::FileNotFound); // the read of its xl.meta failed and left no metadata
    input.metas[5] = FileInfo::default();
    input.metas[1].mod_time = timestamp_at(900); // an outdated copy
    input.metas[0].data_dir = "00000000-0000-0000-0000-000000000002".to_string(); // a different data dir: outdated as well
    input.latest = input.metas[2].clone();
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    assert_eq!(
        statuses(&audited),
        vec![CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_CORRUPT, CHECK_PART_SUCCESS, CHECK_PART_SUCCESS, CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_NOT_FOUND]
    );
    assert_eq!(audited.online.iter().map(Option::is_some).collect::<Vec<_>>(), vec![false, false, true, true, false, true], "outdated drives are no longer online");
    assert!(!audited.metas[1].is_valid(), "and their metadata is reset");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_quorum_etag_the_etag_decides_which_copies_are_outdated() {
    let stored = stored("audit-etag", SIZE).await;
    let mut input = inputs(&stored).await;
    input.by_etag = true;
    input.metas[2].metadata.insert("etag".to_string(), "other".to_string());
    input.metas[3].mod_time = timestamp_at(900); // the mod time is not compared when the etag is
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[2] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_with_another_number_of_parts_is_corrupt() {
    let stored = stored("audit-parts", SIZE).await;
    let mut input = inputs(&stored).await;
    let extra = input.metas[2].parts[0].clone();
    input.metas[2].parts.push(extra);
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[2] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_that_disagrees_with_the_layout_is_corrupt_only_when_the_layouts_can_be_trusted() {
    let stored = stored("audit-layout", SIZE).await;

    // one copy claims a 2+2 layout on six drives
    let mut input = inputs(&stored).await;
    input.metas[3].erasure.data_blocks = 2;
    input.metas[3].erasure.parity_blocks = 2;
    input.metas[3].erasure.distribution = vec![1, 2, 3, 4];
    input.metas[1].erasure.index = 0; // and one that is not valid at all
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[1] = CHECK_PART_FILE_CORRUPT;
    want[3] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);

    // the same claim next to four copies whose index does not match their slot: the layouts cannot be trusted
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas[..4] {
        meta.erasure.index = 6;
    }
    input.metas[5].erasure.data_blocks = 2;
    input.metas[5].erasure.parity_blocks = 2;
    input.metas[5].erasure.distribution = vec![1, 2, 3, 4];
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    assert_eq!(statuses(&audited), all(CHECK_PART_SUCCESS), "nothing is dropped on the word of an unreliable layout");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_markers_and_tiered_versions_have_no_data_to_check() {
    let stored = stored("audit-nodata", SIZE).await;
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.transition_status = "complete".to_string();
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_DEEP_SCAN).await;
    assert_eq!(statuses(&audited), all(CHECK_PART_UNKNOWN), "tiered: the data is on the remote tier, nothing was checked");

    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.deleted = true;
        meta.parts = Vec::new();
        meta.size = 0;
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_DEEP_SCAN).await;
    assert!(audited.by_part.is_empty());
    assert!(audited.by_disk.values().all(Vec::is_empty), "a delete marker has no parts");
    assert_eq!(audited.online.iter().filter(|disk| disk.is_some()).count(), 6);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inline_data_is_verified_in_the_metadata_itself() {
    let stored = stored("audit-inline", SIZE).await;
    let mut input = inputs(&stored).await;
    for (index, meta) in input.metas.iter_mut().enumerate() {
        meta.data = Some(std::fs::read(stored.part_path(index)).unwrap());
    }
    input.metas[4].data.as_mut().unwrap()[33] ^= 0x80;
    // the drives hold nothing for the audit to look at
    for index in 0..6 {
        std::fs::remove_file(stored.part_path(index)).unwrap();
    }
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[4] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);

    // an object of zero bytes keeps its part entry and no data
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.size = 0;
        meta.parts[0].size = 0;
        meta.data = None;
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    assert_eq!(statuses(&audited), all(CHECK_PART_SUCCESS));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_refuses_to_check_the_parts_fails_all_of_them() {
    let stored = stored("audit-refused", SIZE).await;
    let mut input = inputs(&stored).await;
    input.metas[3].parts[0].size = -1; // the drive refuses a negative part size
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[3] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_of_zero_bytes_without_parts_has_nothing_to_check() {
    let stored = stored("audit-empty", SIZE).await;
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.size = 0;
        meta.parts = Vec::new();
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    assert!(audited.by_disk.values().all(Vec::is_empty) && audited.by_part.is_empty());
}
