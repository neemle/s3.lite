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
use crate::format::format_drive::{some, tmpdir, write_format};
use crate::format::burning_host::BurningHost;
use crate::format::one_drive::OneDrive;

#[test]
fn drives_that_need_a_format_are_listed_by_what_their_load_said() {
    let reference = new_format_erasure_v3(1, 4);
    let mut known = reference.duplicate();
    known.info.endpoint = "http://node-1/drive".to_string();
    let mut unreadable = reference.duplicate();
    unreadable.info.endpoint = "http://node-3/drive".to_string();
    let formats = vec![Some(known), None, None, Some(unreadable)];
    let errs = vec![None, some(SE::UnformattedDisk), some(SE::DiskNotFound), some(SE::FaultyDisk)];
    let (new_formats, infos) = new_heal_format_sets(&reference, 1, 4, &formats, &errs);
    assert!(new_formats[0][0].is_none(), "a formatted drive gets nothing new");
    let fresh = new_formats[0][1].as_ref().expect("an unformatted drive gets the format of its slot");
    assert_eq!((fresh.erasure.this.as_str(), &fresh.erasure.sets), (reference.erasure.sets[0][1].as_str(), &reference.erasure.sets));
    assert_eq!(fresh.format_meta_v1.id, reference.format_meta_v1.id);
    assert!(new_formats[0][2].is_none() && new_formats[0][3].is_none(), "other failures are not formatted");
    assert_eq!(infos[0][0].endpoint, "http://node-1/drive");
    assert!(infos[0][1].endpoint.is_empty() && infos[0][3].endpoint.is_empty(), "no info from a drive that failed to load");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_the_drives_skips_the_ones_that_are_not_there() {
    let ds = open_drives("fmt-close", 2);
    close_storage_disks(&[Some(ds[0].api()), None, Some(ds[1].api())]);
}

#[test]
fn version_one_cannot_be_migrated_from_another_version() {
    let error = format_erasure_migrate_v1_to_v2(b"{}", "2").unwrap_err().to_string();
    assert!(error.contains("format version expected 1, found 2"), "{error}");
}

#[test]
fn version_two_migrates_to_the_current_layout_even_when_the_old_multipart_tree_cannot_be_moved() {
    let v2 = r#"{"version":"1","format":"xl","id":"dep","xl":{"version":"2","this":"d-1","sets":[["d-1","d-2"]],"distributionAlgo":"CRCMOD"}}"#;
    for (name, host) in [("no multipart tree", &LegacyHost as &dyn s3lite_erasure::env::EngineHost), ("a rename that fails", &BurningHost)] {
        let directory = tmpdir("v2");
        write_format(&directory, v2);
        let (data, _) = format_erasure_migrate(directory.to_str().unwrap(), host).unwrap_or_else(|error| panic!("{name}: {error}"));
        let f: s3lite_erasure::cmd::FormatErasureV3 = serde_json::from_slice(&data).unwrap();
        assert_eq!((f.erasure.version.as_str(), f.erasure.this.as_str(), &f.erasure.sets), ("3", "d-1", &vec![vec!["d-1".to_string(), "d-2".to_string()]]), "{name}");
        assert_eq!(f.erasure.distribution_algo, "CRCMOD", "{name}");
        let _ = std::fs::remove_dir_all(&directory);
    }
}

#[test]
fn an_unknown_erasure_version_or_a_broken_file_is_named_with_the_drive() {
    let directory = tmpdir("unknown");
    write_format(&directory, r#"{"version":"1","format":"xl","xl":{"version":"9"}}"#);
    let error = format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).unwrap_err().to_string();
    assert!(error.contains("unknown format version 9"), "{error}");
    write_format(&directory, r#"{"version":"1","format":"xl","xl":{"version":"1","drive":7}}"#);
    let error = format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).unwrap_err().to_string();
    assert!(error.starts_with("Drive "), "{error}");
    write_format(&directory, "not json");
    let error = format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).unwrap_err().to_string();
    assert!(error.starts_with("Drive "), "{error}");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_single_drive_backend_is_an_erasure_backend_too() {
    let single = br#"{"version":"1","format":"xl-single","xl":{"version":"3"}}"#;
    assert_eq!(format_get_backend_erasure_version(single).unwrap(), "3");
}

#[test]
fn drives_without_a_format_are_skipped_wherever_they_are() {
    let mut f = new_format_erasure_v3(1, 4);
    f.erasure.this = f.erasure.sets[0][1].clone();
    check_format_erasure_values(&[None, Some(f), None, None], &[None, None, None, None], 4).unwrap();
}

#[test]
fn a_drive_that_loaded_without_info_keeps_the_info_it_had() {
    let reference = new_format_erasure_v3(1, 2);
    let formats = vec![Some(reference.duplicate()), None];
    let (_, infos) = new_heal_format_sets(&reference, 1, 2, &formats, &[None, some(SE::DiskNotFound)]);
    assert!(infos[0][0].endpoint.is_empty());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_format_file_the_drive_cannot_read_is_an_error_of_the_drive_not_an_unformatted_one() {
    let drive = open_drive("fmt-loop", 0);
    std::os::unix::fs::symlink("format.json", drive.path(".minio.sys/format.json")).unwrap(); // a link to itself
    let format_erasure = load_format_erasure(&drive.api(), false, &sys()).await;
    assert!(format_erasure.is_err() && !is_err(&format_erasure, &SE::UnformattedDisk), "{format_erasure:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_drives_the_host_opens_are_returned_with_no_error() {
    let drive = open_drive("fmt-opened", 0);
    let endpoints = s3lite_types::cmd::Endpoints(vec![drive.api().endpoint(), drive.api().endpoint()]);
    let (disks, errs) = s3lite_erasure::cmd::init_storage_disks_with_errors(&endpoints, Default::default(), &OneDrive(drive.api())).await;
    assert!(disks.iter().all(Option::is_some) && errs.iter().all(Option::is_none));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_without_the_system_volume_is_unformatted() {
    let drive = open_drive("fmt-no-sys", 0);
    std::fs::remove_dir_all(drive.path(".minio.sys")).unwrap();
    let format_erasure = load_format_erasure(&drive.api(), false, &sys()).await;
    assert!(is_err(&format_erasure, &SE::UnformattedDisk), "{format_erasure:?}");
}

#[test]
fn a_format_whose_erasure_section_is_not_a_section_has_no_backend_version() {
    assert!(format_get_backend_erasure_version(br#"{"version":"1","format":"xl","xl":"x"}"#).is_err());
}

#[test]
fn a_version_two_file_with_broken_sets_is_not_migrated() {
    let directory = tmpdir("v2-broken");
    write_format(&directory, r#"{"version":"1","format":"xl","xl":{"version":"2","sets":"x"}}"#);
    let error = format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).unwrap_err().to_string();
    assert!(error.starts_with("Drive "), "{error}");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_drive_format_of_another_version_is_refused_whatever_the_other_drives_say() {
    let mut f = new_format_erasure_v3(1, 4);
    f.erasure.version = "2".to_string();
    assert!(check_format_erasure_values(&[Some(f), None, None, None], &[None, None, None, None], 4).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_format_that_cannot_replace_the_old_one_fails_the_save() {
    let drive = open_drive("fmt-rename", 0);
    std::fs::create_dir_all(drive.path(".minio.sys/format.json/occupied")).unwrap();
    let mut f = new_format_erasure_v3(1, 1);
    f.erasure.this = f.erasure.sets[0][0].clone();
    assert!(save_format_erasure(&drive.api(), &f, "", &LegacyHost).await.is_err());
}
