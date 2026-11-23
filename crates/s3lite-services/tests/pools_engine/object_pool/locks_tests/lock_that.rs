use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer};
use s3lite_ctx::{Ctx, CtxError};
use crate::object_pool::locks_tests::step::Step;
use crate::object_pool::locks_tests::script::Script;
use crate::object_pool::locks_tests::scripted_lock::ScriptedLock;
use crate::object_pool::locks_tests::acquired::Acquired;

pub(super) fn request(script: &Arc<Script>, name: &'static str, write: bool, atomic: bool) -> NsLockRequest<'static> {
    let script = script.clone();
    NsLockRequest { new_lock: Box::new(move || Arc::new(ScriptedLock { name, script: script.clone() }) as Arc<dyn RWLocker>), write, atomic }
}

pub(super) fn all_in_millis(millis: u64) -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_millis(millis), Duration::from_millis(millis))
}

fn refused(result: Acquired) -> Error {
    match result {
        Ok(_) => panic!("the locks were granted"),
        Err(error) => error,
    }
}

pub(super) fn timed_out(error: &Error) -> bool {
    s3lite_errkit::find::<_, OperationTimedOut>(error).is_some()
}

fn lines(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

#[tokio::test]
async fn no_locks_are_granted_at_once_with_the_context_of_the_request_and_nothing_to_release() {
    let ctx = Ctx::background();
    let (lock_context, unlock) = get_ns_locks(&ctx, Vec::new(), &all_in_millis(1000)).await.expect("granted");

    assert!(lock_context.context().err().is_none());
    unlock();
    ctx.cancel();
    assert_eq!(lock_context.context().err(), Some(CtxError::Canceled), "the context of the request is the context of the locks");
}

#[tokio::test]
async fn locks_are_taken_in_their_order_and_released_in_the_opposite_order() {
    let script = Script::new(&[]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", false, true), request(&script, "c", true, true)];

    let (_, unlock) = get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await.expect("granted");
    assert_eq!(script.log(), lines(&["lock a", "rlock b", "lock c"]));

    unlock();
    assert_eq!(script.log()[3..], lines(&["unlock c", "runlock b", "unlock a"])[..]);
}

#[tokio::test]
async fn a_lock_that_times_out_while_others_are_held_is_waited_for_alone_and_then_everything_is_taken_again() {
    let script = Script::new(&[("b", vec![Step::TimedOut])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];

    let (_, unlock) = get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await.expect("granted");

    assert_eq!(script.log(), lines(&["lock a", "lock b", "unlock a", "lock b", "unlock b", "lock a", "lock b"]), "a is released while b is waited for alone");
    unlock();
    assert_eq!(script.log()[7..], lines(&["unlock b", "unlock a"])[..]);
}

#[tokio::test]
async fn a_read_lock_that_was_waited_for_alone_is_released_as_a_read_lock() {
    let script = Script::new(&[("b", vec![Step::TimedOut])]);
    let locks = vec![request(&script, "a", false, true), request(&script, "b", false, true)];

    let (_, unlock) = get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await.expect("granted");

    assert_eq!(script.log(), lines(&["rlock a", "rlock b", "runlock a", "rlock b", "runlock b", "rlock a", "rlock b"]));
    unlock();
}

#[tokio::test]
async fn a_lock_that_stays_blocked_ends_the_acquisition_with_a_timeout_and_holds_nothing() {
    let script = Script::new(&[("b", vec![Step::TimedOut, Step::TimedOut])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await);

    assert!(timed_out(&error), "{error:#}");
    assert_eq!(script.log(), lines(&["lock a", "lock b", "unlock a", "lock b"]));
}

#[tokio::test]
async fn a_request_that_is_canceled_while_it_waits_for_a_blocked_lock_fails_as_canceled() {
    let script = Script::new(&[("b", vec![Step::TimedOut, Step::UntilCanceled])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];
    let ctx = Ctx::background();
    let canceller = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        canceller.cancel();
    });

    let error = refused(get_ns_locks(&ctx, locks, &all_in_millis(30_000)).await);

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(!timed_out(&error));
}

#[tokio::test]
async fn a_first_lock_that_takes_all_the_time_leaves_none_for_the_next_one() {
    let script = Script::new(&[("a", vec![Step::GrantAfter(200)])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(100)).await);

    assert!(timed_out(&error), "{error:#}");
    assert_eq!(script.log(), lines(&["lock a", "unlock a"]), "the second lock is not asked and the first one is released");
}

#[tokio::test]
async fn a_blocked_lock_that_outlasts_the_deadline_is_not_waited_for_alone() {
    let script = Script::new(&[("b", vec![Step::TimedOutAfter(200)])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(100)).await);

    assert!(timed_out(&error), "{error:#}");
    assert_eq!(script.log(), lines(&["lock a", "lock b", "unlock a"]), "no second wait for b");
}

#[tokio::test]
async fn an_error_that_is_neither_a_timeout_nor_a_cancel_is_returned_without_another_attempt() {
    let script = Script::new(&[("a", vec![Step::Refuse])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await);

    assert!(error.to_string().contains("the lock service is down"), "{error:#}");
    assert_eq!(script.log(), lines(&["lock a"]));
}

#[tokio::test]
async fn a_request_whose_deadline_passes_while_it_waits_for_a_blocked_lock_fails_with_a_timeout_not_as_canceled() {
    let script = Script::new(&[("b", vec![Step::TimedOut, Step::UntilCanceled])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];
    let ctx = Ctx::background().with_timeout(Duration::from_millis(200));

    let error = refused(get_ns_locks(&ctx, locks, &all_in_millis(30_000)).await);

    assert!(timed_out(&error), "{error:#}");
    assert!(!s3lite_ctx::is_canceled(&error), "a deadline is a timeout, not a cancel");
}

#[tokio::test]
async fn an_error_of_the_lock_that_is_waited_for_alone_ends_the_acquisition_with_that_error() {
    let script = Script::new(&[("b", vec![Step::TimedOut, Step::Refuse])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, true)];

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await);

    assert!(error.to_string().contains("the lock service is down"), "{error:#}");
    assert_eq!(script.log(), lines(&["lock a", "lock b", "unlock a", "lock b"]));
}

#[tokio::test]
async fn a_lock_without_the_guarantee_that_times_out_after_a_held_one_is_not_waited_for_alone() {
    let script = Script::new(&[("b", vec![Step::UntilCanceled])]);
    let locks = vec![request(&script, "a", true, true), request(&script, "b", true, false)];

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(300)).await);

    assert!(timed_out(&error), "{error:#}");
    assert_eq!(script.log(), lines(&["lock a", "lock b", "unlock a"]), "a lock that may hold some of its names is retried, not waited for alone");
}

#[tokio::test]
async fn a_lock_that_is_lost_before_it_is_granted_is_tried_again_while_the_request_lives() {
    let script = Script::new(&[("a", vec![Step::Lost])]);
    let locks = vec![request(&script, "a", true, true)];

    let (_, unlock) = get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await.expect("granted at the second try");

    assert_eq!(script.log(), lines(&["lock a", "lock a"]));
    unlock();
}

#[tokio::test(start_paused = true)]
async fn a_request_that_is_canceled_between_two_attempts_fails_as_canceled() {
    let script = Script::new(&[("a", (0..100_000).map(|_| Step::TimedOut).collect())]);
    let locks = vec![request(&script, "a", true, true)];
    let ctx = Ctx::background();
    let canceller = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        canceller.cancel();
    });

    let error = refused(get_ns_locks(&ctx, locks, &all_in_millis(600_000)).await);

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    // the pause before a new attempt is at most 251 ms, so the lock was tried over and over in the three seconds
    assert!(script.log().len() >= 10, "the lock was tried again before the request was canceled: {} tries", script.log().len());
}

