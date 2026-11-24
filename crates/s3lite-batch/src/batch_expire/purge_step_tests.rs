use super::*;

fn counts_after(error: &Error, progressed: bool) -> (&'static str, i64) {
    let mut counts = BatchCounts::default();
    let step = match PurgeStep::after_failure(error, progressed, &mut counts) {
        PurgeStep::Done => "done",
        PurgeStep::Progress => "progress",
        PurgeStep::Retry => "retry",
    };
    (step, counts.keys_refused)
}

#[test]
fn a_failed_purge_ends_continues_or_is_tried_again_by_what_it_left() {
    let changed = Error::new(DeleteAllError::DeleteAllChanged);
    let tiered = Error::new(DeleteAllError::DeleteAllTiered);
    let budget = Error::new(DeleteAllError::DeleteAllBudget);
    let locked = Error::new(crate::ObjectLocked::default());

    assert_eq!(counts_after(&changed, false), ("done", 0), "a key that changed since the walk is not expired");
    assert_eq!(counts_after(&tiered, false), ("done", 1), "a refused key is counted and not tried again");
    assert_eq!(counts_after(&locked, false), ("done", 1), "a key that object lock protects is counted and not tried again");
    assert_eq!(counts_after(&budget, true), ("progress", 0), "a purge that removed something continues without spending an attempt");
    assert_eq!(counts_after(&budget, false), ("retry", 0), "one that removed nothing is an attempt");
    assert_eq!(counts_after(&anyhow::anyhow!("a drive failed"), true), ("retry", 0));
}
