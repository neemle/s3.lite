//! The step of the test harness that stops a test: it gives the value of a step that worked and stops with the reason of one that did not.
use super::must;

#[test]
fn a_step_that_worked_gives_its_value() {
    assert_eq!(must(Ok::<_, String>(7), "a step"), 7);
}

#[test]
#[should_panic(expected = "a step: it broke")]
fn a_step_that_failed_stops_the_test_with_its_reason() {
    must(Err::<(), _>("it broke"), "a step");
}
