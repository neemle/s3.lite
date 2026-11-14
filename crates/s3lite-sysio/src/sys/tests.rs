use super::*;

fn err_text(r: Result<impl std::fmt::Debug>) -> String {
    r.unwrap_err().to_string()
}

#[test]
fn open_file_limit_is_a_sane_pair() {
    let (cur, max) = GetMaxOpenFileLimit().unwrap();
    assert!(cur > 0, "a process always may open at least one descriptor");
    assert!(cur <= max);
}

#[test]
fn setting_the_current_open_file_limit_changes_nothing() {
    let before = GetMaxOpenFileLimit().unwrap();
    SetMaxOpenFileLimit(before.0, before.1).unwrap();
    assert_eq!(GetMaxOpenFileLimit().unwrap(), before);
}

#[test]
fn soft_open_file_limit_above_the_hard_limit_is_rejected() {
    let before = GetMaxOpenFileLimit().unwrap();
    let e = SetMaxOpenFileLimit(2, 1).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
    assert_eq!(GetMaxOpenFileLimit().unwrap(), before, "a rejected call leaves the limit alone");
}

#[test]
fn memory_limit_round_trips_without_change() {
    let before = GetMaxMemoryLimit().unwrap();
    assert!(before.0 <= before.1);
    SetMaxMemoryLimit(before.0, before.1).unwrap();
    assert_eq!(GetMaxMemoryLimit().unwrap(), before);
}

#[test]
fn memory_limit_soft_above_hard_is_rejected() {
    let before = GetMaxMemoryLimit().unwrap();
    let e = SetMaxMemoryLimit(2, 1).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
    assert_eq!(GetMaxMemoryLimit().unwrap(), before);
}

#[test]
fn getrlimit_reports_the_os_error_for_an_unknown_resource() {
    let e = getrlimit(9999).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
}

#[test]
fn setrlimit_reports_the_os_error_for_an_unknown_resource() {
    let e = setrlimit(9999, 1, 1).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
}

#[cfg(target_os = "linux")]
#[test]
fn max_threads_matches_the_kernel_file() {
    let want: i64 = std::fs::read_to_string("/proc/sys/kernel/threads-max").unwrap().trim().parse().unwrap();
    assert_eq!(GetMaxThreads().unwrap(), want);
    assert!(want > 0);
}

#[cfg(target_os = "linux")]
#[test]
fn atoi_accepts_signed_decimals_and_surrounding_whitespace() {
    assert_eq!(parseAtoi("123456\n").unwrap(), 123_456);
    assert_eq!(parseAtoi("+7").unwrap(), 7);
    assert_eq!(parseAtoi("-7").unwrap(), -7);
    assert_eq!(parseAtoi("  0  ").unwrap(), 0);
    assert_eq!(parseAtoi("9223372036854775807").unwrap(), i64::MAX);
}

#[cfg(target_os = "linux")]
#[test]
fn atoi_reports_go_style_errors() {
    assert_eq!(err_text(parseAtoi("12abc")), r#"strconv.Atoi: parsing "12abc": invalid syntax"#);
    assert_eq!(err_text(parseAtoi("")), r#"strconv.Atoi: parsing "": invalid syntax"#);
    assert_eq!(err_text(parseAtoi("-")), r#"strconv.Atoi: parsing "-": invalid syntax"#);
    assert_eq!(err_text(parseAtoi("--5")), r#"strconv.Atoi: parsing "--5": invalid syntax"#);
    assert_eq!(
        err_text(parseAtoi("9223372036854775808")),
        r#"strconv.Atoi: parsing "9223372036854775808": value out of range"#
    );
    assert_eq!(
        err_text(parseAtoi("-9223372036854775809")),
        r#"strconv.Atoi: parsing "-9223372036854775809": value out of range"#
    );
}
