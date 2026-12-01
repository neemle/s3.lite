//! The quorum numbers a set derives from its drives and parity, and the endpoints it hands out.
use crate::restore_generation_tests::erasure_set;
use crate::*;
use std::sync::Arc;

#[test]
fn a_set_derives_its_quorums_from_the_parity_it_carries() {
    let balanced = erasure_set(vec![None; 4]);
    assert_eq!(balanced.default_r_quorum(), 2, "the data drives read");
    assert_eq!(balanced.default_w_quorum(), 3, "with half data and half parity, one more must write");

    let protected = erasure_set(vec![None; 6]);
    assert_eq!(protected.default_r_quorum(), 4);
    assert_eq!(protected.default_w_quorum(), 4, "with more data than parity, both are the data count");
}

#[test]
fn a_set_hands_out_the_endpoints_of_its_own_drives() {
    let mut set = erasure_set(vec![None; 4]);
    assert!(set.get_endpoints().is_empty(), "a set with no endpoints reports none");

    let endpoints = vec![
        Endpoint { pool_idx: 0, set_idx: 1, disk_idx: 0, ..Default::default() },
        Endpoint { pool_idx: 0, set_idx: 1, disk_idx: 1, ..Default::default() },
    ];
    set.get_endpoints = Arc::new(move || endpoints.clone());
    assert_eq!(set.get_endpoints(), vec![
        Endpoint { pool_idx: 0, set_idx: 1, disk_idx: 0, ..Default::default() },
        Endpoint { pool_idx: 0, set_idx: 1, disk_idx: 1, ..Default::default() },
    ]);
}

#[tokio::test]
async fn the_namespace_lock_of_a_set_is_taken_and_released_again() {
    let set = erasure_set(vec![None; 4]);

    let lock = set.new_ns_lock("reports", "report.csv");
    let held = lock.get_lock(&GLOBAL_CONTEXT, &set.deps.operation_timeout).await.unwrap();
    lock.unlock_exclusive(held);
}
