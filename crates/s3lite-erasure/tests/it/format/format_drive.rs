use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    FormatLayout, check_format_erasure_value, check_format_erasure_values, close_storage_disks,
    count_errs, ec_drives_no_config, format_erasure_migrate, format_erasure_migrate_v1_to_v2,
    format_erasure_v3_check, format_get_backend_erasure_version, get_format_erasure_in_quorum,
    init_format_erasure, load_format_erasure, load_format_erasure_all, new_format_erasure_v3,
    new_heal_format_sets, quorum_unformatted_disks, save_format_erasure,
    should_init_erasure_disks,
};
use s3lite_testkit::catch_panic;
use std::collections::HashSet;
use crate::format::tracker_host::TrackerHost;

pub(super) fn some(entry: SE) -> Option<anyhow::Error> {
    Some(anyhow::Error::new(entry))
}

#[test]
fn a_new_format_has_unique_drive_ids_in_the_requested_layout() {
    let f = new_format_erasure_v3(2, 4);
    assert_eq!(f.erasure.sets.len(), 2);
    assert!(f.erasure.sets.iter().all(|item| item.len() == 4));
    assert_eq!(f.drives(), 8);
    let ids: HashSet<&String> = f.erasure.sets.iter().flatten().collect();
    assert_eq!(ids.len(), 8, "every drive id is unique");
    assert_eq!(f.format_meta_v1.format, "xl");
    assert_eq!(f.erasure.version, "3");
    assert_eq!(f.erasure.distribution_algo, "SIPMOD+PARITY");
    assert_eq!(
        new_format_erasure_v3(1, 1).format_meta_v1.format,
        "xl-single",
        "one drive per set is the single-drive layout"
    );
}

#[test]
fn the_wire_shape_is_the_go_format_json() {
    let mut f = new_format_erasure_v3(1, 2);
    f.erasure.this = f.erasure.sets[0][1].clone();
    let parsed: serde_json::Value = serde_json::from_slice(&serde_json::to_vec(&f).unwrap()).unwrap();
    let top: HashSet<&str> = parsed.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(top, HashSet::from(["version", "format", "id", "xl"]));
    assert_eq!(parsed["version"], "1");
    let xl = parsed["xl"].as_object().unwrap();
    let keys: HashSet<&str> = xl.keys().map(String::as_str).collect();
    assert_eq!(keys, HashSet::from(["version", "this", "sets", "distributionAlgo"]));
    assert_eq!(parsed["xl"]["this"], f.erasure.sets[0][1]);
    // and it reads back
    let back: s3lite_erasure::cmd::FormatErasureV3 = serde_json::from_value(parsed).unwrap();
    assert_eq!(back.erasure.sets, f.erasure.sets);
    assert_eq!(back.erasure.this, f.erasure.this);
}

