use super::{enter_gate, SurfaceGate};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::Arc;

#[test]
fn the_gate_counts_a_request_in_and_refuses_it_in_shutdown_and_a_server_without_a_gate_lets_every_request_in() {
    assert!(enter_gate(&None));
    let gate = SurfaceGate { in_shutdown: Arc::new(AtomicU32::new(0)), request_count: Arc::new(AtomicI32::new(0)) };
    assert!(enter_gate(&Some(gate.clone())));
    assert_eq!(gate.request_count.load(Ordering::SeqCst), 1);
    gate.in_shutdown.store(1, Ordering::SeqCst);
    assert!(!enter_gate(&Some(gate.clone())));
    assert_eq!(gate.request_count.load(Ordering::SeqCst), 1);
}
