use s3lite_kernel::domain::kernel::dynamic_sleeper::new_dynamic_sleeper;
use std::time::Duration;

#[test]
fn an_update_changes_the_cap_alone_and_ignores_the_same_values() {
    let sleeper = new_dynamic_sleeper(2.0, Duration::from_secs(1), false);
    sleeper.update(2.0, Duration::from_secs(1));
    assert_eq!(sleeper.mu.read().max_sleep, Duration::from_secs(1), "the same factor and cap change nothing");
    sleeper.update(2.0, Duration::from_secs(5));
    assert_eq!(sleeper.mu.read().max_sleep, Duration::from_secs(5), "the same factor with another cap is an update");
    sleeper.update(3.0, Duration::from_secs(5));
    assert_eq!(sleeper.mu.read().factor, 3.0);
}
