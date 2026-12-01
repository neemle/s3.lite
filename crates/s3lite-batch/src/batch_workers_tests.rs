use super::*;

// The default is what a deployment that never set the worker variable gets, so the arithmetic of it is the
// behaviour of every batch job on a small host: one CPU halves to nothing, and a pool of nothing is refused.
#[test]
fn the_default_worker_count_of_a_small_host_is_still_one() {
    assert_eq!(default_worker_count(1), 1, "half of one CPU is zero, and workers::new refuses a pool with no ticket");
    assert_eq!(default_worker_count(2), 1, "two CPUs are the smallest host the plain half of the CPUs leaves with a worker");
    assert_eq!(default_worker_count(3), 1, "three CPUs still halve to one worker");
    assert_eq!(default_worker_count(8), 4, "a host with room keeps half its CPUs busy, which is what the variable is there to raise");
}

// The refusal this default exists to avoid: the run of a one-CPU server reached workers::new with 0 and the
// job ended as an error before it listed anything. The pool the default builds must hand out a ticket.
#[test]
fn a_batch_job_of_a_one_cpu_host_gets_a_pool_that_hands_out_a_ticket() {
    let workers = s3lite_kernel::domain::kernel::workers::new(default_worker_count(1)).expect("a one-CPU host must get a pool, not a refused job");
    assert!(workers.try_take(), "the expire, rotation and replication runs all take a ticket before they start an object");
    workers.give();
}

// The refusal the old default walked into: a pool of zero tickets is an error, so a default of zero was a
// refused job rather than an idle one.
#[test]
fn a_pool_of_zero_workers_is_refused() {
    assert!(s3lite_kernel::domain::kernel::workers::new(0usize).is_err(), "half of one CPU is zero, and that count is what the default used to hand to workers::new");
}

// The default a server actually reads is the one of the host it runs on, so it is never below one either.
#[test]
fn the_default_read_of_this_host_names_at_least_one_worker() {
    assert!(host_default_worker_count() >= 1, "the count a batch job builds its pool from can never be zero");
}