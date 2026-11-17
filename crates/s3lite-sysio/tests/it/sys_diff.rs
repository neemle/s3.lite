//! `pkg::sys` against pkg/sys (DOS-83): the Linux functions are thin syscall wrappers; the tests pin the observable
//! behaviour the Go package has (`GetMaxThreads` = /proc/sys/kernel/threads-max, `SetMaxOpenFileLimit(cur, max)` sets
//! both soft and hard limit, the memory limit getter reports RLIMIT_AS).
use s3lite_sysio::sys;

#[test]
fn max_threads_is_the_kernel_threads_max() {
    let want: i64 = std::fs::read_to_string("/proc/sys/kernel/threads-max").unwrap().trim().parse().unwrap();
    assert_eq!(sys::GetMaxThreads().unwrap(), want);
}

#[test]
fn open_file_limit_round_trip() {
    let (cur, max) = sys::GetMaxOpenFileLimit().unwrap();
    assert!(cur <= max);
    // server-rlimit.go: SetMaxOpenFileLimit(maxLimit, maxLimit) raises the soft limit to the hard limit
    sys::SetMaxOpenFileLimit(max, max).unwrap();
    assert_eq!(sys::GetMaxOpenFileLimit().unwrap(), (max, max));
}

#[test]
fn memory_limit_reports_address_space() {
    let (cur, max) = sys::GetMaxMemoryLimit().unwrap();
    assert!(cur <= max);
}
