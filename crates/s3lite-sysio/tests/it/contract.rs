//! The public contract of s3lite-sysio as a downstream crate sees it: only `s3lite_sysio::{disk, lock, mountinfo, sys}`.
//! These are the call patterns of the storage layer (xl-storage opens drives, locks format files, checks mounts).
use s3lite_sysio::{disk, lock, mountinfo, sys};

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("s3lite-sysio-it-{}-{}", name, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn drive_setup_sequence() {
    let d = scratch("drive");
    let root = d.to_str().unwrap();

    // 1. the export path must not contain sub-mounts, and is not a mount point of its own
    mountinfo::check_cross_device(&[root.to_string()]).unwrap();
    assert!(!mountinfo::is_likely_mount_point(root));

    // 2. capacity and device identity, then "is this the root disk?"
    let info = disk::get_info(root, true).unwrap();
    assert!(info.total > 0 && info.free <= info.total && info.used == info.total - info.free);
    assert!(disk::same_disk(root, root).unwrap());
    assert!(disk::is_root_disk(root, root).unwrap());

    // 3. format file under an exclusive lock; a second opener is told so
    let fmt = d.join("format.json");
    let held = lock::try_locked_open_file(fmt.to_str().unwrap(), libc::O_RDWR | libc::O_CREAT, 0o644).unwrap();
    let error = lock::try_locked_open_file(fmt.to_str().unwrap(), libc::O_RDWR | libc::O_CREAT, 0o644).unwrap_err();
    assert_eq!(error.downcast_ref::<lock::ErrAlreadyLockedError>(), Some(&lock::ERR_ALREADY_LOCKED));
    drop(held);

    // 4. aligned O_DIRECT block
    let block = disk::aligned_block(4096);
    assert_eq!(block.as_ptr() as usize % 4096, 0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn process_limits_are_consistent() {
    let (current, max) = sys::get_max_open_file_limit().unwrap();
    assert!(current <= max);
    sys::set_max_open_file_limit(current, max).unwrap();
    assert_eq!(sys::get_max_open_file_limit().unwrap(), (current, max));
    let (mcur, mmax) = sys::get_max_memory_limit().unwrap();
    assert!(mcur <= mmax);
    assert!(sys::get_max_threads().unwrap() > 0);
}

#[test]
fn read_locks_are_reference_counted() {
    let d = scratch("rlock");
    let f = d.join("f");
    std::fs::write(&f, "x").unwrap();
    let mut r = lock::r_locked_open_file(f.to_str().unwrap()).unwrap();
    r.inc_lock_ref();
    r.close().unwrap();
    assert!(!r.is_closed());
    r.close().unwrap();
    assert!(r.is_closed());
    let _ = std::fs::remove_dir_all(d);
}
