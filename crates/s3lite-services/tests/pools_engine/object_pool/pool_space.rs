//! Where a new object goes: the space the pools offer and the weighted choice among them.
use s3lite_pools::erasure_server_pool::{PoolAvailableSpace, ServerPoolsAvailableSpace};
use s3lite_service_core::cmd::BucketMetadataRegistry;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;

fn space(offers: &[(u64, i32)]) -> ServerPoolsAvailableSpace {
    ServerPoolsAvailableSpace(offers.iter().enumerate().map(|(index, (available, max_used_pct))| PoolAvailableSpace { index, available: *available, max_used_pct: *max_used_pct }).collect())
}

fn offered(space: &ServerPoolsAvailableSpace) -> Vec<u64> {
    space.0.iter().map(|pool| pool.available).collect()
}

#[test]
fn the_total_is_the_sum_of_what_the_pools_offer() {
    assert_eq!(space(&[]).total_available(), 0);
    assert_eq!(space(&[(10, 5), (0, 99), (32, 50)]).total_available(), 42);
}

#[test]
fn pools_that_are_too_full_stop_taking_writes_unless_all_are() {
    let mut single = space(&[(10, 99)]);
    single.filter_max_used(90);
    assert_eq!(offered(&single), vec![10], "one pool is the only choice");

    let mut all_full = space(&[(10, 95), (20, 91)]);
    all_full.filter_max_used(90);
    assert_eq!(offered(&all_full), vec![10, 20], "when all are above the limit none is changed");

    let mut one_full = space(&[(10, 95), (20, 40), (30, 89)]);
    one_full.filter_max_used(90);
    assert_eq!(offered(&one_full), vec![0, 20, 30]);

    let mut empty_and_full = space(&[(0, 10), (50, 95)]);
    empty_and_full.filter_max_used(90);
    assert_eq!(offered(&empty_and_full), vec![0, 50], "a pool without space does not count as below the limit");
}

#[test]
fn the_choice_lands_in_the_pool_whose_range_holds_it() {
    let offers = space(&[(10, 0), (0, 0), (30, 0), (5, 0)]);
    let landed: Vec<i32> = (0..45).map(|choose| offers.pool_at(choose)).collect();
    assert_eq!(landed.iter().filter(|index| **index == 0).count(), 10);
    assert_eq!(landed.iter().filter(|index| **index == 2).count(), 30);
    assert_eq!(landed.iter().filter(|index| **index == 3).count(), 5);
    assert!(!landed.contains(&1), "a pool without space is never chosen");
    assert_eq!((landed[0], landed[9], landed[10], landed[39], landed[40], landed[44]), (0, 0, 2, 2, 3, 3));
}
