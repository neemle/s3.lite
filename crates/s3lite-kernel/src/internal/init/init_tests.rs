use super::{init, init_with};
use std::ffi::OsStr;

#[test]
fn startup_sets_the_timezone_to_utc() {
    let mut settings = Vec::new();
    init_with(|name, value| settings.push((name.to_owned(), value.to_owned())));
    assert_eq!(settings, [("TZ".to_owned(), std::ffi::OsString::from("UTC"))]);
}

#[test]
fn startup_sets_the_timezone_of_a_real_process_to_utc() {
    const CHILD: &str = "S3LITE_KERNEL_TEST_INIT_CHILD";
    const ZONE: &str = "Europe/Paris";
    const TEST: &str = "internal::init::init::tests::startup_sets_the_timezone_of_a_real_process_to_utc";

    if std::env::var_os(CHILD).is_some() {
        assert_eq!(std::env::var_os("TZ").as_deref(), Some(OsStr::new(ZONE)), "the child inherits a non-UTC zone");
        init();
        assert_eq!(std::env::var_os("TZ").as_deref(), Some(OsStr::new("UTC")), "init writes the process environment");
        return;
    }

    // The time zone of the test process itself is left alone: the write happens in a child.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .env("TZ", ZONE)
        .args(["--exact", TEST, "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}
