//! `format.json` (formatErasureV3): construction, wire shape, writing and loading on real drives, quorum selection,
//! cross-checks between drives, migration of the old versions and hostile files.
use crate::common::*;
use s3lite_erasure::cmd::{
    check_format_erasure_value, check_format_erasure_values, FormatLayout, count_errs, ec_drives_no_config, format_erasure_migrate,
    format_erasure_v3_check, format_erasure_v3_this_empty, format_get_backend_erasure_version, get_format_erasure_in_quorum,
    init_format_erasure, load_format_erasure, load_format_erasure_all, new_format_erasure_v3, quorum_unformatted_disks,
    save_format_erasure, should_init_erasure_disks,
};
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::StorageError as SE;
use std::collections::HashSet;

fn some(e: SE) -> Option<anyhow::Error> {
    Some(anyhow::Error::new(e))
}

#[test]
fn a_new_format_has_unique_drive_ids_in_the_requested_layout() {
    let f = new_format_erasure_v3(2, 4);
    assert_eq!(f.erasure.sets.len(), 2);
    assert!(f.erasure.sets.iter().all(|s| s.len() == 4));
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
    let v: serde_json::Value = serde_json::from_slice(&serde_json::to_vec(&f).unwrap()).unwrap();
    let top: HashSet<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(top, HashSet::from(["version", "format", "id", "xl"]));
    assert_eq!(v["version"], "1");
    let xl = v["xl"].as_object().unwrap();
    let keys: HashSet<&str> = xl.keys().map(String::as_str).collect();
    assert_eq!(keys, HashSet::from(["version", "this", "sets", "distributionAlgo"]));
    assert_eq!(v["xl"]["this"], f.erasure.sets[0][1]);
    // and it reads back
    let back: s3lite_erasure::cmd::FormatErasureV3 = serde_json::from_value(v).unwrap();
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
    for (i, f) in formats.iter().enumerate() {
        let f = f.as_ref().unwrap();
        assert_eq!(
            f.erasure.this, reference.erasure.sets[0][i],
            "drive {i} sits at its endpoint position"
        );
        format_erasure_v3_check(&reference, f).unwrap();
        check_format_erasure_value(f, disks[i].as_ref()).unwrap();
    }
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
    let d = open_drive("fmt-un", 0);
    let r = load_format_erasure(&d.api(), false, &sys()).await;
    assert!(is_err(&r, &SE::UnformattedDisk), "{r:?}");
    let (formats, errs) = load_format_erasure_all(&[Some(d.api()), None], false, &sys()).await;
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
async fn saving_needs_a_drive_and_a_format() {
    let d = open_drive("fmt-sv", 0);
    let f = new_format_erasure_v3(1, 1);
    assert!(is_err(&save_format_erasure(None, Some(&f), "", &LegacyHost).await, &SE::DiskNotFound));
    assert!(is_err(
        &save_format_erasure(Some(&d.api()), None, "", &LegacyHost).await,
        &SE::DiskNotFound
    ));
    let mut f = new_format_erasure_v3(1, 1);
    f.erasure.this = f.erasure.sets[0][0].clone();
    save_format_erasure(Some(&d.api()), Some(&f), "", &LegacyHost).await.unwrap();
    let back = load_format_erasure(&d.api(), false, &sys()).await.unwrap();
    assert_eq!(back.erasure.this, f.erasure.this);
    assert!(d.path(".minio.sys/format.json").exists());
}

#[test]
fn drives_of_another_deployment_or_layout_are_refused() {
    let a = new_format_erasure_v3(1, 4);
    let b = new_format_erasure_v3(1, 4);
    assert!(format_erasure_v3_check(&a, &b).is_err(), "different drive ids");
    let c = new_format_erasure_v3(2, 2);
    assert!(format_erasure_v3_check(&a, &c).is_err(), "different set count");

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
    let r = catch_panic(|| check_format_erasure_values(&[Some(f.clone())], &[None], 4));
    assert!(matches!(r, Ok(Err(_))), "{r:?}");
}

#[test]
fn quorum_needs_agreement_on_the_drive_count() {
    assert!(get_format_erasure_in_quorum(&[None, None]).is_err(), "nothing readable");
    let a = new_format_erasure_v3(1, 4);
    let b = new_format_erasure_v3(1, 8);
    let got = get_format_erasure_in_quorum(&[Some(a.clone()), Some(a), Some(b), None]).unwrap();
    assert_eq!(got.drives(), 4);
}

#[test]
fn the_default_parity_depends_on_the_set_size() {
    assert_eq!(ec_drives_no_config(16).unwrap(), 4);
    assert_eq!(ec_drives_no_config(4).unwrap(), 2);
    assert_eq!(ec_drives_no_config(2).unwrap(), 1);
}

#[test]
fn an_empty_this_is_detected_only_for_single_set_layouts() {
    let mut one = new_format_erasure_v3(1, 2);
    assert!(format_erasure_v3_this_empty(&[Some(one.clone())]));
    one.erasure.this = one.erasure.sets[0][0].clone();
    assert!(!format_erasure_v3_this_empty(&[Some(one)]));
    assert!(
        !format_erasure_v3_this_empty(&[Some(new_format_erasure_v3(2, 2)), None]),
        "multi-set layouts never lacked it"
    );
}

fn write_format(directory: &std::path::Path, json: &str) {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys/format.json"), json).unwrap();
}

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "s3lite-er-fmt-{}-{}-{:?}",
        tag,
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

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
    for c in cases {
        write_format(&directory, c);
        let r = catch_panic(|| format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).is_err());
        assert!(r.is_ok(), "format.json {c:?} must not panic: {r:?}");
        let g = catch_panic(|| format_get_backend_erasure_version(c.as_bytes()).is_err());
        assert!(g.is_ok(), "version probe of {c:?}: {g:?}");
    }
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn migrating_a_missing_format_is_an_error() {
    let directory = tmpdir("none");
    assert!(format_erasure_migrate(directory.to_str().unwrap(), &LegacyHost).is_err());
    let _ = std::fs::remove_dir_all(&directory);
}
