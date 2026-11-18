use super::*;
use crate::tests::TempDir;
use s3lite_testkit::catch_panic;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const RW_CREATE: i32 = libc::O_RDWR | libc::O_CREAT;

fn io_kind(e: &anyhow::Error) -> std::io::ErrorKind {
    e.downcast_ref::<std::io::Error>().expect("an io error").kind()
}

fn already_locked(e: &anyhow::Error) -> bool {
    e.downcast_ref::<ErrAlreadyLockedError>().is_some()
}

// ----------------------------------------------------------------------------------------------- ErrAlreadyLocked

#[test]
fn already_locked_error_has_the_go_text_and_compares_equal() {
    assert_eq!(ERR_ALREADY_LOCKED.to_string(), "file already locked");
    assert_eq!(format!("{:?}", ERR_ALREADY_LOCKED), "ErrAlreadyLockedError");
    let copy = ERR_ALREADY_LOCKED;
    assert_eq!(copy, ErrAlreadyLockedError);
    assert_eq!(copy.clone(), ERR_ALREADY_LOCKED);
}

// ----------------------------------------------------------------------------------------------- flock helpers

#[test]
fn flags_map_to_shared_or_exclusive_locks() {
    assert_eq!(flock_type_for(libc::O_RDONLY), Some(libc::LOCK_SH));
    for f in [libc::O_WRONLY, libc::O_RDWR, libc::O_WRONLY | libc::O_CREAT, libc::O_RDWR | libc::O_CREAT] {
        assert_eq!(flock_type_for(f), Some(libc::LOCK_EX), "flag {f:#x}");
    }
    for f in [libc::O_RDONLY | libc::O_CREAT, libc::O_RDWR | libc::O_TRUNC, libc::O_WRONLY | libc::O_APPEND, libc::O_CREAT] {
        assert_eq!(flock_type_for(f), None, "flag {f:#x} is not supported");
    }
}

#[test]
fn flock_reports_bad_descriptors_as_plain_os_errors() {
    let e = flock_fd(i32::MAX - 1, libc::LOCK_EX).unwrap_err();
    assert!(!already_locked(&e));
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EBADF));
}

// ----------------------------------------------------------------------------------------------- Open

#[test]
fn open_honours_access_mode_create_and_permissions() {
    let d = TempDir::new("open");
    let p = d.join("new");
    assert_eq!(io_kind(&open(&p, libc::O_RDONLY, 0o600).unwrap_err()), std::io::ErrorKind::NotFound);
    let mut w = open(&p, libc::O_WRONLY | libc::O_CREAT, 0o640).unwrap();
    std::io::Write::write_all(&mut w, b"abc").unwrap();
    drop(w);
    let mut r = open(&p, libc::O_RDONLY, 0).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut r, &mut s).unwrap();
    assert_eq!(s, "abc");
    assert!(std::io::Write::write_all(&mut r, b"x").is_err(), "O_RDONLY is not writable");
    let mut rw = open(&p, libc::O_RDWR, 0).unwrap();
    std::io::Write::write_all(&mut rw, b"Z").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"Zbc");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode & !0o022, 0o640 & !0o022, "mode {mode:o} honours perm modulo the umask");
}

// ----------------------------------------------------------------------------------------------- LockedOpenFile

#[test]
fn locked_open_creates_the_file_and_holds_an_exclusive_lock() {
    let d = TempDir::new("excl");
    let p = d.join("f");
    let held = try_locked_open_file(&p, RW_CREATE, 0o644).unwrap();
    assert!(held.file.0.is_some());
    assert!(held.0.is_some(), "LockedFile derefs to its OsFile");
    let second = try_locked_open_file(&p, RW_CREATE, 0o644).unwrap_err();
    assert!(already_locked(&second), "{second}");
    assert_eq!(second.to_string(), "file already locked");
    let shared = try_locked_open_file(&p, libc::O_RDONLY, 0).unwrap_err();
    assert!(already_locked(&shared), "a writer excludes readers");
}

