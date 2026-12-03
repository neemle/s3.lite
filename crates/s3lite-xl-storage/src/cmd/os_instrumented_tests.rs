//! The OS calls of a drive, counted and timed: while somebody listens on the OS trace every counted call publishes
//! itself there with the name of the metric and the paths it was given, and the counters of the drive report what
//! they counted since the drive started. The files are real; the host is the plain one of library use, with its own
//! trace bus and its own counters.
use crate::admin_types;
use crate::cmd::xl_storage_noatime_supported::WRITE_MODE;
use crate::host::DefaultXlStorageHost;
use s3lite_sysio::fsmode::FileMode;
use s3lite_sysio::fsops::oflag;
use std::collections::BTreeMap;
use std::path::PathBuf;
use super::*;

/// The directory of this test, removed again when the test ends.
struct UnitDir {
    dir: PathBuf,
}

impl UnitDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("s3lite-xl-os-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        UnitDir { dir }
    }

    fn child(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for UnitDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn every_counted_os_call_publishes_itself_on_the_os_trace() {
    let temp = UnitDir::new("trace");
    let host = DefaultXlStorageHost::new();
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<admin_types::TraceInfo>(64);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    host.trace().subscribe(admin_types::TRACE_OS, sender, done.token().clone(), None).unwrap();

    let volume = temp.child("vol");
    mkdir(&host, &volume, FileMode(0o755)).unwrap();
    let object = temp.child("vol/part.1");
    let written = open_file(&host, &object, oflag::CREATE | oflag::TRUNC | oflag::WRONLY | WRITE_MODE, FileMode(0o644)).unwrap();
    fdatasync(&host, &written, &object).unwrap();
    drop(written);
    open_file(&host, &object, oflag::RDONLY, FileMode(0)).unwrap();
    open(&host, &object).unwrap();
    open_file_direct_io(&host, &object, oflag::RDONLY, FileMode(0)).unwrap();
    lstat(&host, &object).unwrap();
    fetch_stat(&host, &object).unwrap();
    check_access(&host, &object).unwrap();
    let renamed = temp.child("vol/part.2");
    rename(&host, &object, &renamed).unwrap();
    remove_entries(&host, &renamed).unwrap();
    remove_all(&host, &volume).unwrap();

    let mut published: BTreeMap<String, String> = BTreeMap::new();
    while let Ok(event) = receiver.try_recv() {
        assert_eq!(event.trace_type, admin_types::TRACE_OS, "the OS trace carries OS events");
        published.insert(event.func_name, event.path);
    }
    assert_eq!(
        published,
        BTreeMap::from([
            ("os.Mkdir".to_string(), volume.clone()),
            ("os.OpenFileW".to_string(), object.clone()),
            ("os.Fdatasync".to_string(), object.clone()),
            ("os.OpenFileR".to_string(), object.clone()),
            ("os.Open".to_string(), object.clone()),
            ("os.OpenFileDirectIO".to_string(), object.clone()),
            ("os.Lstat".to_string(), object.clone()),
            ("os.Stat".to_string(), object.clone()),
            ("os.Access".to_string(), object.clone()),
            ("os.Rename".to_string(), format!("{object} -> {renamed}")),
            ("os.Remove".to_string(), renamed.clone()),
            ("os.RemoveAll".to_string(), volume.clone()),
        ]),
        "every counted call published once, with the paths it was given"
    );
}

#[test]
fn the_counters_of_a_drive_report_the_calls_it_made_and_the_time_they_took() {
    let temp = UnitDir::new("counters");
    let host = DefaultXlStorageHost::new();

    let volume = temp.child("vol");
    mkdir(&host, &volume, FileMode(0o755)).unwrap();
    let object = temp.child("vol/xl.meta");
    std::fs::write(&object, b"meta").unwrap();
    fetch_stat(&host, &object).unwrap();
    fetch_stat(&host, &object).unwrap();

    let report = host.os_metrics().report();
    let counted = report.life_time_ops.expect("a drive that made calls counts them");
    assert_eq!(counted.get("Mkdir").copied(), Some(1), "one mkdir");
    assert_eq!(counted.get("Stat").copied(), Some(2), "two stats");
    assert!(!counted.contains_key("Remove"), "a call that was never made is not reported at all");

    let last_minute = report.last_minute.operations.expect("the calls of the last minute carry their latency");
    assert_eq!(last_minute.get("Stat").map(|action| action.count), Some(2), "both stats are in the last minute");
    assert_eq!(last_minute.get("Mkdir").map(|action| action.count), Some(1), "and so is the mkdir");
}
