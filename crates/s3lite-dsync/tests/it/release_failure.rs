//! A lock that misses its quorum and cannot give back what it was granted.
use crate::common::{dsync_of, lockers, token};
use s3lite_dsync::{lock, LockAttempt, LockRequest};

#[tokio::test(start_paused = true)]
async fn grants_that_cannot_be_released_keep_their_marker() {
    let lockers = lockers(4);
    for locker in &lockers[2..] {
        locker.fail("Lock");
    }
    for locker in &lockers[..2] {
        locker.fail("Unlock");
    }
    let dsync = dsync_of(&lockers);
    let mut locks = Vec::new();
    let names = vec!["r".to_string()];
    let attempt = LockAttempt { req: LockRequest { id: "u", source: "s", is_read_lock: false }, tolerance: 1, quorum: 3, names: &names };

    assert!(!lock(&token(), &dsync, &mut locks, &attempt).await, "two of four are no write quorum");

    assert_eq!(locks, ["u", "u", "", ""], "the grants that stayed behind are still marked");
    assert_eq!(lockers.iter().map(|locker| locker.holders("r")).sum::<usize>(), 2, "they expire on their lockers");
}