#[test]
fn dropping_the_locked_file_releases_the_lock() {
    let d = TempDir::new("release");
    let p = d.join("f");
    let held = try_locked_open_file(&p, RW_CREATE, 0o644).unwrap();
    drop(held);
    try_locked_open_file(&p, RW_CREATE, 0o644).expect("lock is free again");
}

#[test]
fn shared_locks_coexist_but_exclude_writers() {
    let d = TempDir::new("shared");
    let p = d.write("f", "data");
    let a = try_locked_open_file(&p, libc::O_RDONLY, 0).unwrap();
    let b = locked_open_file(&p, libc::O_RDONLY, 0).unwrap();
    let w = try_locked_open_file(&p, libc::O_RDWR, 0).unwrap_err();
    assert!(already_locked(&w));
    drop(a);
    assert!(already_locked(&try_locked_open_file(&p, libc::O_WRONLY, 0).unwrap_err()), "one reader left");
    drop(b);
    try_locked_open_file(&p, libc::O_WRONLY, 0).expect("no readers left");
}

#[test]
fn blocking_lock_waits_for_the_holder_to_let_go() {
    let d = TempDir::new("blocking");
    let p = d.join("f");
    let held = locked_open_file(&p, RW_CREATE, 0o644).unwrap();
    let path = p;
    let waiter = std::thread::spawn(move || {
        let t = std::time::Instant::now();
        locked_open_file(&path, RW_CREATE, 0o644).map(|_| t.elapsed())
    });
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(!waiter.is_finished(), "the second locker must block while the first holds the lock");
    drop(held);
    let waited = waiter.join().unwrap().unwrap();
    assert!(waited >= std::time::Duration::from_millis(100), "waited only {waited:?}");
}

#[test]
fn unsupported_flags_are_invalid_argument_errors_naming_the_path() {
    let d = TempDir::new("badflag");
    let p = d.join("f");
    let e = locked_open_file(&p, libc::O_RDWR | libc::O_TRUNC, 0o644).unwrap_err();
    assert_eq!(io_kind(&e), std::io::ErrorKind::InvalidInput);
    assert_eq!(e.to_string(), format!("open {p}: invalid argument"));
    assert!(!std::path::Path::new(&p).exists(), "nothing is created for a rejected flag");
}

#[test]
fn missing_files_cannot_be_locked_for_reading() {
    let d = TempDir::new("missing");
    let e = locked_open_file(&d.join("absent"), libc::O_RDONLY, 0).unwrap_err();
    assert_eq!(io_kind(&e), std::io::ErrorKind::NotFound);
}

#[test]
fn directories_are_rejected_after_taking_the_lock() {
    let d = TempDir::new("dir");
    let e = locked_open_file(d.path().to_str().unwrap(), libc::O_RDONLY, 0).unwrap_err();
    assert_eq!(e.to_string(), format!("open {}: is a directory", d.path().display()));
    assert_eq!(io_kind(&e), std::io::ErrorKind::Other);
}

#[test]
fn writers_in_many_threads_exclude_each_other() {
    let d = TempDir::new("race");
    let p = d.join("f");
    let winners = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let start = Arc::new(std::sync::Barrier::new(8));
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let (p, winners, start) = (p.clone(), winners.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                match try_locked_open_file(&p, RW_CREATE, 0o644) {
                    Ok(f) => {
                        winners.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        drop(f);
                    }
                    Err(e) => assert!(already_locked(&e), "{e}"),
                }
            })
        })
        .collect();
    hs.into_iter().for_each(|h| h.join().unwrap());
    assert_eq!(winners.load(Ordering::SeqCst), 1, "exactly one thread gets the exclusive lock");
}

// ----------------------------------------------------------------------------------------------- OsFile / RLockedFile

