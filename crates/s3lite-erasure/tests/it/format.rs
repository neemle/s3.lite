//! `format.json` (formatErasureV3): construction, wire shape, writing and loading on real drives, quorum selection,
//! cross-checks between drives, migration of the old versions and hostile files.
use crate::common::*;
use s3lite_erasure::cmd::{
    checkFormatErasureValue, checkFormatErasureValues, countErrs, ecDrivesNoConfig, formatErasureMigrate,
    formatErasureV3Check, formatErasureV3ThisEmpty, formatGetBackendErasureVersion, getFormatErasureInQuorum,
    initFormatErasure, loadFormatErasure, loadFormatErasureAll, newFormatErasureV3, quorumUnformattedDisks,
    saveFormatErasure, shouldInitErasureDisks,
};
use s3lite_erasure::env::DefaultEngineHost;
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::StorageError as SE;
use std::collections::HashSet;

fn some(e: SE) -> Option<anyhow::Error> {
    Some(anyhow::Error::new(e))
}

#[test]
fn a_new_format_has_unique_drive_ids_in_the_requested_layout() {
    let f = newFormatErasureV3(2, 4);
    assert_eq!(f.Erasure.Sets.len(), 2);
    assert!(f.Erasure.Sets.iter().all(|s| s.len() == 4));
    assert_eq!(f.Drives(), 8);
    let ids: HashSet<&String> = f.Erasure.Sets.iter().flatten().collect();
    assert_eq!(ids.len(), 8, "every drive id is unique");
    assert_eq!(f.formatMetaV1.Format, "xl");
    assert_eq!(f.Erasure.Version, "3");
    assert_eq!(f.Erasure.DistributionAlgo, "SIPMOD+PARITY");
    assert_eq!(
        newFormatErasureV3(1, 1).formatMetaV1.Format,
        "xl-single",
        "one drive per set is the single-drive layout"
    );
}

#[test]
fn the_wire_shape_is_the_go_format_json() {
    let mut f = newFormatErasureV3(1, 2);
    f.Erasure.This = f.Erasure.Sets[0][1].clone();
    let v: serde_json::Value = serde_json::from_slice(&serde_json::to_vec(&f).unwrap()).unwrap();
    let top: HashSet<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(top, HashSet::from(["version", "format", "id", "xl"]));
    assert_eq!(v["version"], "1");
    let xl = v["xl"].as_object().unwrap();
    let keys: HashSet<&str> = xl.keys().map(String::as_str).collect();
    assert_eq!(keys, HashSet::from(["version", "this", "sets", "distributionAlgo"]));
    assert_eq!(v["xl"]["this"], f.Erasure.Sets[0][1]);
    // and it reads back
    let back: s3lite_erasure::cmd::formatErasureV3 = serde_json::from_value(v).unwrap();
    assert_eq!(back.Erasure.Sets, f.Erasure.Sets);
    assert_eq!(back.Erasure.This, f.Erasure.This);
}

