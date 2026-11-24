use super::keepalive_after;
use std::time::Duration;

#[test]
fn a_completion_may_take_two_seconds_unless_the_setting_names_another_time() {
    assert_eq!(keepalive_after(None), Duration::from_secs(2));
    assert_eq!(keepalive_after(Some("150")), Duration::from_millis(150));
    assert_eq!(keepalive_after(Some("soon")), Duration::from_secs(2), "a setting that is not a number is no setting");
}
