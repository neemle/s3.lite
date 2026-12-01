use super::init_with;

#[test]
fn startup_sets_the_timezone_to_utc() {
    let mut settings = Vec::new();
    init_with(|name, value| settings.push((name.to_owned(), value.to_owned())));
    assert_eq!(settings, [("TZ".to_owned(), std::ffi::OsString::from("UTC"))]);
}

#[test]
fn the_startup_init_writes_the_time_zone_into_the_process_itself() {
    let previous = std::env::var_os("TZ");

    super::init();

    assert_eq!(std::env::var_os("TZ").as_deref(), Some(std::ffi::OsStr::new("UTC")), "s3.lite runs under UTC");

    match previous {
        Some(value) => unsafe { std::env::set_var("TZ", value) },
        None => unsafe { std::env::remove_var("TZ") },
    }
}
