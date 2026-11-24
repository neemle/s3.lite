//! The names of the kinds of healing metrics, the wait for a quiet node, the heal tasks that find no background sequence and the
//! heal services that are installed on their first use.
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_heal::{AppState, HealSlots, healing_metric_string, heal_bucket, new_heal_state, perform_heal_object, wait_for_low_io};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

#[test]
fn a_healing_metric_is_named_and_a_number_of_no_metric_is_shown_as_it_is() {
    assert_eq!(healing_metric_string(0), "Bucket");
    assert_eq!(healing_metric_string(2), "CheckAbandonedParts");
    assert_eq!(healing_metric_string(9), "healingMetric(9)");
}

#[tokio::test(start_paused = true)]
async fn the_wait_for_a_quiet_node_ends_with_the_load_the_patience_or_at_once() {
    let wait = Duration::from_secs(1);
    wait_for_low_io(0, wait, &|| 100).await;
    wait_for_low_io(5, wait, &|| 1).await;
    let busy = AtomicI64::new(10);
    // the load drops after three looks: the wait ends with it, long before the patience
    wait_for_low_io(5, Duration::from_secs(60), &|| if busy.fetch_sub(3, Ordering::SeqCst) > 5 { 10 } else { 0 }).await;
    // a node that stays busy is waited for as long as the patience says, in ticks and a rest shorter than a tick
    let before = tokio::time::Instant::now();
    wait_for_low_io(5, Duration::from_millis(250), &|| 10).await;
    assert_eq!(before.elapsed(), Duration::from_millis(250));
    // no patience at all: no wait
    let before = tokio::time::Instant::now();
    wait_for_low_io(5, Duration::ZERO, &|| 10).await;
    assert_eq!(before.elapsed(), Duration::ZERO);
}

#[tokio::test]
async fn a_heal_task_without_a_background_sequence_has_nobody_to_ask_and_is_no_failure() {
    let state = new_heal_state(Ctx::background(), false);
    heal_bucket(&state, "bucket", admin_types::HEAL_NORMAL_SCAN).await.unwrap();
    perform_heal_object(&state, "bucket", "object", "", admin_types::HEAL_NORMAL_SCAN).await.unwrap();
}

#[tokio::test]
async fn the_heal_services_of_a_state_that_nobody_installed_are_installed_when_they_are_asked_for() {
    for ask in [
        (|heal: &s3lite_heal::HealState| drop(heal.all_heal_state())) as fn(&s3lite_heal::HealState),
        |heal| drop(heal.background_heal_state()),
        |heal| drop(heal.background_heal_routine()),
        |heal| drop(heal.mrf_state()),
    ] {
        let app = AppState::new();
        ask(&app.heal);
    }
}
