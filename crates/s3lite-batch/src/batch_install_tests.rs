//! The job metrics of a process state are created once per state, by the state's own lock.
#![warn(unused_must_use)]
use super::*;

const READERS: usize = 8;

#[test]
fn readers_that_race_on_the_first_use_of_a_state_all_get_the_same_metrics() {
    let batch = BatchState::new();
    let seen: Vec<Arc<BatchJobMetrics>> = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..READERS).map(|_| scope.spawn(|| batch.job_metrics())).collect();
        readers.into_iter().map(|reader| reader.join().expect("a reader of the job metrics")).collect()
    });
    for metrics in &seen {
        assert!(Arc::ptr_eq(&seen[0], metrics), "every reader of one state gets the one set of metrics created for it");
    }
}

#[test]
fn two_states_create_their_own_metrics() {
    let (one, other) = (BatchState::new(), BatchState::new());
    assert!(!Arc::ptr_eq(&one.job_metrics(), &other.job_metrics()), "two states never share job metrics");
}
