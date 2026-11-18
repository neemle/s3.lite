//! The OS helpers of the crate: reliable mkdir / rename / remove, directory reads, the OS metrics and their names.
use crate::common::*;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::StorageError as SE;
use s3lite_xl_storage::cmd::*;
use std::path::PathBuf;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("s3lite-xl-os-{}-{}-{}", tag, std::process::id(), line_id()));
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
    fn s(&self, rel: &str) -> String {
        self.0.join(rel).to_str().unwrap().to_string()
    }
    fn base(&self) -> String {
        self.0.to_str().unwrap().to_string()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn line_id() -> usize {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn mkdir_all_creates_parents_and_is_idempotent() {
    let d = Dir::new("mkdir");
    make_all_directories(env(), &d.s("a/b/c"), FileMode(0o777), &d.base()).unwrap();
    assert!(d.0.join("a/b/c").is_dir());
    make_all_directories(env(), &d.s("a/b/c"), FileMode(0o777), &d.base()).expect("an existing directory is fine");
}

#[test]
fn mkdir_all_refuses_empty_paths_file_parents_and_long_names() {
    let d = Dir::new("mkdirerr");
    let error = make_all_directories(env(), "", FileMode(0o777), "").unwrap_err();
    assert!(error.to_string().to_lowercase().contains("invalid"), "{error:#}");

    std::fs::write(d.0.join("file"), b"x").unwrap();
    let error = make_all_directories(env(), &d.s("file/sub"), FileMode(0o777), &d.base()).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "a file as parent: {error:#}");

    let long = "n".repeat(300);
    let error = make_all_directories(env(), &d.s(&long), FileMode(0o777), &d.base()).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[test]
fn rename_all_creates_the_destination_parents() {
    let d = Dir::new("rename");
    std::fs::create_dir_all(d.0.join("src")).unwrap();
    std::fs::write(d.0.join("src/f"), b"data").unwrap();
    rename_all(env(), &d.s("src/f"), &d.s("x/y/z/f"), &d.base()).unwrap();
    assert_eq!(std::fs::read(d.0.join("x/y/z/f")).unwrap(), b"data");
    assert!(!d.0.join("src/f").exists());
}

#[test]
fn rename_all_of_a_missing_source_is_file_not_found() {
    let d = Dir::new("renamemiss");
    let error = rename_all(env(), &d.s("nope"), &d.s("dst"), &d.base()).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}

#[test]
fn remove_all_removes_trees_and_validates_input() {
    let d = Dir::new("remove");
    std::fs::create_dir_all(d.0.join("t/u/v")).unwrap();
    std::fs::write(d.0.join("t/u/v/f"), b"x").unwrap();
    remove_directory_tree(env(), &d.s("t")).unwrap();
    assert!(!d.0.join("t").exists());
    remove_directory_tree(env(), &d.s("t")).expect("removing what is not there succeeds, like os.RemoveAll");

    assert!(remove_directory_tree(env(), "").is_err(), "an empty path is never a removal target");
    std::fs::write(d.0.join("file"), b"x").unwrap();
    let error = remove_directory_tree(env(), &d.s("file/child")).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
}

#[test]
fn read_dir_lists_files_and_directories_with_a_trailing_slash() {
    let d = Dir::new("readdir");
    std::fs::create_dir_all(d.0.join("sub")).unwrap();
    std::fs::write(d.0.join("a"), b"x").unwrap();
    std::fs::write(d.0.join("b"), b"x").unwrap();
    let mut all = read_dir(env(), &d.base()).unwrap();
    all.sort();
    assert_eq!(all, vec!["a", "b", "sub/"]);
    assert_eq!(read_dir_n(env(), &d.base(), 2).unwrap().len(), 2, "count limits the result");
    assert!(
        read_dir_n(env(), &d.s("missing"), 1).is_err(),
        "a missing directory is an error"
    );
}

#[test]
fn read_dir_fn_visits_every_entry_and_stops_on_the_first_callback_error() {
    let d = Dir::new("readdirfn");
    std::fs::create_dir_all(d.0.join("sub")).unwrap();
    std::fs::write(d.0.join("f"), b"x").unwrap();
    let mut seen: Vec<(String, bool)> = Vec::new();
    read_dir_fn(env(), &d.base(), |name, mode| {
        seen.push((name, mode == FileMode::DIR));
        Ok(())
    })
    .unwrap();
    seen.sort();
    assert_eq!(seen, vec![("f".to_string(), false), ("sub".to_string(), true)]);

    let mut n = 0;
    read_dir_fn(env(), &d.base(), |_, _| {
        n += 1;
        Err(anyhow::Error::new(SE::DoneForNow))
    })
    .expect("DoneForNow ends the walk without an error");
    assert_eq!(n, 1, "the walk stops where the callback asks for it");
    read_dir_fn(env(), &d.s("missing"), |_, _| Ok(())).expect("a missing directory is an empty listing for readDirFn");
}

#[test]
fn is_dir_empty_both_ways() {
    use std::os::unix::fs::MetadataExt;
    let d = Dir::new("empty");
    std::fs::create_dir_all(d.0.join("e")).unwrap();
    std::fs::create_dir_all(d.0.join("n/child")).unwrap();
    // legacy: a real directory read. Any entry (file or directory) makes the directory non-empty.
    assert!(is_dir_empty(env(), &d.s("e"), true));
    assert!(!is_dir_empty(env(), &d.s("n"), true));
    assert!(!is_dir_empty(env(), &d.s("missing"), true));
    // fast path: "no subdirectory" is read from the link count (2 for a directory without subdirectories), which only
    // filesystems with Unix link counts report; the check follows the filesystem under the temp dir.
    if std::fs::metadata(d.0.join("e")).unwrap().nlink() == 2 {
        assert!(is_dir_empty(env(), &d.s("e"), false));
        assert!(
            !is_dir_empty(env(), &d.s("n"), false),
            "a subdirectory (an object) makes the directory non-empty"
        );
    }
    assert!(!is_dir_empty(env(), &d.s("missing"), false));
}

#[test]
fn mkdir_all_creates_exactly_the_requested_chain() {
    // Regression: the parent scan of osMkdirAll compared a negated byte with b'/', never stopped at the separator and
    // made
    // a directory for every prefix of the last element ("obj/fil", "obj/fi", ...) next to the real one.
    let d = Dir::new("mkdirexact");
    make_all_directories(env(), &d.s("top/sub/leaf-name"), FileMode(0o777), &d.base()).unwrap();
    let mut top: Vec<String> = std::fs::read_dir(d.0.join("top"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    top.sort();
    assert_eq!(top, vec!["sub"]);
    let mut sub: Vec<String> = std::fs::read_dir(d.0.join("top/sub"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    sub.sort();
    assert_eq!(sub, vec!["leaf-name"]);
    let mut root: Vec<String> = std::fs::read_dir(&d.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    root.sort();
    assert_eq!(root, vec!["top"], "nothing else was created next to the chain");
}

#[test]
fn the_os_report_names_the_calls_that_ran_and_leaves_out_the_others() {
    use s3lite_sysio::fsops::oflag;
    let host = TestEnv::new();
    let fresh = host.os.report();
    assert!(fresh.life_time_ops.is_none() && fresh.last_minute.operations.is_none(), "nothing ran yet");

    let d = Dir::new("metrics");
    let host: &TestEnv = &host;
    mkdir(host, &d.s("m"), FileMode(0o777)).unwrap();
    std::fs::write(d.0.join("m/f"), b"x").unwrap();
    lstat(host, &d.s("m")).unwrap();
    fetch_stat(host, &d.s("m")).unwrap();
    check_access(host, &d.s("m")).unwrap();
    let file = open(host, &d.s("m/f")).unwrap();
    fdatasync(host, &file, &d.s("m/f")).unwrap();
    open_file(host, &d.s("m/f"), READ_MODE, FileMode(0o666)).unwrap();
    let write_mode = 0x1000 | libc::O_NONBLOCK; // O_DSYNC
    open_file(host, &d.s("m/g"), write_mode | oflag::CREATE | oflag::WRONLY, FileMode(0o666)).unwrap();
    // The direct I/O open is counted whether the filesystem supports it or not.
    let _ = open_file_direct_io(host, &d.s("m/h"), oflag::CREATE | oflag::WRONLY, FileMode(0o666));
    rename(host, &d.s("m/g"), &d.s("m/g2")).unwrap();
    remove_entries(host, &d.s("m/g2")).unwrap();
    remove_all(host, &d.s("m")).unwrap();

    let report = host.os.report();
    let mut ran: Vec<String> = report.life_time_ops.expect("lifetime operations").into_keys().collect();
    ran.sort();
    assert_eq!(
        ran,
        [
            "Access", "Fdatasync", "Lstat", "Mkdir", "Open", "OpenFileDirectIO", "OpenFileR", "OpenFileW", "Remove",
            "RemoveAll", "Rename", "Stat"
        ],
        "the names are part of the trace output (`os.<name>`) that operators read"
    );
    let mut timed: Vec<String> = report.last_minute.operations.expect("last minute operations").into_keys().collect();
    timed.sort();
    assert_eq!(timed, ran, "every call that ran has its latency of the last minute");
}
