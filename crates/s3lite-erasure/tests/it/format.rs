//! `format.json` (formatErasureV3): construction, wire shape, writing and loading on real drives, quorum selection,
//! cross-checks between drives, migration of the old versions and hostile files.
use crate::common::{Drive, LegacyHost, apis, ctx, is_err, open_drive, open_drive_at, open_drives, sys};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_erasure::cmd::{
    check_format_erasure_value, check_format_erasure_values, close_storage_disks, FormatLayout, count_errs, ec_drives_no_config, format_erasure_migrate,
    format_erasure_migrate_v1_to_v2, new_heal_format_sets,
    format_erasure_v3_check, format_get_backend_erasure_version, get_format_erasure_in_quorum,
    init_format_erasure, load_format_erasure, load_format_erasure_all, new_format_erasure_v3, quorum_unformatted_disks,
    save_format_erasure, should_init_erasure_disks,
};
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::StorageError as SE;
use std::collections::HashSet;

fn some(entry: SE) -> Option<anyhow::Error> {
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

/// A host that records the healing trackers it was asked to store.
struct TrackerHost(std::sync::Mutex<Vec<String>>);

#[async_trait::async_trait]
impl s3lite_erasure::env::EngineHost for TrackerHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        sys()
    }
    async fn save_healing_tracker(&self, _ctx: &s3lite_ctx::Ctx, tracker: &mut s3lite_ports::cmd::HealingTracker) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(tracker.heal_id.clone());
        Ok(())
    }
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

fn write_format(directory: &std::path::Path, json: &str) {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    std::fs::write(directory.join(".minio.sys/format.json"), json).unwrap();
}

fn tmpdir(tag: &str) -> std::path::PathBuf {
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

/// A host whose multipart tree cannot be moved: the drive "is on fire".
struct BurningHost;

impl s3lite_erasure::env::EngineHost for BurningHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        sys()
    }
    fn rename_all(&self, _source: &str, _destination: &str, _base_dir: &str) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("drive is on fire"))
    }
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

/// A host that hands the same drive out for every endpoint.
struct OneDrive(std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>);

impl s3lite_erasure::env::EngineHost for OneDrive {
    fn new_storage_api(
        &self,
        _endpoint: s3lite_types::cmd::Endpoint,
        _options: s3lite_erasure::env::StorageOpts,
    ) -> anyhow::Result<std::sync::Arc<dyn s3lite_ports::ports::storage::StorageAPI>> {
        Ok(self.0.clone())
    }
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
