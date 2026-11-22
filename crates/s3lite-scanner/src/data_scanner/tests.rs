//! Which kind of scan a cycle of the data scanner is.
use s3lite_service_core::cmd::HEAL_OBJECT_SELECT_PROB;
use crate::get_cycle_scan_mode;
use s3lite_admin_types as admin_types;
use s3lite_service_core::cmd::AppState;
use s3lite_time::Timestamp;
use s3lite_config::internal::config::heal::Config;

fn app_with_bitrot(setting: &str) -> AppState {
    let app = AppState::new();
    app.heal.heal_config.write().update(Config { bitrot: setting.to_string(), ..Default::default() });
    app
}

fn days_ago(days: i64) -> Timestamp {
    Timestamp(chrono::Utc::now() - chrono::Duration::days(days))
}

#[test]
fn a_cycle_is_a_normal_scan_when_bitrot_scanning_is_off_and_a_deep_one_when_it_is_continuous() {
    let long_ago = days_ago(3650);
    assert_eq!(get_cycle_scan_mode(&app_with_bitrot("off").heal, 9_999_999, 0, long_ago), admin_types::HEAL_NORMAL_SCAN);
    assert_eq!(get_cycle_scan_mode(&app_with_bitrot("on").heal, 0, 0, Timestamp::now()), admin_types::HEAL_DEEP_SCAN);
}

#[test]
fn a_cycle_is_deep_for_the_first_cycles_after_the_start_and_when_the_bitrot_cycle_has_run_out() {
    let app = app_with_bitrot("1m");
    let heal = &app.heal;
    let long_ago = days_ago(3650);
    let just_now = Timestamp::now();
    assert_eq!(get_cycle_scan_mode(heal, 10, 5, just_now), admin_types::HEAL_DEEP_SCAN, "the cycles right after the start");
    let past_the_selection = HEAL_OBJECT_SELECT_PROB as u64 + 10;
    assert_eq!(get_cycle_scan_mode(heal, past_the_selection, 5, just_now), admin_types::HEAL_NORMAL_SCAN, "the month has not run out");
    assert_eq!(get_cycle_scan_mode(heal, past_the_selection, 5, long_ago), admin_types::HEAL_DEEP_SCAN, "the month has run out");
}