#[test]
fn the_backend_version_is_read_from_the_file() {
    let v3 = serde_json::to_vec(&new_format_erasure_v3(1, 4)).unwrap();
    assert_eq!(format_get_backend_erasure_version(&v3).unwrap(), "3");
    assert!(format_get_backend_erasure_version(b"not json").is_err());
    assert!(
        format_get_backend_erasure_version(br#"{"version":"2","format":"xl","xl":{"version":"3"}}"#).is_err(),
        "outer version"
    );
    assert!(
        format_get_backend_erasure_version(br#"{"version":"1","format":"fs","xl":{"version":"3"}}"#).is_err(),
        "backend"
    );
}

fn assert_formats_match_reference(
    formats: &[Option<s3lite_erasure::cmd::FormatErasureV3>],
    reference: &s3lite_erasure::cmd::FormatErasureV3,
    disks: &[Option<std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>>],
) {
    for (i, f) in formats.iter().enumerate() {
        let f = f.as_ref().unwrap();
        assert_eq!(
            f.erasure.this, reference.erasure.sets[0][i],
            "drive {i} sits at its endpoint position"
        );
        format_erasure_v3_check(reference, f).unwrap();
        check_format_erasure_value(f, disks[i].as_ref()).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn init_writes_one_distinct_format_per_drive_and_loads_back_in_quorum() {
    let ds = open_drives("fmt", 4);
    let disks = apis(&ds);
    let layout = FormatLayout { set_count: 1, set_drive_count: 4, deployment_id: "deploy-1" };
    let reference = init_format_erasure(&ctx(), &disks, &layout, &sys())
        .await
        .unwrap();
    assert_eq!(reference.erasure.this, "", "the quorum format does not name a drive");
    assert_eq!(reference.format_meta_v1.id, "deploy-1");

    let (formats, errs) = load_format_erasure_all(&disks, false, &sys()).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    let this: HashSet<String> = formats
        .iter()
        .map(|f| f.as_ref().unwrap().erasure.this.clone())
        .collect();
    assert_eq!(this.len(), 4, "each drive knows its own id");
    assert_formats_match_reference(&formats, &reference, &disks);
    check_format_erasure_values(&formats, &disks, 4).unwrap();
    assert_eq!(
        get_format_erasure_in_quorum(&formats).unwrap().erasure.sets,
        reference.erasure.sets
    );
    // the drive took its id from the format
    assert_eq!(
        disks[2].as_ref().unwrap().get_disk_id().unwrap(),
        reference.erasure.sets[0][2]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unformatted_drive_loads_as_unformatted() {
    let drive = open_drive("fmt-un", 0);
    let format_erasure = load_format_erasure(&drive.api(), false, &sys()).await;
    assert!(is_err(&format_erasure, &SE::UnformattedDisk), "{format_erasure:?}");
    let (formats, errs) = load_format_erasure_all(&[Some(drive.api()), None], false, &sys()).await;
    assert!(formats.iter().all(Option::is_none));
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &SE::UnformattedDisk));
    assert!(
        s3lite_errkit::has(errs[1].as_ref().unwrap(), &SE::DiskNotFound),
        "an absent drive is not found"
    );
    assert!(should_init_erasure_disks(&[
        some(SE::UnformattedDisk),
        some(SE::UnformattedDisk)
    ]));
    assert!(!should_init_erasure_disks(&[some(SE::UnformattedDisk), None]));
    assert!(quorum_unformatted_disks(&[
        some(SE::UnformattedDisk),
        some(SE::UnformattedDisk),
        None
    ]));
    assert!(!quorum_unformatted_disks(&[some(SE::UnformattedDisk), None, None, None]));
    assert_eq!(count_errs(&[None, None, some(SE::DiskNotFound)], None), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saving_writes_format_json_and_a_heal_id_also_stores_the_healing_tracker() {
    let drive = open_drive("fmt-sv", 0);
    let mut f = new_format_erasure_v3(1, 1);
    f.erasure.this = f.erasure.sets[0][0].clone();
    save_format_erasure(&drive.api(), &f, "", &LegacyHost).await.unwrap();
    let back = load_format_erasure(&drive.api(), false, &sys()).await.unwrap();
    assert_eq!(back.erasure.this, f.erasure.this);
    assert!(drive.path(".minio.sys/format.json").exists());
    assert!(drive.path(".minio.sys").read_dir().unwrap().all(|entry| entry.unwrap().file_name() != "tmp-format"), "no stray temporary file");

    let host = TrackerHost(Default::default());
    save_format_erasure(&drive.api(), &f, "", &host).await.unwrap();
    assert!(host.0.lock().unwrap().is_empty(), "without a heal id there is no tracker");
    save_format_erasure(&drive.api(), &f, "heal-7", &host).await.unwrap();
    assert_eq!(*host.0.lock().unwrap(), vec!["heal-7".to_string()]);

    // the default host has no tracker store: the save of the format is done, the tracker is the failure
    let error = save_format_erasure(&drive.api(), &f, "heal-8", &LegacyHost).await.unwrap_err();
    assert!(error.to_string().contains("not installed"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_cannot_take_the_format_fails_the_save() {
    let drive = open_drive("fmt-sv-gone", 0);
    let f = new_format_erasure_v3(1, 1);
    std::fs::remove_dir_all(&drive.dir).unwrap();
    assert!(save_format_erasure(&drive.api(), &f, "", &LegacyHost).await.is_err());
}

#[test]
fn drives_of_another_deployment_or_layout_are_refused() {
    let format_erasure_v3 = new_format_erasure_v3(1, 4);
    let other_format_erasure_v3 = new_format_erasure_v3(1, 4);
    assert!(format_erasure_v3_check(&format_erasure_v3, &other_format_erasure_v3).is_err(), "different drive ids");
    let third_format_erasure_v3 = new_format_erasure_v3(2, 2);
    assert!(format_erasure_v3_check(&format_erasure_v3, &third_format_erasure_v3).is_err(), "different set count");

    let mut f = new_format_erasure_v3(1, 4);
    f.erasure.this = f.erasure.sets[0][0].clone();
    assert!(
        check_format_erasure_values(&[Some(f.clone()), None, None, None], &[None, None, None, None], 2).is_err(),
        "set size"
    );
    assert!(
        check_format_erasure_values(&[Some(f.clone())], &[None], 4).is_err(),
        "drive count differs from the layout"
    );
    f.erasure.version = "2".to_string();
    assert!(check_format_erasure_value(&f, None).is_err(), "only version 3 is current");
}

#[test]
fn a_format_without_sets_is_an_error_not_a_panic() {
    let mut f = new_format_erasure_v3(1, 4);
    f.erasure.sets = Vec::new();
    let outcome = catch_panic(|| check_format_erasure_values(&[Some(f.clone())], &[None], 4));
    assert!(matches!(outcome, Ok(Err(_))), "{outcome:?}");
}

#[test]
fn quorum_needs_agreement_on_the_drive_count() {
    assert!(get_format_erasure_in_quorum(&[None, None]).is_err(), "nothing readable");
    let format_erasure_v3 = new_format_erasure_v3(1, 4);
    let other_format_erasure_v3 = new_format_erasure_v3(1, 8);
    let got = get_format_erasure_in_quorum(&[Some(format_erasure_v3.clone()), Some(format_erasure_v3), Some(other_format_erasure_v3), None]).unwrap();
    assert_eq!(got.drives(), 4);
}

#[test]
fn the_default_parity_depends_on_the_set_size() {
    assert_eq!(ec_drives_no_config(16).unwrap(), 4);
    assert_eq!(ec_drives_no_config(4).unwrap(), 2);
    assert_eq!(ec_drives_no_config(2).unwrap(), 1);
}

pub(super) fn write_format(directory: &std::path::Path, json: &str) {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys/format.json"), json).unwrap();
}

pub(super) fn tmpdir(tag: &str) -> std::path::PathBuf {
    let test_temp_dir = std::env::temp_dir().join(format!(
        "s3lite-er-fmt-{}-{}-{:?}",
        tag,
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&test_temp_dir);
    std::fs::create_dir_all(&test_temp_dir).unwrap();
    test_temp_dir
}
