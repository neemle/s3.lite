//! Two owners of a context cancel it at the same moment, as a connection that is lost and one that replaces it do.
use crate::Ctx;
use anyhow::anyhow;
use std::hint::spin_loop;
use std::sync::atomic::{AtomicBool, Ordering};

fn wait_for(go: &AtomicBool) {
    while !go.load(Ordering::Acquire) {
        spin_loop();
    }
}

#[test]
fn whoever_cancels_a_context_sees_the_cause_it_ended_with() {
    for round in 0..20_000 {
        let ctx = Ctx::background();
        let go = AtomicBool::new(false);
        let cancel = || {
            ctx.cancel_with_cause(Some(anyhow!("disconnected")));
            ctx.cause_err().expect("a cancelled context").to_string()
        };
        std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                wait_for(&go);
                cancel()
            });
            go.store(true, Ordering::Release);
            (0..round % 512).for_each(|_| spin_loop());
            assert_eq!(cancel(), "disconnected", "round {round}");
            assert_eq!(other.join().unwrap(), "disconnected", "round {round}");
        });
    }
}
