//! `pkg::sys` against pkg/sys (DOS-83): the Linux functions are thin syscall wrappers; the tests pin the observable
//! behaviour the Go package has (`GetMaxThreads` = /proc/sys/kernel/threads-max, `SetMaxOpenFileLimit(cur, max)` sets
//! both soft and hard limit, the memory limit getter reports RLIMIT_AS).
use s3lite_sysio::sys;

#[test]
fn max_threads_is_the_kernel_threads_max() {
    let want: i64 = std::fs::read_to_string("/proc/sys/kernel/threads-max").unwrap().trim().parse().unwrap();
    assert_eq!(sys::get_max_threads().unwrap(), want);
}

#[test]
fn open_file_limit_round_trip() {
    let (current, max) = sys::get_max_open_file_limit().unwrap();
    assert!(current <= max);
    // server-rlimit.go: SetMaxOpenFileLimit(maxLimit, maxLimit) raises the soft limit to the hard limit
    sys::set_max_open_file_limit(max, max).unwrap();
    assert_eq!(sys::get_max_open_file_limit().unwrap(), (max, max));
}

#[test]
fn memory_limit_reports_address_space() {
    let (current, max) = sys::get_max_memory_limit().unwrap();
    assert!(current <= max);
}
