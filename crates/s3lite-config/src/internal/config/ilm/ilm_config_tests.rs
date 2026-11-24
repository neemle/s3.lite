//! The worker counts of the lifecycle subsystem: what the config applier stores is what the workers read.
use super::ilm_config::IlmConfig;
use super::Config;
use parking_lot::RwLock;

#[test]
fn the_worker_counts_are_the_ones_last_stored() {
    let held = IlmConfig { mu: RwLock::new(()), cfg: RwLock::new(Config { transition_workers: 100, expiration_workers: 100 }) };
    assert_eq!((held.get_transition_workers(), held.get_expiration_workers()), (100, 100));
    held.update(Config { transition_workers: 3, expiration_workers: 5 });
    assert_eq!((held.get_transition_workers(), held.get_expiration_workers()), (3, 5));
}
