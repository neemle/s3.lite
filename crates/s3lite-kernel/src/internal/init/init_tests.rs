use super::init_with;

#[test]
fn startup_sets_the_timezone_to_utc() {
    let mut settings = Vec::new();
    init_with(|name, value| settings.push((name.to_owned(), value.to_owned())));
    assert_eq!(settings, [("TZ".to_owned(), std::ffi::OsString::from("UTC"))]);
}
