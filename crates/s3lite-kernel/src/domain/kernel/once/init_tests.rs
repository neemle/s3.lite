use super::Init;
use anyhow::anyhow;
use std::cell::Cell;

#[test]
fn an_initializer_rechecks_the_result_after_waiting_for_the_lock() {
    let init = Init::default();
    let attempts = Cell::new(0);
    let configure = |failure| {
        let attempts = &attempts;
        move || {
            attempts.set(attempts.get() + 1);
            if failure {
                return Err(anyhow!("configuration read interrupted"));
            }
            Ok(())
        }
    };
    assert_eq!(init.execute(configure(true)).unwrap_err().to_string(), "configuration read interrupted");
    init.execute(configure(false)).unwrap();

    // A concurrent caller can pass execute's first check before the winner
    // finishes. Its attempt still uses the guarded path after taking the lock.
    init.do_(configure(true)).unwrap();
    assert_eq!(attempts.get(), 2);
}
