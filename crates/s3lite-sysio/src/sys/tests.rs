//! Process limits: the observable behaviour of the syscall wrappers.
use super::*;
use crate::tests::TempDir;

fn os_error(error: &anyhow::Error) -> Option<i32> {
    error.downcast_ref::<std::io::Error>().unwrap().raw_os_error()
}

#[test]
fn the_open_file_limit_is_a_sane_pair() {
    let (current, max) = get_max_open_file_limit().unwrap();
    assert!(current > 0, "a process always may open at least one descriptor");
    assert!(current <= max);
}

#[test]
fn setting_the_current_open_file_limit_changes_nothing() {
    let before = get_max_open_file_limit().unwrap();
    set_max_open_file_limit(before.0, before.1).unwrap();
    assert_eq!(get_max_open_file_limit().unwrap(), before);
}

#[test]
fn a_soft_open_file_limit_above_the_hard_limit_is_rejected() {
    let before = get_max_open_file_limit().unwrap();
    assert_eq!(os_error(&set_max_open_file_limit(2, 1).unwrap_err()), Some(libc::EINVAL));
    assert_eq!(get_max_open_file_limit().unwrap(), before, "a rejected call leaves the limit alone");
}

#[test]
fn the_memory_limit_is_the_address_space_pair() {
    let (current, max) = get_max_memory_limit().unwrap();
    assert!(current <= max);
}

#[test]
fn an_unknown_resource_is_reported_as_the_os_error() {
    assert_eq!(os_error(&getrlimit(9999).unwrap_err()), Some(libc::EINVAL));
    assert_eq!(os_error(&setrlimit(9999, 1, 1).unwrap_err()), Some(libc::EINVAL));
}

#[test]
fn the_thread_limit_is_the_number_in_the_kernel_file() {
    let want: i64 = std::fs::read_to_string("/proc/sys/kernel/threads-max").unwrap().trim().parse().unwrap();
    assert_eq!(get_max_threads().unwrap(), want);
}

#[test]
fn a_number_file_is_read_trimmed_and_errors_are_reported() {
    let directory = TempDir::new("number");
    assert_eq!(read_number(&directory.write("n", " 31415\n")).unwrap(), 31415);
    assert!(read_number(&directory.write("bad", "many")).is_err());
    assert!(read_number(&directory.join("absent")).is_err());
}