#[tokio::test]
async fn a_lock_without_the_all_or_nothing_guarantee_is_bounded_by_its_own_context_and_retried() {
    let script = Script::new(&[("a", vec![Step::UntilCanceled])]);
    let locks = vec![request(&script, "a", true, false)];
    let started = std::time::Instant::now();

    let error = refused(get_ns_locks(&Ctx::background(), locks, &all_in_millis(300)).await);

    assert!(timed_out(&error), "{error:#}");
    assert!(started.elapsed() >= Duration::from_millis(250), "the lock waited for its own bound: {:?}", started.elapsed());
    assert_eq!(script.log(), lines(&["lock a"]));
}

#[tokio::test]
async fn the_context_of_a_lock_without_the_guarantee_stays_alive_after_the_bound_of_its_wait_is_released() {
    let script = Script::new(&[]);
    let locks = vec![request(&script, "a", true, false)];

    let (lock_context, unlock) = get_ns_locks(&Ctx::background(), locks, &all_in_millis(5000)).await.expect("granted");

    assert!(lock_context.context().err().is_none(), "the context of the wait was canceled when the lock was taken, the context of the lock was not");
    unlock();
}

#[tokio::test]
async fn the_context_with_a_timeout_ends_at_the_deadline_or_when_it_is_canceled_and_never_ends_its_parent() {
    let parent = Ctx::background();

    let (bounded, cancel) = ctx_with_timeout(&parent, Duration::from_secs(60));
    assert!(bounded.err().is_none());
    cancel();
    assert_eq!(bounded.err(), Some(CtxError::Canceled));

    let (short, _cancel) = ctx_with_timeout(&parent, Duration::from_millis(20));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(short.err(), Some(CtxError::DeadlineExceeded));
    assert!(parent.err().is_none());
    assert_eq!(bounded.err().map(|error| error.to_string()), Some("context canceled".to_string()));
    assert!(parent.err().is_none());
}