#[test]
fn the_backend_version_is_read_from_the_file() {
    let v3 = serde_json::to_vec(&newFormatErasureV3(1, 4)).unwrap();
    assert_eq!(formatGetBackendErasureVersion(&v3).unwrap(), "3");
    assert!(formatGetBackendErasureVersion(b"not json").is_err());
    assert!(
        formatGetBackendErasureVersion(br#"{"version":"2","format":"xl","xl":{"version":"3"}}"#).is_err(),
        "outer version"
    );
    assert!(
        formatGetBackendErasureVersion(br#"{"version":"1","format":"fs","xl":{"version":"3"}}"#).is_err(),
        "backend"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn init_writes_one_distinct_format_per_drive_and_loads_back_in_quorum() {
    let ds = open_drives("fmt", 4);
    let disks = apis(&ds);
    let errs: Vec<Option<anyhow::Error>> = (0..4).map(|_| None).collect();
    let reference = initFormatErasure(&ctx(), &disks, 1, 4, "deploy-1", &errs)
        .await
        .unwrap();
    assert_eq!(reference.Erasure.This, "", "the quorum format does not name a drive");
    assert_eq!(reference.formatMetaV1.ID, "deploy-1");

    let (formats, errs) = loadFormatErasureAll(&disks, false).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    let this: HashSet<String> = formats
        .iter()
        .map(|f| f.as_ref().unwrap().Erasure.This.clone())
        .collect();
    assert_eq!(this.len(), 4, "each drive knows its own id");
    for (i, f) in formats.iter().enumerate() {
        let f = f.as_ref().unwrap();
        assert_eq!(
            f.Erasure.This, reference.Erasure.Sets[0][i],
            "drive {i} sits at its endpoint position"
        );
        formatErasureV3Check(&reference, f).unwrap();
        checkFormatErasureValue(f, disks[i].as_ref()).unwrap();
    }
    checkFormatErasureValues(&formats, &disks, 4).unwrap();
    assert_eq!(
        getFormatErasureInQuorum(&formats).unwrap().Erasure.Sets,
        reference.Erasure.Sets
    );
    // the drive took its id from the format
    assert_eq!(
        disks[2].as_ref().unwrap().GetDiskID().unwrap(),
        reference.Erasure.Sets[0][2]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unformatted_drive_loads_as_unformatted() {
    let d = open_drive("fmt-un", 0);
    let r = loadFormatErasure(&d.api(), false).await;
    assert!(is_err(&r, &SE::UnformattedDisk), "{r:?}");
    let (formats, errs) = loadFormatErasureAll(&[Some(d.api()), None], false).await;
    assert!(formats.iter().all(Option::is_none));
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &SE::UnformattedDisk));
    assert!(
        s3lite_errkit::has(errs[1].as_ref().unwrap(), &SE::DiskNotFound),
        "an absent drive is not found"
    );
    assert!(shouldInitErasureDisks(&[
        some(SE::UnformattedDisk),
        some(SE::UnformattedDisk)
    ]));
    assert!(!shouldInitErasureDisks(&[some(SE::UnformattedDisk), None]));
    assert!(quorumUnformattedDisks(&[
        some(SE::UnformattedDisk),
        some(SE::UnformattedDisk),
        None
    ]));
    assert!(!quorumUnformattedDisks(&[some(SE::UnformattedDisk), None, None, None]));
    assert_eq!(countErrs(&[None, None, some(SE::DiskNotFound)], None), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saving_needs_a_drive_and_a_format() {
    let d = open_drive("fmt-sv", 0);
    let f = newFormatErasureV3(1, 1);
    assert!(is_err(&saveFormatErasure(None, Some(&f), "", &DefaultEngineHost).await, &SE::DiskNotFound));
    assert!(is_err(
        &saveFormatErasure(Some(&d.api()), None, "", &DefaultEngineHost).await,
        &SE::DiskNotFound
    ));
    let mut f = newFormatErasureV3(1, 1);
    f.Erasure.This = f.Erasure.Sets[0][0].clone();
    saveFormatErasure(Some(&d.api()), Some(&f), "", &DefaultEngineHost).await.unwrap();
    let back = loadFormatErasure(&d.api(), false).await.unwrap();
    assert_eq!(back.Erasure.This, f.Erasure.This);
    assert!(d.path(".minio.sys/format.json").exists());
}

#[test]
fn drives_of_another_deployment_or_layout_are_refused() {
    let a = newFormatErasureV3(1, 4);
    let b = newFormatErasureV3(1, 4);
    assert!(formatErasureV3Check(&a, &b).is_err(), "different drive ids");
    let c = newFormatErasureV3(2, 2);
    assert!(formatErasureV3Check(&a, &c).is_err(), "different set count");

    let mut f = newFormatErasureV3(1, 4);
    f.Erasure.This = f.Erasure.Sets[0][0].clone();
    assert!(
        checkFormatErasureValues(&[Some(f.clone()), None, None, None], &[None, None, None, None], 2).is_err(),
        "set size"
    );
    assert!(
        checkFormatErasureValues(&[Some(f.clone())], &[None], 4).is_err(),
        "drive count differs from the layout"
    );
    f.Erasure.Version = "2".to_string();
    assert!(checkFormatErasureValue(&f, None).is_err(), "only version 3 is current");
}

#[test]
fn a_format_without_sets_is_an_error_not_a_panic() {
    let mut f = newFormatErasureV3(1, 4);
    f.Erasure.Sets = Vec::new();
    let r = catch_panic(|| checkFormatErasureValues(&[Some(f.clone())], &[None], 4));
    assert!(matches!(r, Ok(Err(_))), "{r:?}");
}

#[test]
fn quorum_needs_agreement_on_the_drive_count() {
    assert!(getFormatErasureInQuorum(&[None, None]).is_err(), "nothing readable");
    let a = newFormatErasureV3(1, 4);
    let b = newFormatErasureV3(1, 8);
    let got = getFormatErasureInQuorum(&[Some(a.clone()), Some(a.clone()), Some(b), None]).unwrap();
    assert_eq!(got.Drives(), 4);
}

#[test]
fn the_default_parity_depends_on_the_set_size() {
    assert_eq!(ecDrivesNoConfig(16).unwrap(), 4);
    assert_eq!(ecDrivesNoConfig(4).unwrap(), 2);
    assert_eq!(ecDrivesNoConfig(2).unwrap(), 1);
}

#[test]
fn an_empty_this_is_detected_only_for_single_set_layouts() {
    let mut one = newFormatErasureV3(1, 2);
    assert!(formatErasureV3ThisEmpty(&[Some(one.clone())]));
    one.Erasure.This = one.Erasure.Sets[0][0].clone();
    assert!(!formatErasureV3ThisEmpty(&[Some(one)]));
    assert!(
        !formatErasureV3ThisEmpty(&[Some(newFormatErasureV3(2, 2)), None]),
        "multi-set layouts never lacked it"
    );
}

fn write_format(dir: &std::path::Path, json: &str) {
    std::fs::create_dir_all(dir.join(".minio.sys")).unwrap();
    std::fs::write(dir.join(".minio.sys/format.json"), json).unwrap();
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
    let dir = tmpdir("v1");
    write_format(
        &dir,
        r#"{"version":"1","format":"xl","xl":{"version":"1","drive":"d-1","jbod":["d-1","d-2","d-3","d-4"]}}"#,
    );
    std::fs::create_dir_all(dir.join(".minio.sys/multipart/abc")).unwrap();
    std::fs::write(dir.join(".minio.sys/multipart/abc/xl.meta"), b"old").unwrap();

    let (data, fi) = formatErasureMigrate(dir.to_str().unwrap(), &DefaultEngineHost).unwrap();
    let f: s3lite_erasure::cmd::formatErasureV3 = serde_json::from_slice(&data).unwrap();
    assert_eq!(f.Erasure.Version, "3");
    assert_eq!(f.Erasure.This, "d-1");
    assert_eq!(f.Erasure.Sets, vec![vec!["d-1", "d-2", "d-3", "d-4"]]);
    assert_eq!(f.Erasure.DistributionAlgo, "CRCMOD", "the legacy distribution is kept");
    assert!(fi.len() > 0);
    assert_eq!(
        std::fs::read(dir.join(".minio.sys/format.json")).unwrap(),
        data,
        "the file on disk was rewritten"
    );
    assert!(
        !dir.join(".minio.sys/multipart/abc").exists(),
        "the V2 multipart tree was moved aside"
    );
    let trash = std::fs::read_dir(dir.join(".minio.sys/tmp/.trash")).unwrap().count();
    assert_eq!(trash, 1, "into the deleted area");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_current_version_is_returned_untouched() {
    let dir = tmpdir("v3");
    let mut f = newFormatErasureV3(1, 2);
    f.Erasure.This = f.Erasure.Sets[0][0].clone();
    let json = serde_json::to_string(&f).unwrap();
    write_format(&dir, &json);
    let before = std::fs::metadata(dir.join(".minio.sys/format.json"))
        .unwrap()
        .modified()
        .unwrap();
    let (data, _) = formatErasureMigrate(dir.to_str().unwrap(), &DefaultEngineHost).unwrap();
    assert_eq!(data, json.as_bytes());
    assert_eq!(
        std::fs::metadata(dir.join(".minio.sys/format.json"))
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hostile_format_files_are_errors_not_panics() {
    let dir = tmpdir("bad");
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
        write_format(&dir, c);
        let r = catch_panic(|| formatErasureMigrate(dir.to_str().unwrap(), &DefaultEngineHost).is_err());
        assert!(r.is_ok(), "format.json {c:?} must not panic: {r:?}");
        let g = catch_panic(|| formatGetBackendErasureVersion(c.as_bytes()).is_err());
        assert!(g.is_ok(), "version probe of {c:?}: {g:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn migrating_a_missing_format_is_an_error() {
    let dir = tmpdir("none");
    assert!(formatErasureMigrate(dir.to_str().unwrap(), &DefaultEngineHost).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
