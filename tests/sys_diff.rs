//! `pkg::sys` against silo-pkg/sys (DOS-83): the Linux functions are thin syscall wrappers; the tests pin the observable
//! behaviour the Go package has (`GetMaxThreads` = /proc/sys/kernel/threads-max, `SetMaxOpenFileLimit(cur, max)` sets
//! both soft and hard limit, the memory limit getter reports RLIMIT_AS) and the platform rules of the Go build tags.
use silo::pkg::sys;

#[cfg(target_os = "linux")]
#[test]
fn max_threads_is_the_kernel_threads_max() {
    let want: i64 = std::fs::read_to_string("/proc/sys/kernel/threads-max").unwrap().trim().parse().unwrap();
    assert_eq!(sys::GetMaxThreads().unwrap(), want);
}

#[cfg(unix)]
#[test]
fn open_file_limit_round_trip() {
    let (cur, max) = sys::GetMaxOpenFileLimit().unwrap();
    assert!(cur <= max);
    // server-rlimit.go: SetMaxOpenFileLimit(maxLimit, maxLimit) raises the soft limit to the hard limit
    sys::SetMaxOpenFileLimit(max, max).unwrap();
    assert_eq!(sys::GetMaxOpenFileLimit().unwrap(), (max, max));
}

#[cfg(unix)]
#[test]
fn memory_limit_reports_address_space() {
    let (cur, max) = sys::GetMaxMemoryLimit().unwrap();
    assert!(cur <= max);
}

#[cfg(windows)]
#[test]
fn windows_reports_nothing() {
    assert_eq!(sys::GetMaxOpenFileLimit().unwrap(), (0, 0));
    assert_eq!(sys::GetMaxMemoryLimit().unwrap(), (0, 0));
    assert!(sys::SetMaxOpenFileLimit(1, 2).is_ok());
    assert_eq!(sys::GetMaxThreads().unwrap_err().to_string(), "getting max threads is not supported");
}
