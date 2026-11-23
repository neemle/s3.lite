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
use crate::format::format_drive::{tmpdir, write_format};

#[test]
fn version_one_migrates_to_the_current_layout_and_moves_the_old_multipart_area() {
    let directory = tmpdir("v1");
    write_format(
        &directory,
        r#"{"version":"1","format":"xl","xl":{"version":"1","drive":"d-1","jbod":["d-1","d-2","d-3","d-4"]}}"#,
    );
    std::fs::create_dir_all(directory.join(".minio.sys/multipart/abc")).unwrap();
    std::fs::write(directory.join(".minio.sys/multipart/abc/xl.meta"), b"old").unwrap();

    let (data, file_info) = format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).unwrap();
    let f: s3lite_erasure::cmd::FormatErasureV3 = serde_json::from_slice(&data).unwrap();
    assert_eq!(f.erasure.version, "3");
    assert_eq!(f.erasure.this, "d-1");
    assert_eq!(f.erasure.sets, vec![vec!["d-1", "d-2", "d-3", "d-4"]]);
    assert_eq!(f.erasure.distribution_algo, "CRCMOD", "the legacy distribution is kept");
    assert!(file_info.len() > 0);
    assert_eq!(
        std::fs::read(directory.join(".minio.sys/format.json")).unwrap(),
        data,
        "the file on disk was rewritten"
    );
    assert!(
        !directory.join(".minio.sys/multipart/abc").exists(),
        "the V2 multipart tree was moved aside"
    );
    let trash = std::fs::read_dir(directory.join(".minio.sys/tmp/.trash")).unwrap().count();
    assert_eq!(trash, 1, "into the deleted area");
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_current_version_is_returned_untouched() {
    let directory = tmpdir("v3");
    let mut f = new_format_erasure_v3(1, 2);
    f.erasure.this = f.erasure.sets[0][0].clone();
    let json = serde_json::to_string(&f).unwrap();
    write_format(&directory, &json);
    let before = std::fs::metadata(directory.join(".minio.sys/format.json"))
        .unwrap()
        .modified()
        .unwrap();
    let (data, _) = format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).unwrap();
    assert_eq!(data, json.as_bytes());
    assert_eq!(
        std::fs::metadata(directory.join(".minio.sys/format.json"))
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn hostile_format_files_are_errors_not_panics() {
    let directory = tmpdir("bad");
    let cases: Vec<&str> = vec![
        "",
        "null",
        "[]",
        "{",
        r#"{"version":"1","format":"xl"}"#,
        r#"{"version":"1","format":"xl","xl":{"version":"9"}}"#,
        r#"{"version":"1","format":"xl","xl":{"version":"1","disk":"d","jbod":[]}}"#,
        r#"{"version":"1","format":"xl","xl":{"version":"2","this":"a","sets":[],"distributionAlgo":"CRCMOD"}}"#,
        r#"{"version":"1","format":"xl","xl":{"version":"3","this":"a","sets":[[]],"distributionAlgo":"SIPMOD"}}"#,
    ];
    for case in cases {
        write_format(&directory, case);
        let outcome = catch_panic(|| format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).is_err());
        assert!(outcome.is_ok(), "format.json {case:?} must not panic: {outcome:?}");
        let other_outcome = catch_panic(|| format_get_backend_erasure_version(case.as_bytes()).is_err());
        assert!(other_outcome.is_ok(), "version probe of {case:?}: {other_outcome:?}");
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn migrating_a_missing_format_is_an_error() {
    let directory = tmpdir("none");
    assert!(format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).is_err());
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_format_file_that_cannot_be_decoded_is_no_unformatted_drive() {
    let drive = open_drive("fmt-garbage", 0);
    std::fs::write(drive.path(".minio.sys/format.json"), b"{ not json").unwrap();
    let format_erasure = load_format_erasure(&drive.api(), false, &sys()).await;
    assert!(format_erasure.is_err() && !is_err(&format_erasure, &SE::UnformattedDisk), "{format_erasure:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_cannot_be_read_at_all_reports_its_own_error() {
    let drive = open_drive("fmt-gone", 0);
    std::fs::remove_dir_all(&drive.dir).unwrap();
    let format_erasure = load_format_erasure(&drive.api(), false, &sys()).await;
    assert!(format_erasure.is_err(), "{format_erasure:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loading_for_a_heal_carries_the_drive_info_that_a_copy_of_the_format_leaves_behind() {
    let ds = open_drives("fmt-heal", 4);
    let disks = apis(&ds);
    let layout = FormatLayout { set_count: 1, set_drive_count: 4, deployment_id: "" };
    init_format_erasure(&ctx(), &disks, &layout, &sys()).await.unwrap();
    let (plain, _) = load_format_erasure_all(&disks, false, &sys()).await;
    assert!(plain.iter().all(|format| format.as_ref().unwrap().info.endpoint.is_empty()), "no drive info unless a heal asks for it");
    let (healing, errs) = load_format_erasure_all(&disks, true, &sys()).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    let mut format = healing[2].as_ref().unwrap().clone();
    assert_eq!(format.erasure.sets, plain[2].as_ref().unwrap().erasure.sets, "the same format file");
    format.info.endpoint = "http://node-2/drive".to_string();
    assert!(format.duplicate().info.endpoint.is_empty(), "a copy is the format without the drive info");
    assert_eq!(format.duplicate().erasure.sets, format.erasure.sets);
}

#[test]
fn every_wrong_version_or_backend_is_named_with_the_drive() {
    let drive = open_drive("fmt-values", 0);
    let api = drive.api();
    let mut f = new_format_erasure_v3(1, 4);
    check_format_erasure_value(&f, Some(&api)).unwrap();
    f.format_meta_v1.version = "2".to_string();
    let error = check_format_erasure_value(&f, Some(&api)).unwrap_err().to_string();
    assert!(error.contains("Unsupported version of backend format [2]") && error.contains(&api.string()), "{error}");
    f.format_meta_v1.version = "1".to_string();
    f.format_meta_v1.format = "fs".to_string();
    let error = check_format_erasure_value(&f, None).unwrap_err().to_string();
    assert!(error.contains("Unsupported backend format [fs]") && error.contains("<nil>"), "{error}");
    f.format_meta_v1.format = "xl-single".to_string();
    f.erasure.version = "2".to_string();
    let error = check_format_erasure_value(&f, None).unwrap_err().to_string();
    assert!(error.contains("Unsupported Erasure backend format found [2]"), "{error}");
}

#[test]
fn a_format_with_an_empty_first_set_is_refused_with_its_drive() {
    let mut f = new_format_erasure_v3(1, 4);
    f.erasure.sets = vec![Vec::new()];
    let error = check_format_erasure_values(&[Some(f)], &[None], 4).unwrap_err().to_string();
    assert!(error.contains("without erasure sets"), "{error}");
}

#[test]
fn a_drive_count_that_differs_from_the_format_names_both_counts() {
    let mut f = new_format_erasure_v3(1, 4);
    f.erasure.this = f.erasure.sets[0][0].clone();
    let error = check_format_erasure_values(&[Some(f.clone()), None], &[None, None], 4).unwrap_err().to_string();
    assert!(error.contains("Number of drives specified: 2") && error.contains("1st drive"), "{error}");
    let error = check_format_erasure_values(&[Some(f), None, None, None], &[None, None, None, None], 2).unwrap_err().to_string();
    assert!(error.contains("already formatted with 4 drives per erasure set") && error.contains("changed to 2"), "{error}");
}

#[test]
fn the_quorum_format_needs_half_of_the_formats_and_at_least_one_drive() {
    let mut empty = new_format_erasure_v3(1, 4);
    empty.erasure.sets = Vec::new();
    for (name, formats) in [
        ("no drives in the only format", vec![Some(empty)]),
        ("one of four", vec![Some(new_format_erasure_v3(1, 4)), None, None, None]),
    ] {
        let error = get_format_erasure_in_quorum(&formats).unwrap_err();
        assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::ErasureError::ReadQuorum), "{name}: {error:?}");
    }
    let one = new_format_erasure_v3(1, 4);
    assert!(get_format_erasure_in_quorum(&[Some(one), None]).is_ok(), "half of the formats is enough");
}

#[test]
fn a_format_that_does_not_match_the_reference_is_named_by_what_differs() {
    let reference = new_format_erasure_v3(2, 2);
    let with_this = |sets: Vec<Vec<String>>, this: &str| {
        let mut f = reference.duplicate();
        f.erasure.sets = sets;
        f.erasure.this = this.to_string();
        f
    };
    let sets = reference.erasure.sets.clone();

    let error = format_erasure_v3_check(&reference, &with_this(vec![sets[0].clone()], &sets[0][0])).unwrap_err().to_string();
    assert!(error.contains("Expected number of sets 2, got 1"), "{error}");

    let mut short = sets.clone();
    short[1].pop();
    let error = format_erasure_v3_check(&reference, &with_this(short, &sets[0][0])).unwrap_err().to_string();
    assert!(error.contains("Each set should be of same size, expected 2 got 1"), "{error}");

    let mut other = sets.clone();
    other[1][0] = "another-drive".to_string();
    let error = format_erasure_v3_check(&reference, &with_this(other, &sets[0][0])).unwrap_err().to_string();
    assert!(error.contains("UUID on positions 1:0 do not match"), "{error}");

    let error = format_erasure_v3_check(&reference, &with_this(sets.clone(), "nobody")).unwrap_err().to_string();
    assert!(error.contains("DriveID nobody not found in any drive sets"), "{error}");
    format_erasure_v3_check(&reference, &with_this(sets.clone(), &sets[1][0])).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_layout_of_a_new_deployment_must_fit_the_drives_it_is_given() {
    let ds = open_drives("fmt-layout", 3);
    let mut disks = apis(&ds);
    let layout = |set_count, set_drive_count| FormatLayout { set_count, set_drive_count, deployment_id: "" };
    for (set_count, set_drive_count) in [(2, 2), (1, 0)] {
        let format_erasure = init_format_erasure(&ctx(), &disks, &layout(set_count, set_drive_count), &sys()).await;
        assert!(format_erasure.is_err(), "{set_count} sets of {set_drive_count} on three drives");
    }
    disks[1] = None;
    let format_erasure = init_format_erasure(&ctx(), &disks, &layout(1, 3), &sys()).await;
    assert!(is_err(&format_erasure, &SE::DiskNotFound), "a drive that is not there cannot be formatted: {format_erasure:?}");
    assert!(!ds[0].path(".minio.sys/format.json").exists(), "nothing was written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_sets_get_their_own_drive_ids_and_one_deployment_id() {
    let ds: Vec<Drive> = (0..4).map(|index| open_drive_at("fmt-two-sets", index / 2, index % 2)).collect();
    let disks = apis(&ds);
    let layout = FormatLayout { set_count: 2, set_drive_count: 2, deployment_id: "" };
    let reference = init_format_erasure(&ctx(), &disks, &layout, &sys()).await.unwrap();
    assert_eq!((reference.erasure.sets.len(), reference.erasure.sets[1].len()), (2, 2));
    let (formats, errs) = load_format_erasure_all(&disks, false, &sys()).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    for (index, format) in formats.iter().enumerate() {
        let format = format.as_ref().unwrap();
        assert_eq!(format.erasure.this, reference.erasure.sets[index / 2][index % 2], "drive {index}");
        assert_eq!(format.format_meta_v1.id, reference.format_meta_v1.id, "one deployment");
    }
    check_format_erasure_values(&formats, &disks, 2).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_format_that_most_drives_refuse_is_not_a_deployment() {
    let ds = open_drives("fmt-refuse", 4);
    let disks = apis(&ds);
    std::fs::remove_dir_all(&ds[2].dir).unwrap();
    std::fs::remove_dir_all(&ds[3].dir).unwrap();
    let layout = FormatLayout { set_count: 1, set_drive_count: 4, deployment_id: "" };
    let format_erasure = init_format_erasure(&ctx(), &disks, &layout, &sys()).await;
    assert!(format_erasure.is_err(), "two of four drives took the format, the write quorum is four: {format_erasure:?}");
}
