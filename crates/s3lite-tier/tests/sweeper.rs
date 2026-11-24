//! The sweeper of a transitioned object through the public API: a sweep without an expiry state of the node queues nothing.
use s3lite_tier::{AppState, ObjSweeper};

#[test]
fn a_sweep_without_an_expiry_state_has_nowhere_to_queue_the_entry() {
    let app = AppState::new();
    let sweeper = ObjSweeper { bucket: "b".to_string(), object: "o".to_string(), transition_status: "complete".to_string(), remote_object: "remote".to_string(), ..Default::default() };
    sweeper.sweep(&app.ilm);
}
