//! Panic behaviour of the target list (pinned, not endorsed): what a panicking target does to the caller, to the other
//! targets of the same send, and to the list afterwards.
use crate::common::{clean, ev, tid, FakeTarget};
use s3lite_bucket_rules::internal::event::NewTargetIDSet;
use s3lite_notify::internal::event::{EventTarget, NewTargetList};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn two_targets() -> (Arc<s3lite_notify::internal::event::TargetList>, Arc<FakeTarget>, Arc<FakeTarget>) {
    let l = NewTargetList(&s3lite_ctx::Ctx::from(CancellationToken::new()));
    let (good, bad) = (FakeTarget::new("good"), FakeTarget::new("bad"));
    l.Add(vec![good.clone() as Arc<dyn EventTarget>, bad.clone() as Arc<dyn EventTarget>]).unwrap();
    (l, good, bad)
}

#[test]
fn a_target_that_panics_in_a_sync_send_panics_the_caller_after_the_other_targets_ran() {
    let _e = clean();
    let (l, good, bad) = two_targets();
    bad.panic_on_save.store(true, Ordering::SeqCst);
    let r = s3lite_testkit::catch_panic(|| l.Send(ev("b", "k"), NewTargetIDSet(&[tid("good", "fake"), tid("bad", "fake")]), true));
    let msg = r.expect_err("the panic of a send thread reaches the caller of Send");
    assert!(msg.contains("exploded") || msg.contains("panicked"), "{msg}");
    assert_eq!(good.saved_keys(), ["k"], "the healthy target was served: the scope joins every send thread first");
}

#[test]
fn the_list_stays_usable_after_a_panicking_send() {
    let _e = clean();
    let (l, good, bad) = two_targets();
    bad.panic_on_save.store(true, Ordering::SeqCst);
    let _ = s3lite_testkit::catch_panic(|| l.Send(ev("b", "boom"), NewTargetIDSet(&[tid("bad", "fake")]), true));
    // The in-flight counters were released by the unwinding thread (deferred decrement), so the stats are not stuck.
    let s = l.Stats();
    assert_eq!(s.CurrentSendCalls, 0, "no send call is left counted as in flight");
    assert_eq!(s.TargetStats[&tid("bad", "fake")].CurrentSendCalls, 0);
    // And the list still serves the other targets.
    bad.panic_on_save.store(false, Ordering::SeqCst);
    l.Send(ev("b", "after"), NewTargetIDSet(&[tid("good", "fake"), tid("bad", "fake")]), true);
    assert_eq!(good.saved_keys(), ["after"]);
    assert_eq!(bad.saved_keys(), ["after"]);
}

#[test]
fn a_target_that_panics_in_close_panics_remove_but_keeps_the_list_lock_usable() {
    let _e = clean();
    struct Boom;
    impl EventTarget for Boom {
        fn ID(&self) -> s3lite_bucket_rules::internal::event::TargetID {
            tid("boom", "fake")
        }
        fn IsActive(&self) -> anyhow::Result<bool> {
            Ok(true)
        }
        fn Save(&self, _e: s3lite_bucket_rules::internal::event::Event) -> anyhow::Result<()> {
            Ok(())
        }
        fn SendFromStore(&self, _k: s3lite_logger::internal::store::Key) -> anyhow::Result<()> {
            Ok(())
        }
        fn Close(&self) -> anyhow::Result<()> {
            panic!("close exploded")
        }
        fn Store(&self) -> Option<&dyn s3lite_logger::internal::store::Store<s3lite_bucket_rules::internal::event::Event>> {
            None
        }
    }
    let l = NewTargetList(&s3lite_ctx::Ctx::from(CancellationToken::new()));
    l.Add(vec![Arc::new(Boom) as Arc<dyn EventTarget>]).unwrap();
    let r = s3lite_testkit::catch_panic(|| l.Remove(&NewTargetIDSet(&[tid("boom", "fake")])));
    assert!(r.is_err(), "Remove runs Close inside the list lock and does not catch its panic");
    // The list uses a lock without poisoning, so it keeps working; the target that panicked is still registered.
    assert!(l.Exists(&tid("boom", "fake")));
    assert_eq!(l.List().len(), 1);
}

#[test]
fn an_async_send_never_runs_a_target_on_the_callers_thread() {
    let _e = clean();
    let (l, _good, bad) = two_targets();
    bad.panic_on_save.store(true, Ordering::SeqCst);
    // Queued only: nothing runs until a worker picks it up, so even a panicking target cannot hurt the request path.
    let r = s3lite_testkit::catch_panic(|| l.Send(ev("b", "k"), NewTargetIDSet(&[tid("bad", "fake")]), false));
    assert!(r.is_ok());
    assert_eq!(l.Stats().CurrentQueuedCalls, 1);
}
