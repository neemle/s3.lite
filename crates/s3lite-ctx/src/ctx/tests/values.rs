use crate::Ctx;

#[derive(Clone, Debug, PartialEq)]
struct Tenant(String);

#[derive(Clone, Debug, PartialEq)]
struct Attempt(u32);

#[test]
fn values_are_found_by_type() {
    let ctx = Ctx::background().with_value(Tenant("a".into())).with_value(Attempt(2));
    assert_eq!(ctx.value::<Tenant>(), Some(Tenant("a".into())));
    assert_eq!(ctx.value::<Attempt>(), Some(Attempt(2)));
    assert_eq!(ctx.value::<bool>(), None);
}

#[test]
fn one_type_is_found_missed_and_skipped_past_other_values() {
    let base = Ctx::background().with_value(Attempt(1));
    assert_eq!(base.value::<Attempt>(), Some(Attempt(1)));
    let above_other_values = base.with_value(Tenant("t".into())).with_value(true);
    assert_eq!(above_other_values.value::<Attempt>(), Some(Attempt(1)));
    assert_eq!(Ctx::background().value::<Attempt>(), None);
    assert_eq!(Ctx::background().with_value(Tenant("t".into())).value::<Attempt>(), None);
}

#[test]
fn nearest_value_wins() {
    let outer = Ctx::background().with_value(Attempt(1));
    let inner = outer.with_value(Attempt(2));
    assert_eq!(inner.value::<Attempt>(), Some(Attempt(2)));
    assert_eq!(outer.value::<Attempt>(), Some(Attempt(1)));
}

#[test]
fn values_survive_without_cancel_and_derivation() {
    let ctx = Ctx::background().with_value(Tenant("t".into()));
    let detached = ctx.without_cancel().child();
    ctx.cancel();
    assert!(!detached.is_cancelled());
    assert_eq!(detached.value::<Tenant>(), Some(Tenant("t".into())));
}

#[test]
fn cancelling_a_value_context_leaves_its_parent_alone() {
    let parent = Ctx::background();
    let valued = parent.with_value(Attempt(1));
    valued.cancel();
    assert!(!parent.is_cancelled());
    parent.cancel();
    assert!(parent.with_value(Attempt(3)).is_cancelled());
}
