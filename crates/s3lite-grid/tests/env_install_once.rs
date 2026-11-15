//! `set_env` installs at most one environment per process (own test binary: the environment is process-wide).
use s3lite_grid::internal::grid::*;
use std::time::Duration;

#[test]
fn a_second_set_env_is_refused_and_keeps_the_first_environment() {
    struct Short;
    impl GridEnv for Short {
        fn single_request_timeout(&self) -> Duration {
            Duration::from_millis(250)
        }
    }
    static SHORT: Short = Short;
    struct Other;
    impl GridEnv for Other {}
    static OTHER: Other = Other;
    assert!(set_env(&SHORT));
    assert!(!set_env(&OTHER), "the first environment wins");
    assert_eq!(env().single_request_timeout(), Duration::from_millis(250));
}
