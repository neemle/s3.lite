use super::*;

fn err_text(result: Result<impl std::fmt::Debug>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn open_file_limit_is_a_sane_pair() {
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
fn soft_open_file_limit_above_the_hard_limit_is_rejected() {
    let before = get_max_open_file_limit().unwrap();
    let error = set_max_open_file_limit(2, 1).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
    assert_eq!(get_max_open_file_limit().unwrap(), before, "a rejected call leaves the limit alone");
}

#[test]
fn memory_limit_round_trips_without_change() {
    let before = get_max_memory_limit().unwrap();
    assert!(before.0 <= before.1);
    set_max_memory_limit(before.0, before.1).unwrap();
    assert_eq!(get_max_memory_limit().unwrap(), before);
}

#[test]
fn memory_limit_soft_above_hard_is_rejected() {
    let before = get_max_memory_limit().unwrap();
    let error = set_max_memory_limit(2, 1).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
    assert_eq!(get_max_memory_limit().unwrap(), before);
}

#[test]
fn getrlimit_reports_the_os_error_for_an_unknown_resource() {
    let error = getrlimit(9999).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
}

#[test]
fn setrlimit_reports_the_os_error_for_an_unknown_resource() {
    let error = setrlimit(9999, 1, 1).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().raw_os_error(), Some(libc::EINVAL));
}

#[test]
fn max_threads_matches_the_kernel_file() {
    let want: i64 = std::fs::read_to_string("/proc/sys/kernel/threads-max").unwrap().trim().parse().unwrap();
    assert_eq!(get_max_threads().unwrap(), want);
    assert!(want > 0);
}

#[test]
fn atoi_accepts_signed_decimals_and_surrounding_whitespace() {
    assert_eq!(parse_atoi("123456\n").unwrap(), 123_456);
    assert_eq!(parse_atoi("+7").unwrap(), 7);
    assert_eq!(parse_atoi("-7").unwrap(), -7);
    assert_eq!(parse_atoi("  0  ").unwrap(), 0);
    assert_eq!(parse_atoi("9223372036854775807").unwrap(), i64::MAX);
}

#[test]
fn atoi_reports_go_style_errors() {
    assert_eq!(err_text(parse_atoi("12abc")), r#"strconv.Atoi: parsing "12abc": invalid syntax"#);
    assert_eq!(err_text(parse_atoi("")), r#"strconv.Atoi: parsing "": invalid syntax"#);
    assert_eq!(err_text(parse_atoi("-")), r#"strconv.Atoi: parsing "-": invalid syntax"#);
    assert_eq!(err_text(parse_atoi("--5")), r#"strconv.Atoi: parsing "--5": invalid syntax"#);
    assert_eq!(
        err_text(parse_atoi("9223372036854775808")),
        r#"strconv.Atoi: parsing "9223372036854775808": value out of range"#
    );
    assert_eq!(
        err_text(parse_atoi("-9223372036854775809")),
        r#"strconv.Atoi: parsing "-9223372036854775809": value out of range"#
    );
}
