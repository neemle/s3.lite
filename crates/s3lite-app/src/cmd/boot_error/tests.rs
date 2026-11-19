use super::*;
use anyhow::anyhow;
use crate::testkit::{Environment, RecordedExits};

#[test]
fn a_fatal_error_names_what_was_being_set_up_and_why_it_failed() {
    let error = BootError::fatal("Unable to start", anyhow!("disk gone"));
    assert_eq!(error.to_string(), "Unable to start: disk gone");
    assert!(matches!(error, BootError::Fatal { .. }));
    assert_eq!(BootError::Usage("help text".to_string()).to_string(), "help text");
}

#[test]
fn reporting_a_fatal_error_ends_the_process_through_the_exit_function_of_the_logger() {
    let environment = Environment::lock();
    let exits = RecordedExits::install(&environment);
    BootError::fatal("Unable to start", anyhow!("disk gone")).report();
    assert_eq!(exits.codes(), vec![1]);
}

#[test]
fn reporting_a_usage_error_prints_the_help_and_does_not_log_a_fatal_error() {
    let environment = Environment::lock();
    let exits = RecordedExits::install(&environment);
    BootError::Usage("usage: s3lite server DIR\n".to_string()).report();
    assert!(exits.codes().is_empty());
}

#[test]
fn an_error_of_a_stage_becomes_the_fatal_error_of_the_boot_and_a_value_passes() {
    let value: std::result::Result<u32, std::io::Error> = Ok(7);
    assert_eq!(value.or_boot_error("unused").unwrap(), 7);
    let failed: std::result::Result<u32, std::io::Error> = Err(std::io::Error::other("no space left"));
    let error = failed.or_boot_error("Unable to write").unwrap_err();
    assert_eq!(error.to_string(), "Unable to write: no space left");
}
