//! Asynchronous unlock: retried until a quorum of lockers released, abandoned after `Timeouts.UnlockCall`.
use crate::common::{advance, dsync_of, dsync_slots, locker, lockers, mutex, settle, slots, token, within};
use s3lite_dsync::{DEFAULT_TIMEOUTS, DRWMutex, LockOwner, NetLocker, Timeouts};
use std::sync::Arc;
use std::time::Duration;

fn short_unlock() -> Timeouts {
    Timeouts { unlock_call: Duration::from_secs(2), ..DEFAULT_TIMEOUTS }
}

async fn acquire(dm: &DRWMutex, read: bool) {
    let ok = if read {
        dm.get_r_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await
    } else {
        dm.get_lock(token(), None, LockOwner { id: "u", source: "s" }, within(300)).await
    };
    assert!(ok);
}

fn release(dm: &DRWMutex, read: bool) {
    if read {
        dm.r_unlock(token());
    } else {
        dm.unlock_exclusive(token());
    }
}

async fn unlock_is_retried_until_the_lockers_answer(read: bool) {
    let op = if read { "RUnlock" } else { "Unlock" };
    let ls = lockers(3);
    let dm = mutex(&dsync_of(&ls), &["r"]);
    acquire(&dm, read).await;
    ls.iter().for_each(|locker| locker.fail(op));
    release(&dm, read);
    advance(3).await;
    assert!(ls.iter().all(|locker| locker.holders("r") == 1), "nothing could be released yet");
    let attempts = ls[0].calls(op);
    assert!(attempts >= 2, "the release is retried, saw {attempts}");
    ls.iter().for_each(|locker| locker.heal(op));
    advance(3).await;
    assert!(ls.iter().all(|locker| locker.holders("r") == 0), "released as soon as the lockers answer");
}

async fn unlock_is_abandoned_after_the_unlock_timeout(read: bool) {
    let op = if read { "RUnlock" } else { "Unlock" };
    let ls = lockers(3);
    let dm = mutex(&dsync_slots(slots(&ls), short_unlock()), &["r"]);
    acquire(&dm, read).await;
    ls.iter().for_each(|locker| locker.fail(op));
    release(&dm, read);
    advance(10).await;
    let seen = ls[0].calls(op);
    assert!((2..60).contains(&seen), "retried a bounded number of times, saw {seen}");
    advance(60).await;
    assert_eq!(ls[0].calls(op), seen, "no attempts after UnlockCall elapsed");
    assert!(ls.iter().all(|locker| locker.holders("r") == 1), "the stale entries are left to expire");
}

#[tokio::test(start_paused = true)]
async fn write_unlock_is_retried() {
    unlock_is_retried_until_the_lockers_answer(false).await;
}

#[tokio::test(start_paused = true)]
async fn read_unlock_is_retried() {
    unlock_is_retried_until_the_lockers_answer(true).await;
}

#[tokio::test(start_paused = true)]
async fn write_unlock_gives_up_after_the_unlock_timeout() {
    unlock_is_abandoned_after_the_unlock_timeout(false).await;
}

#[tokio::test(start_paused = true)]
async fn read_unlock_gives_up_after_the_unlock_timeout() {
    unlock_is_abandoned_after_the_unlock_timeout(true).await;
}

#[tokio::test(start_paused = true)]
async fn unlock_with_a_minority_of_failures_is_complete_at_once() {
    let ls = lockers(3);
    let dm = mutex(&dsync_of(&ls), &["r"]);
    acquire(&dm, false).await;
    ls[2].fail("Unlock");
    dm.unlock_exclusive(token());
    advance(3).await;
    assert_eq!(ls[0].holders("r") + ls[1].holders("r"), 0);
    assert_eq!(ls[0].calls("Unlock"), 1, "one failure is within the tolerance: no retry");
    assert_eq!(ls[2].calls("Unlock"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_mutex_can_be_locked_again_after_unlock() {
    let ls = lockers(3);
    let dm = Arc::new(mutex(&dsync_of(&ls), &["r"]));
    for round in 0..3 {
        acquire(&dm, false).await;
        assert_eq!(ls[0].holders("r"), 1, "round {round}");
        dm.unlock_exclusive(token());
        settle().await;
        assert_eq!(ls[0].holders("r"), 0, "round {round}");
    }
}
