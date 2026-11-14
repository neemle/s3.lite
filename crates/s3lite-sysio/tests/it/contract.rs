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
    mountinfo::CheckCrossDevice(&[root.to_string()]).unwrap();
    assert!(!mountinfo::IsLikelyMountPoint(root));

    // 2. capacity and device identity, then "is this the root disk?"
    let info = disk::GetInfo(root, true).unwrap();
    assert!(info.Total > 0 && info.Free <= info.Total && info.Used == info.Total - info.Free);
    assert!(disk::SameDisk(root, root).unwrap());
    assert!(disk::IsRootDisk(root, root).unwrap());

    // 3. format file under an exclusive lock; a second opener is told so
    let fmt = d.join("format.json");
    let held = lock::TryLockedOpenFile(fmt.to_str().unwrap(), libc::O_RDWR | libc::O_CREAT, 0o644).unwrap();
    let err = lock::TryLockedOpenFile(fmt.to_str().unwrap(), libc::O_RDWR | libc::O_CREAT, 0o644).unwrap_err();
    assert_eq!(err.downcast_ref::<lock::ErrAlreadyLockedError>(), Some(&lock::ErrAlreadyLocked));
    drop(held);

    // 4. aligned O_DIRECT block
    let block = disk::AlignedBlock(4096);
    assert_eq!(block.as_ptr() as usize % 4096, 0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn process_limits_are_consistent() {
    let (cur, max) = sys::GetMaxOpenFileLimit().unwrap();
    assert!(cur <= max);
    sys::SetMaxOpenFileLimit(cur, max).unwrap();
    assert_eq!(sys::GetMaxOpenFileLimit().unwrap(), (cur, max));
    let (mcur, mmax) = sys::GetMaxMemoryLimit().unwrap();
    assert!(mcur <= mmax);
    #[cfg(target_os = "linux")]
    assert!(sys::GetMaxThreads().unwrap() > 0);
}

#[test]
fn read_locks_are_reference_counted() {
    let d = scratch("rlock");
    let f = d.join("f");
    std::fs::write(&f, "x").unwrap();
    let mut r = lock::RLockedOpenFile(f.to_str().unwrap()).unwrap();
    r.IncLockRef();
    r.Close().unwrap();
    assert!(!r.IsClosed());
    r.Close().unwrap();
    assert!(r.IsClosed());
    let _ = std::fs::remove_dir_all(d);
}
