//! A volume that carries a `.purged-markers` directory below its bucket system prefix (the receiver-side purge records
//! of replicated delete markers, DOS-87) is an ordinary volume for every drive operation: it opens, its listings and
//! volume list show nothing of the records, the healing tracker next to them keeps working, and the records are plain
//! files that never make a drive refuse to open. The system volume is the one the fixtures pin (the legacy name of an
//! upstream-formatted volume, set through the system directory setting), never a literal of this file.
use crate::common::*;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};
use s3lite_ports::ports::storage::StoragePath;

const RECORDS: &str = "buckets/photos/.purged-markers";
const OBJECT_HASH: &str = "3f79bb7b435b05321651daefd374cdc681dc06faa65e374e38337b88ca046dea";
const VERSION: &str = "0b2f6a9e-3c0a-4d3e-9a43-1d1c1b0f6f10";

/// The system volume the fixtures of this binary format drives with.
fn sysv() -> String {
    sys().meta().to_string()
}

fn record_file(d: &Drive) -> std::path::PathBuf {
    d.path(&format!("{}/{RECORDS}/{OBJECT_HASH}/{VERSION}", sysv()))
}

/// A drive with the bucket volume `photos`, one object in it and one purge record below the system volume.
async fn drive_with_records(tag: &str) -> Drive {
    let d = open_drive(tag);
    d.api().make_vol(&ctx(), "photos".to_string()).await.unwrap();
    d.api().write_all(&ctx(), "photos".to_string(), "kept/object.txt".to_string(), b"data".to_vec()).await.unwrap();
    let rec = record_file(&d);
    std::fs::create_dir_all(rec.parent().unwrap()).unwrap();
    std::fs::write(&rec, br#"{"object":"kept/object.txt","versionId":"0b2f6a9e","purgedAt":1,"confirmed":false}"#).unwrap();
    d
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_with_purge_records_opens_again_and_keeps_its_records() {
    let d = drive_with_records("pm-reopen").await;
    let again = open_at(d.dir.clone(), 0, 0, 0, false);
    assert!(record_file(&again).is_file(), "opening a drive does not touch the records");
    let body = again.api().read_all(&ctx(), sysv(), format!("{RECORDS}/{OBJECT_HASH}/{VERSION}")).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("kept/object.txt"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_records_do_not_show_in_the_volume_list_or_in_the_bucket_listing() {
    let d = drive_with_records("pm-listing").await;
    let api = d.api();
    let mut vols: Vec<String> = api.list_vols(&ctx()).await.unwrap().into_iter().map(|v| v.name).collect();
    vols.sort();
    assert!(vols.contains(&"photos".to_string()) && vols.contains(&sysv()), "{vols:?}");
    assert!(vols.iter().all(|v| !v.contains("purged")), "no record name leaks into the volume list: {vols:?}");

    let top = api.list_dir(&ctx(), String::new(), StoragePath::new("photos", ""), -1).await.unwrap();
    assert_eq!(top, vec!["kept/".to_string()], "the bucket lists its own entries only");
    let inner = api.list_dir(&ctx(), String::new(), StoragePath::new("photos", "kept"), -1).await.unwrap();
    assert_eq!(inner, vec!["object.txt".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_records_sit_below_the_system_prefix_of_their_bucket_and_nowhere_else() {
    let d = drive_with_records("pm-where").await;
    let sys = d.api().list_dir(&ctx(), String::new(), StoragePath::new(sysv(), "buckets/photos"), -1).await.unwrap();
    assert_eq!(sys, vec![".purged-markers/".to_string()]);
    assert!(!d.path("photos/.purged-markers").exists(), "nothing is written into the data volume");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_healing_tracker_beside_the_records_still_decides_whether_the_drive_heals() {
    let d = drive_with_records("pm-heal").await;
    assert!(d.xl.healing().is_none(), "records alone are not a heal in progress");

    let mut t = new_healing_tracker();
    t.id = "disk-a".to_string();
    t.heal_id = "heal-1".to_string();
    std::fs::write(d.path(&format!("{}/buckets/{HEALING_TRACKER_FILENAME}", sysv())), t.marshal_msg(Vec::new()).unwrap()).unwrap();
    assert_eq!(d.disk.healing().expect("tracker present").heal_id, "heal-1");

    std::fs::remove_file(d.path(&format!("{}/buckets/{HEALING_TRACKER_FILENAME}", sysv()))).unwrap();
    assert!(d.xl.healing().is_none());
    assert!(record_file(&d).is_file(), "the heal bookkeeping leaves the records alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_the_bucket_volume_does_not_need_the_records_to_go_first() {
    let d = drive_with_records("pm-delvol").await;
    d.api().delete_vol(&ctx(), "photos".to_string(), true).await.unwrap();
    assert!(!d.path("photos").exists());
    assert!(record_file(&d).is_file(), "the record outlives the bucket data until the sweeper reclaims it");
}
