//! Failure handling of the building blocks: locker errors, release helpers and the quorum predicates.
use crate::common::{MemLocker, Slot, dsync_of, dsync_slots, locker, lockers, mutex, settle, slots, token, within};
use s3lite_dsync::{
    DEFAULT_TIMEOUTS, Dsync, Granted, LockArgs, LockAttempt, LockOwner, LockRequest, NetLocker,
    ReleaseTarget, check_failed_unlocks, check_quorum_locked, is_locked, lock, release_all,
    send_release,
};
use std::sync::Arc;

fn uids(texts: &[&str]) -> Vec<String> {
    texts.iter().map(std::string::ToString::to_string).collect()
}

fn release_target(tolerance: isize, is_read_lock: bool) -> ReleaseTarget {
    ReleaseTarget { owner: "o".to_string(), is_read_lock, names: uids(&["r"]), tolerance }
}

fn args(uid: &str) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: uids(&["r"]), owner: "o".to_string(), ..Default::default() }
}

#[tokio::test(start_paused = true)]
async fn lockers_that_error_count_as_refusals() {
    let ls = lockers(3);
    ls[0].fail("Lock");
    ls[1].fail("RLock");
    let ds = dsync_of(&ls);
    let w = mutex(&ds, &["r"]);
    assert!(w.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await, "one erroring locker is tolerated");
    w.unlock_exclusive(token());
    settle().await;
    ls[1].fail("Lock");
    assert!(!w.get_lock(token(), None, LockOwner { id: "w", source: "s" }, within(300)).await, "two erroring lockers are not");
    let drw_mutex = mutex(&ds, &["r"]);
    assert!(drw_mutex.get_r_lock(token(), None, LockOwner { id: "r", source: "s" }, within(300)).await, "read path: one erroring locker is tolerated");
}

#[test]
fn quorum_predicate_counts_granted_uids() {
    assert!(check_quorum_locked(&uids(&["a", "", "c"]), 2));
    assert!(!check_quorum_locked(&uids(&["a", "", "c"]), 3));
    assert!(check_quorum_locked(&uids(&["", "", ""]), 0));
    assert!(!check_quorum_locked(&[], 1));
}

#[test]
fn failed_unlock_predicate_is_stricter_for_an_even_split() {
    // 3 lockers, tolerance 1: more than one leftover lock is a failure
    assert!(!check_failed_unlocks(&uids(&["a", "", ""]), 1));
    assert!(check_failed_unlocks(&uids(&["a", "b", ""]), 1));
    // 4 lockers, tolerance 2 (exactly half): two leftovers already fail
    assert!(!check_failed_unlocks(&uids(&["a", "", "", ""]), 2));
    assert!(check_failed_unlocks(&uids(&["a", "b", "", ""]), 2));
    assert!(!check_failed_unlocks(&uids(&["", "", "", ""]), 2));
}

#[tokio::test(start_paused = true)]
async fn release_all_clears_what_was_released_and_reports_sufficiency() {
    let ls = lockers(3);
    for locker in &ls {
        assert!(locker.lock_exclusive(token(), args("u")).await.unwrap());
    }
    let ds = dsync_of(&ls);
    let test_slots = slots(&ls);
    let mut locks = uids(&["u", "u", "u"]);
    ls[2].fail("Unlock");
    assert!(release_all(&token(), &ds, &mut locks, &test_slots, &release_target(1, false)).await, "one leftover is tolerated");
    assert_eq!(locks, uids(&["", "", "u"]), "only the failed locker keeps its marker");
    ls[1].fail("Unlock");
    let mut locks = uids(&["", "u", "u"]);
    assert!(!release_all(&token(), &ds, &mut locks, &test_slots, &release_target(1, false)).await, "two leftovers are not");
    assert_eq!(ls.iter().map(|locker| locker.holders("r")).sum::<usize>(), 1, "nothing more was released");
}

#[tokio::test(start_paused = true)]
async fn send_release_reports_each_failure_mode() {
    let mem_locker = MemLocker::new("n");
    let ds = dsync_slots(vec![], DEFAULT_TIMEOUTS);
    let some: Slot = Some(mem_locker.clone());
    let names = uids(&["r"]);
    assert!(!send_release(&token(), &ds, &None, "u", &release_target(0, false)).await, "missing locker");
    assert!(!send_release(&token(), &ds, &some, "", &release_target(0, false)).await, "nothing was granted");
    assert_eq!(mem_locker.calls("Unlock"), 0);
    mem_locker.fail("Unlock");
    mem_locker.fail("RUnlock");
    assert!(!send_release(&token(), &ds, &some, "u", &release_target(0, false)).await, "Unlock error");
    assert!(!send_release(&token(), &ds, &some, "u", &release_target(0, true)).await, "RUnlock error");
    mem_locker.heal("Unlock");
    mem_locker.heal("RUnlock");
    assert!(send_release(&token(), &ds, &some, "u", &release_target(0, false)).await, "an unknown uid is still a success");
    assert!(send_release(&token(), &ds, &some, "u", &release_target(0, true)).await);
    let last_args = mem_locker.last_args("RUnlock").unwrap();
    assert_eq!((last_args.uid.as_str(), last_args.owner.as_str(), last_args.resources.clone()), ("u", "o", names));
}

#[tokio::test(start_paused = true)]
async fn lock_resets_the_marker_array_and_fills_it_by_index() {
    let ls = lockers(3);
    ls[1].fail("Lock");
    let ds = dsync_of(&ls);
    let mut locks = uids(&["stale", "stale", "stale"]);
    let names = uids(&["r"]);
    let attempt = LockAttempt { req: LockRequest { id: "u", source: "s", is_read_lock: false }, tolerance: 1, quorum: 2, names: &names };
    let ok = lock(&token(), &ds, &mut locks, &attempt).await;
    assert!(ok);
    assert_eq!(locks, uids(&["u", "", "u"]), "index 1 failed, the others carry the uid");
}

#[test]
fn granted_is_locked_only_with_a_uid() {
    assert!(Granted { index: 0, lock_uid: "x".into() }.is_locked());
    assert!(!Granted::default().is_locked());
    assert!(is_locked("x"));
    assert!(!is_locked(""));
}

#[test]
fn dsync_hands_out_the_current_lockers_on_every_call() {
    let ls = lockers(2);
    let all: Arc<std::sync::Mutex<Vec<Slot>>> = Arc::new(std::sync::Mutex::new(slots(&ls)));
    let view = all.clone();
    let ds = Dsync { get_lockers: Arc::new(move || (view.lock().unwrap().clone(), "me".to_string())), timeouts: DEFAULT_TIMEOUTS };
    assert_eq!((ds.get_lockers)().0.len(), 2);
    all.lock().unwrap().pop();
    let (now, owner) = (ds.get_lockers)();
    assert_eq!((now.len(), owner.as_str()), (1, "me"));
    assert_eq!(now[0].as_ref().unwrap().string(), "node-0");
    assert!(now[0].as_ref().unwrap().is_online() && now[0].as_ref().unwrap().is_local());
    assert!(now[0].as_ref().unwrap().close().is_ok());
}
