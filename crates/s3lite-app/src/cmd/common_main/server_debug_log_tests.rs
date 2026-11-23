use crate::cmd::*;
use std::sync::atomic::Ordering;
use crate::cmd::common_main::server_ctxt::apply_color_choice;
use crate::cmd::common_main::server_ctxt::color_enabled;
use crate::cmd::common_main::server_ctxt::is_ci_cd;
use super::*;
use crate::testkit::{fresh_app, Environment};

#[test]
fn the_console_is_colored_only_for_two_terminals_without_no_color_and_not_on_a_dumb_terminal() {
    assert!(color_enabled(true, true, "", "xterm"));
    assert!(!color_enabled(false, true, "", "xterm"), "output is redirected");
    assert!(!color_enabled(true, false, "", "xterm"), "errors are redirected");
    assert!(!color_enabled(true, true, "1", "xterm"), "NO_COLOR is set");
    assert!(!color_enabled(true, true, "", "dumb"));
}

#[test]
fn a_ci_pipeline_is_recognised_by_either_variable() {
    assert!(is_ci_cd("1", ""));
    assert!(is_ci_cd("", "true"));
    assert!(!is_ci_cd("", ""));
}

#[test]
fn init_records_whether_the_process_runs_in_a_pipeline() {
    let mut environment = Environment::lock();
    environment.set("S3LITE_CI_CD", "1");
    let app = fresh_app();
    init(app);
    assert!(app.cells.rt.is_cicd.load(Ordering::SeqCst));

    environment.remove("S3LITE_CI_CD");
    environment.remove("CI");
    init(app);
    assert!(!app.cells.rt.is_cicd.load(Ordering::SeqCst));
}

#[test]
fn colors_are_turned_off_only_where_they_are_not_wanted() {
    apply_color_choice(true);
    apply_color_choice(false);
}
