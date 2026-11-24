use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, once};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef};
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{FileInfo, ObjectInfo, RawFileInfo, StorageError};
use std::collections::HashSet;

fn ids(list: &[&str]) -> HashSet<String> {
    list.iter().map(ToString::to_string).collect()
}

fn version_of(id: &str, mod_time: s3lite_time::Timestamp, size: i64) -> DeleteAllVersion {
    DeleteAllVersion { id: id.to_string(), copies: vec![DeleteAllCopy { pool: 0, fi: FileInfo { version_id: id.to_string(), mod_time, size, ..Default::default() } }] }
}

fn approved(id: &str, mod_time: s3lite_time::Timestamp, size: i64) -> ObjectInfo {
    ObjectInfo { version_id: id.to_string(), mod_time, size, ..Default::default() }
}

#[test]
fn a_history_is_approved_only_when_every_version_is_the_one_that_was_approved() {
    let now = s3lite_time::Timestamp::now();
    let history = vec![version_of(V1, now, 5)];
    assert!(delete_all_approved(&history, &[approved(V1, now, 5)]));
    assert!(!delete_all_approved(&history, &[]), "another number of versions");
    assert!(!delete_all_approved(&history, &[approved(V2, now, 5)]), "another version");
    assert!(!delete_all_approved(&history, &[approved(V1, now - std::time::Duration::from_secs(5), 5)]), "another write of the version");
    assert!(!delete_all_approved(&history, &[ObjectInfo { delete_marker: true, ..approved(V1, now, 5) }]), "a marker instead of data");
    assert!(!delete_all_approved(&history, &[ObjectInfo { e_tag: "other".to_string(), ..approved(V1, now, 5) }]), "another content");
    assert!(!delete_all_approved(&history, &[approved(V1, now, 6)]), "another size");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_a_drive_holds_is_checked_and_what_cannot_be_read_refuses_the_purge() {
    let cluster = Cluster::start("pa-del-history", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    let set = cluster.pools().server_pools[0].sets[0].clone();
    let ctx = Ctx::background();
    let wanted = ids(&[V1]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new(BUCKET, "o"), ids: &wanted, lock_enabled: false };
    let mut writes = None;

    for absent in [StorageError::FileNotFound, StorageError::VolumeNotFound] {
        let error = anyhow::Error::new(absent);
        assert!(set.check_drive_history(check, Err(&error), &mut writes).is_ok(), "a drive without the object holds nothing to check");
    }
    let unreadable = anyhow::Error::new(StorageError::FaultyDisk);
    assert!(set.check_drive_history(check, Err(&unreadable), &mut writes).is_err());
    for garbage in [vec![0xA5u8; 64], b"XL2 \x01\x00\x00\x00 not a metadata".to_vec(), Vec::new()] {
        let raw = RawFileInfo { buf: Some(garbage) };
        assert!(set.check_drive_history(check, Ok(&raw), &mut writes).is_err());
    }
    set.heal_approved_versions(check);

    // the drives are read, and a caller that is gone does not go on
    assert!(set.delete_all_drives(check, &mut writes).await.is_ok());
    let gone = Ctx::background().child();
    gone.cancel();
    let check = DeleteAllCheck { ctx: &gone, ..check };
    assert!(set.delete_all_drives(check, &mut writes).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_of_a_version_is_repeated_on_the_drives_that_failed_and_is_left_to_the_heal_when_they_keep_failing() {
    let cluster = Cluster::start("pa-del-purge", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.put_version(0, "o", V2, 50).await;
    let set = cluster.pools().server_pools[0].sets[0].clone();
    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "o");

    // one drive keeps failing: the others reach the quorum, the version is left to the heal on the one
    cluster.faults.inject(Rule::failing(Op::DeleteVersion, 0));
    set.purge_version(&ctx, object, V1, &set.get_disks()).await.expect("the quorum is reached");
    cluster.faults.clear();

    // a drive that is not there fails once and is not tried again
    let mut disks = set.get_disks();
    disks[1] = None;
    set.purge_version(&ctx, object, V2, &disks).await.expect("the quorum is reached");

    // too few drives: the purge fails
    cluster.put_version(0, "p", V1, 100).await;
    let mut disks = set.get_disks();
    disks[1] = None;
    disks[2] = None;
    assert!(set.purge_version(&ctx, ObjectRef::new(BUCKET, "p"), V1, &disks).await.is_err());
    let _ = DRIVES;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_of_all_versions_that_is_canceled_between_two_versions_stops() {
    let cluster = Cluster::start("pa-del-canceled", 1).await;
    cluster.put_version(0, "o", V1, 100).await;
    cluster.put_version(0, "o", V2, 50).await;
    let ctx = Ctx::background().child();
    let canceler = ctx.clone();
    let hook = once(move || {
        canceler.cancel();
        std::future::ready(())
    });
    for drive in 0..DRIVES {
        cluster.faults.inject(Rule { count: usize::MAX, ..Rule::answering_late(Op::DeleteVersion, drive, hook.clone()) });
    }
    let result = cluster.pools().delete_all_versions(&ctx, BUCKET, "o", ObjectOptions { delete_all_versions: true, ..Default::default() }).await;
    assert!(result.is_err(), "the purge stops before the second version");
}
