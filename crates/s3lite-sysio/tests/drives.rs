//! What the system says about drives, mounts and limits, and the aligned input and output of a drive.

use std::io::{Read, Write};

use s3lite_sysio::disk::open_file_direct_io;
use s3lite_sysio::disk::{aligned_block, disable_direct_io, fdatasync, get_drive_stats, get_info, is_root_disk};
use s3lite_sysio::mountinfo::check_cross_device;
use s3lite_sysio::sys::{get_max_open_file_limit, set_max_open_file_limit};

#[test]
fn the_drive_of_a_path_is_described() {
    let info = get_info("/tmp").expect("the drive of /tmp");
    assert!(
        info.total > 0 && info.free <= info.total && !info.fs_type.is_empty(),
        "{info:?}"
    );
    assert_eq!(info.used, info.total - info.free);
    assert!(get_info("/no/such/path").is_err());
    assert!(get_info("nul\0byte").is_err());
    assert!(is_root_disk("/", "/").expect("the root"));
    // proc is a file system of its own
    assert!(!is_root_disk("/proc", "/").expect("another"));
    assert!(is_root_disk("/no/such/path", "/").is_err());
}

fn has_counters(device: &std::fs::DirEntry) {
    let name = device.file_name().into_string().expect("its numbers");
    let (major, minor) = name.split_once(':').expect("major and minor");
    if let Err(error) = get_drive_stats(major.parse().expect("major"), minor.parse().expect("minor")) {
        assert!(!device.path().join("stat").exists(), "{name}: {error}");
    }
}

#[test]
fn a_device_without_statistics_is_refused() {
    assert!(get_drive_stats(u32::MAX, u32::MAX).is_err());
    // every block device the system lists has its counters, unless it went away meanwhile
    let listed = match std::fs::read_dir("/sys/dev/block") {
        Ok(listed) => listed,
        Err(absent) => return assert_eq!(absent.kind(), std::io::ErrorKind::NotFound, "{absent}"),
    };
    for entry in listed {
        has_counters(&entry.expect("a block device"));
    }
}

#[test]
fn an_aligned_block_is_written_past_the_cache() {
    let mut block = aligned_block(5000);
    assert_eq!((block.len(), block.as_ptr() as usize % 4096), (5000, 0));
    block.fill(3);
    assert!(block.iter().all(|byte| *byte == 3));
    // the directory of the sources is on a file system that takes direct input and output, tmpfs may not
    let path = format!("{}/aligned-{}", env!("CARGO_TARGET_TMPDIR"), std::process::id());
    let create = libc::O_CREAT | libc::O_WRONLY;
    let mut file = match open_file_direct_io(&path, create, 0o600) {
        Ok(file) => file,
        // a file system without direct input and output says so when the file is opened
        Err(refused) => {
            let code = refused
                .downcast_ref::<std::io::Error>()
                .and_then(std::io::Error::raw_os_error);
            assert_eq!(code, Some(libc::EINVAL), "{refused}");
            let _ = std::fs::remove_file(&path);
            return;
        }
    };
    let mut block = aligned_block(8192);
    block.fill(9);
    file.write_all(&block).expect("written");
    disable_direct_io(&file).expect("cached from here on");
    file.write_all(b"tail").expect("an unaligned write");
    fdatasync(&file).expect("synced");
    let mut read = Vec::new();
    let mut reading = open_file_direct_io(&path, libc::O_RDONLY, 0).expect("opened");
    disable_direct_io(&reading).expect("cached");
    reading.read_to_end(&mut read).expect("read");
    assert_eq!((read.len(), &read[8192..]), (8196, b"tail".as_slice()));
    std::fs::remove_file(&path).expect("removed");
}

#[test]
fn mounts_below_a_path_are_refused() {
    check_cross_device(&[]).expect("nothing to check");
    let refused = check_cross_device(&["/".to_string()]).expect_err("proc is mounted below the root");
    assert!(refused.to_string().contains("/proc"), "{refused}");
    check_cross_device(&["/proc/self/fd".to_string()]).expect("nothing is mounted there");
    assert!(check_cross_device(&["relative".to_string()]).is_err());
}

#[test]
fn the_limit_of_open_files_is_read_and_set() {
    let (current, max) = get_max_open_file_limit().expect("the limit");
    assert!(current <= max);
    set_max_open_file_limit(current, max).expect("set to what it is");
    assert_eq!(get_max_open_file_limit().expect("the limit"), (current, max));
    set_max_open_file_limit(max, current.saturating_sub(1)).expect_err("above the maximum");
}