#[test]
fn os_file_closes_once() {
    let d = TempDir::new("osfile");
    let mut f = OsFile(Some(std::fs::File::create(d.join("f")).unwrap()));
    f.close().unwrap();
    assert!(f.0.is_none());
    assert_eq!(io_kind(&f.close().unwrap_err()), std::io::ErrorKind::InvalidInput);
    assert_eq!(io_kind(&OsFile(None).close().unwrap_err()), std::io::ErrorKind::InvalidInput);
}

#[test]
fn lock_types_have_debug_output() {
    let d = TempDir::new("debug");
    let r = r_locked_open_file(&d.write("f", "x")).unwrap();
    let text = format!("{:?}", r);
    assert!(text.starts_with("RLockedFile { locked_file: LockedFile { file: OsFile(Some("), "{text}");
    assert!(text.contains("refs: 1"), "{text}");
    assert_eq!(format!("{:?}", OsFile(None)), "OsFile(None)");
}

#[test]
fn rlocked_open_file_starts_with_one_reference() {
    let d = TempDir::new("rlock");
    let p = d.write("f", "x");
    let r = r_locked_open_file(&p).unwrap();
    assert_eq!(r.refs.load(Ordering::SeqCst), 1);
    assert!(!r.is_closed());
    assert!(r.file.0.is_some(), "Deref reaches the locked file and its os file");
    assert_eq!(io_kind(&r_locked_open_file(&d.join("absent")).err().unwrap()), std::io::ErrorKind::NotFound);
}

#[test]
fn rlocked_file_requires_a_locked_file() {
    assert_eq!(io_kind(&new_r_locked_file(None).err().unwrap()), std::io::ErrorKind::InvalidInput);
}

#[test]
fn rlocked_file_closes_the_descriptor_with_the_last_reference() {
    let d = TempDir::new("rlock-close");
    let p = d.write("f", "x");
    let mut r = r_locked_open_file(&p).unwrap();
    r.inc_lock_ref();
    r.inc_lock_ref();
    assert_eq!(r.refs.load(Ordering::SeqCst), 3);
    r.close().unwrap();
    r.close().unwrap();
    assert!(!r.is_closed());
    assert!(r.file.0.is_some(), "readers are left, the descriptor stays open");
    assert!(already_locked(&try_locked_open_file(&p, libc::O_RDWR, 0).unwrap_err()), "read lock still held");
    r.close().unwrap();
    assert!(r.is_closed());
    assert!(r.file.0.is_none());
    try_locked_open_file(&p, libc::O_RDWR, 0).expect("last Close released the flock");
}

#[test]
fn closing_a_closed_rlocked_file_is_an_invalid_argument() {
    let d = TempDir::new("rlock-closed");
    let mut r = r_locked_open_file(&d.write("f", "x")).unwrap();
    r.close().unwrap();
    assert_eq!(io_kind(&r.close().unwrap_err()), std::io::ErrorKind::InvalidInput);
    assert_eq!(r.refs.load(Ordering::SeqCst), 0, "a failed Close must not drive the count negative");
}

#[test]
fn rlocked_file_reference_counting_is_thread_safe() {
    let d = TempDir::new("rlock-threads");
    let r = Arc::new(r_locked_open_file(&d.write("f", "x")).unwrap());
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let r = r.clone();
            std::thread::spawn(move || (0..1000).for_each(|_| r.inc_lock_ref()))
        })
        .collect();
    hs.into_iter().for_each(|h| h.join().unwrap());
    assert_eq!(r.refs.load(Ordering::SeqCst), 8001);
}

#[test]
fn a_panicking_holder_does_not_poison_the_reference_mutex() {
    let d = TempDir::new("rlock-panic");
    let r = Arc::new(r_locked_open_file(&d.write("f", "x")).unwrap());
    let r2 = r.clone();
    let res = catch_panic(move || {
        let _g = r2.mutex.lock();
        panic!("holder died with the lock");
    });
    assert_eq!(res.unwrap_err(), "holder died with the lock");
    r.inc_lock_ref();
    assert_eq!(r.refs.load(Ordering::SeqCst), 2);
    assert!(!r.is_closed(), "parking_lot mutexes stay usable after a panic");
}
