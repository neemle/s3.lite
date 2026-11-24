use super::sure;

#[test]
fn a_step_that_succeeded_gives_its_value() {
    assert_eq!(sure(Ok::<_, ()>(5)), 5);
}

#[test]
#[should_panic(expected = "a step that cannot fail failed")]
fn a_step_that_failed_is_a_defect_and_a_panic() {
    let _ = sure(Err::<(), _>("broken"));
}
