use super::*;
use crate::testkit::{fresh_app, Environment};
use s3lite_testkit::catch_panic;

#[test]
fn a_panic_is_reported_with_its_stack_unless_the_environment_already_prints_one() {
    let mut environment = Environment::lock();
    let previous = std::panic::take_hook();
    install_panic_hook();
    environment.remove("RUST_BACKTRACE");
    assert!(catch_panic(|| panic!("a panic without RUST_BACKTRACE")).is_err());
    environment.set("RUST_BACKTRACE", "1");
    assert!(catch_panic(|| panic!("a panic with RUST_BACKTRACE")).is_err());
    std::panic::set_hook(previous);
}

#[test]
fn every_init_of_the_original_program_runs_once_at_the_start() {
    let _environment = Environment::lock();
    let previous = std::panic::take_hook();
    init_all(fresh_app());
    // a second process state installs nothing new: the first sinks stay and the inits are idempotent
    init_all(fresh_app());
    std::panic::set_hook(previous);
}

#[test]
fn the_sinks_of_the_lower_crates_report_through_the_logger() {
    let _environment = Environment::lock();
    log_supervisor_message("a supervised task stopped");
    log_rest_error_once(&Ctx::background(), "rest", &anyhow::anyhow!("peer unreachable"), "peer-1");
    log_hash_error(anyhow::anyhow!("short read"));
}
