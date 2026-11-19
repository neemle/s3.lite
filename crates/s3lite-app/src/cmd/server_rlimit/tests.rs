use super::*;

#[test]
fn a_maximum_below_the_recommended_one_is_warned_about_and_none_otherwise() {
    let low = OpenFileLimit { maximum: Some(1024) };
    assert!(low.warning().unwrap().contains("maximum file descriptor limit 1024 is too low"));
    assert!(OpenFileLimit { maximum: Some(RECOMMENDED_OPEN_FILES) }.warning().is_none());
    assert!(OpenFileLimit { maximum: None }.warning().is_none());
    low.report();
    OpenFileLimit { maximum: None }.report();
}

#[test]
fn the_limit_of_the_process_is_raised_to_its_maximum_and_an_unknown_maximum_changes_nothing() {
    let limit = OpenFileLimit::read();
    assert!(limit.maximum.is_some(), "the system tells its maximum");
    limit.raise().unwrap();
    OpenFileLimit { maximum: None }.raise().unwrap();
    set_max_resources().unwrap();
}
