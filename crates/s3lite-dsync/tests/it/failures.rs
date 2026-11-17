//! Failure handling of the building blocks: locker errors, release helpers and the quorum predicates.
use crate::common::*;
use s3lite_dsync::*;
use std::sync::Arc;

fn uids(v: &[&str]) -> Vec<String> {
    v.iter().map(std::string::ToString::to_string).collect()
}

fn release_target(tolerance: isize, isReadLock: bool) -> ReleaseTarget {
    ReleaseTarget { owner: "o".to_string(), isReadLock, names: uids(&["r"]), tolerance }
}

fn args(uid: &str) -> LockArgs {
    LockArgs { UID: uid.to_string(), Resources: uids(&["r"]), Owner: "o".to_string(), ..Default::default() }
}

#[tokio::test(start_paused = true)]
async fn lockers_that_error_count_as_refusals() {
    let ls = lockers(3);
    ls[0].fail("Lock");
    ls[1].fail("RLock");
    let ds = dsync_of(&ls);
    let w = mutex(&ds, &["r"]);
    assert!(w.GetLock(token(), None, "w", "s", within(300)).await, "one erroring locker is tolerated");
    w.Unlock(token());
    settle().await;
    ls[1].fail("Lock");
    assert!(!w.GetLock(token(), None, "w", "s", within(300)).await, "two erroring lockers are not");
    let r = mutex(&ds, &["r"]);
    assert!(r.GetRLock(token(), None, "r", "s", within(300)).await, "read path: one erroring locker is tolerated");
}

#[test]
fn quorum_predicate_counts_granted_uids() {
    assert!(checkQuorumLocked(&uids(&["a", "", "c"]), 2));
    assert!(!checkQuorumLocked(&uids(&["a", "", "c"]), 3));
    assert!(checkQuorumLocked(&uids(&["", "", ""]), 0));
    assert!(!checkQuorumLocked(&[], 1));
}

#[test]
fn failed_unlock_predicate_is_stricter_for_an_even_split() {
    // 3 lockers, tolerance 1: more than one leftover lock is a failure
    assert!(!checkFailedUnlocks(&uids(&["a", "", ""]), 1));
    assert!(checkFailedUnlocks(&uids(&["a", "b", ""]), 1));
    // 4 lockers, tolerance 2 (exactly half): two leftovers already fail
    assert!(!checkFailedUnlocks(&uids(&["a", "", "", ""]), 2));
    assert!(checkFailedUnlocks(&uids(&["a", "b", "", ""]), 2));
    assert!(!checkFailedUnlocks(&uids(&["", "", "", ""]), 2));
}

#[tokio::test(start_paused = true)]
async fn release_all_clears_what_was_released_and_reports_sufficiency() {
    let ls = lockers(3);
    for l in &ls {
        assert!(l.Lock(token(), args("u")).await.unwrap());
    }
    let ds = dsync_of(&ls);
    let s = slots(&ls);
    let mut locks = uids(&["u", "u", "u"]);
    ls[2].fail("Unlock");
    assert!(releaseAll(&token(), &ds, &mut locks, &s, &release_target(1, false)).await, "one leftover is tolerated");
    assert_eq!(locks, uids(&["", "", "u"]), "only the failed locker keeps its marker");
    ls[1].fail("Unlock");
    let mut locks = uids(&["", "u", "u"]);
    assert!(!releaseAll(&token(), &ds, &mut locks, &s, &release_target(1, false)).await, "two leftovers are not");
    assert_eq!(ls.iter().map(|l| l.holders("r")).sum::<usize>(), 1, "nothing more was released");
}

#[tokio::test(start_paused = true)]
async fn send_release_reports_each_failure_mode() {
    let l = MemLocker::new("n");
    let ds = dsync_slots(vec![], DefaultTimeouts);
    let some: Slot = Some(l.clone());
    let names = uids(&["r"]);
    assert!(!sendRelease(&token(), &ds, &None, "u", &release_target(0, false)).await, "missing locker");
    assert!(!sendRelease(&token(), &ds, &some, "", &release_target(0, false)).await, "nothing was granted");
    assert_eq!(l.calls("Unlock"), 0);
    l.fail("Unlock");
    l.fail("RUnlock");
    assert!(!sendRelease(&token(), &ds, &some, "u", &release_target(0, false)).await, "Unlock error");
    assert!(!sendRelease(&token(), &ds, &some, "u", &release_target(0, true)).await, "RUnlock error");
    l.heal("Unlock");
    l.heal("RUnlock");
    assert!(sendRelease(&token(), &ds, &some, "u", &release_target(0, false)).await, "an unknown uid is still a success");
    assert!(sendRelease(&token(), &ds, &some, "u", &release_target(0, true)).await);
    let a = l.last_args("RUnlock").unwrap();
    assert_eq!((a.UID.as_str(), a.Owner.as_str(), a.Resources.clone()), ("u", "o", names));
}

#[tokio::test(start_paused = true)]
async fn lock_resets_the_marker_array_and_fills_it_by_index() {
    let ls = lockers(3);
    ls[1].fail("Lock");
    let ds = dsync_of(&ls);
    let mut locks = uids(&["stale", "stale", "stale"]);
    let names = uids(&["r"]);
    let attempt = LockAttempt { req: LockRequest { id: "u", source: "s", isReadLock: false }, tolerance: 1, quorum: 2, names: &names };
    let ok = lock(&token(), &ds, &mut locks, &attempt).await;
    assert!(ok);
    assert_eq!(locks, uids(&["u", "", "u"]), "index 1 failed, the others carry the uid");
}

#[test]
fn granted_is_locked_only_with_a_uid() {
    assert!(Granted { index: 0, lockUID: "x".into() }.isLocked());
    assert!(!Granted::default().isLocked());
    assert!(isLocked("x"));
    assert!(!isLocked(""));
}

#[test]
fn dsync_hands_out_the_current_lockers_on_every_call() {
    let ls = lockers(2);
    let all: Arc<std::sync::Mutex<Vec<Slot>>> = Arc::new(std::sync::Mutex::new(slots(&ls)));
    let view = all.clone();
    let ds = Dsync { GetLockers: Arc::new(move || (view.lock().unwrap().clone(), "me".to_string())), Timeouts: DefaultTimeouts };
    assert_eq!((ds.GetLockers)().0.len(), 2);
    all.lock().unwrap().pop();
    let (now, owner) = (ds.GetLockers)();
    assert_eq!((now.len(), owner.as_str()), (1, "me"));
    assert_eq!(now[0].as_ref().unwrap().String(), "node-0");
    assert!(now[0].as_ref().unwrap().IsOnline() && now[0].as_ref().unwrap().IsLocal());
    assert!(now[0].as_ref().unwrap().Close().is_ok());
}
