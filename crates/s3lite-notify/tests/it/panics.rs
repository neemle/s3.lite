//! Panic behaviour of the target list (pinned, not endorsed): what a panicking target does to the caller, to the other
//! targets of the same send, and to the list afterwards.
use crate::common::{clean, ev, tid, FakeTarget};
use s3lite_bucket_rules::internal::event::new_target_id_set;
use s3lite_notify::internal::event::{EventTarget, new_target_list};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn two_targets() -> (Arc<s3lite_notify::internal::event::TargetList>, Arc<FakeTarget>, Arc<FakeTarget>) {
    let l = new_target_list(&s3lite_ctx::Ctx::from(CancellationToken::new()));
    let (good, bad) = (FakeTarget::new("good"), FakeTarget::new("bad"));
    l.add_entry(vec![good.clone() as Arc<dyn EventTarget>, bad.clone() as Arc<dyn EventTarget>]).unwrap();
    (l, good, bad)
}

#[test]
fn a_target_that_panics_in_a_sync_send_panics_the_caller_after_the_other_targets_ran() {
    let _e = clean();
    let (l, good, bad) = two_targets();
    bad.panic_on_save.store(true, Ordering::SeqCst);
    let r = s3lite_testkit::catch_panic(|| l.deliver_entry(ev("b", "k"), new_target_id_set(&[tid("good", "fake"), tid("bad", "fake")]), true));
    let message = r.expect_err("the panic of a send thread reaches the caller of Send");
    assert!(message.contains("exploded") || message.contains("panicked"), "{message}");
    assert_eq!(good.saved_keys(), ["k"], "the healthy target was served: the scope joins every send thread first");
}

#[test]
fn the_list_stays_usable_after_a_panicking_send() {
    let _e = clean();
    let (l, good, bad) = two_targets();
    bad.panic_on_save.store(true, Ordering::SeqCst);
    let _ = s3lite_testkit::catch_panic(|| l.deliver_entry(ev("b", "boom"), new_target_id_set(&[tid("bad", "fake")]), true));
    // The in-flight counters were released by the unwinding thread (deferred decrement), so the stats are not stuck.
    let s = l.stats();
    assert_eq!(s.current_send_calls, 0, "no send call is left counted as in flight");
    assert_eq!(s.target_stats[&tid("bad", "fake")].current_send_calls, 0);
    // And the list still serves the other targets.
    bad.panic_on_save.store(false, Ordering::SeqCst);
    l.deliver_entry(ev("b", "after"), new_target_id_set(&[tid("good", "fake"), tid("bad", "fake")]), true);
    assert_eq!(good.saved_keys(), ["after"]);
    assert_eq!(bad.saved_keys(), ["after"]);
}

#[test]
fn a_target_that_panics_in_close_panics_remove_but_keeps_the_list_lock_usable() {
    let _e = clean();
    struct Boom;
    impl EventTarget for Boom {
        fn id(&self) -> s3lite_bucket_rules::internal::event::TargetID {
            tid("boom", "fake")
        }
        fn is_active(&self) -> anyhow::Result<bool> {
            Ok(true)
        }
        fn save(&self, _e: s3lite_bucket_rules::internal::event::Event) -> anyhow::Result<()> {
            Ok(())
        }
        fn send_from_store(&self, _k: s3lite_logger::internal::store::Key) -> anyhow::Result<()> {
            Ok(())
        }
        fn close(&self) -> anyhow::Result<()> {
            panic!("close exploded")
        }
        fn store(&self) -> Option<&dyn s3lite_logger::internal::store::Store<s3lite_bucket_rules::internal::event::Event>> {
            None
        }
    }
    let l = new_target_list(&s3lite_ctx::Ctx::from(CancellationToken::new()));
    l.add_entry(vec![Arc::new(Boom) as Arc<dyn EventTarget>]).unwrap();
    let r = s3lite_testkit::catch_panic(|| l.remove_entries(&new_target_id_set(&[tid("boom", "fake")])));
    assert!(r.is_err(), "Remove runs Close inside the list lock and does not catch its panic");
    // The list uses a lock without poisoning, so it keeps working; the target that panicked is still registered.
    assert!(l.exists(&tid("boom", "fake")));
    assert_eq!(l.list_all().len(), 1);
}

#[test]
fn an_async_send_never_runs_a_target_on_the_callers_thread() {
    let _e = clean();
    let (l, _good, bad) = two_targets();
    bad.panic_on_save.store(true, Ordering::SeqCst);
    // Queued only: nothing runs until a worker picks it up, so even a panicking target cannot hurt the request path.
    let r = s3lite_testkit::catch_panic(|| l.deliver_entry(ev("b", "k"), new_target_id_set(&[tid("bad", "fake")]), false));
    assert!(r.is_ok());
    assert_eq!(l.stats().current_queued_calls, 1);
}
