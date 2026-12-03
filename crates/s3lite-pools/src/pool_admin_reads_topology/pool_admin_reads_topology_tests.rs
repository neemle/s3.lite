//! The topology of a node as the administration reads it out of the object layer: the pools of the node, the sets of
//! one pool, one set of a pool, and the lockers a forced unlock of a lock has to release.
use super::*;
use crate::erasure_server_pool::pool_fixture_tests::*;
use std::sync::Arc;

#[test]
fn the_pools_and_their_sets_are_read_out_of_the_object_layer_of_the_node() {
    let (pools, _drives) = formatted_writable_pools(2, 4);
    let object_layer: Arc<dyn ObjectLayer> = pools.clone();

    assert_eq!(PoolTopology::pool_count(&*object_layer), 2, "the node was started with two pools");

    let first = PoolTopology::pool_sets(&*object_layer, 0).expect("the node holds the pool it was asked about");
    let second = PoolTopology::pool_sets(&*object_layer, 1).expect("the node holds its second pool");
    assert_eq!((first.pool_index, first.set_count, first.set_drive_count), (0, 1, 4), "the first pool of the node is the one the topology names");
    assert_eq!((second.pool_index, second.endpoint_strings.len()), (1, 4), "the second pool carries the endpoints of its own drives");
    assert!(PoolTopology::pool_sets(&*object_layer, 2).is_none(), "the node has no third pool to answer with");

    let set = PoolTopology::erasure_set(&*object_layer, 1, 0).expect("the second pool has a first set");
    assert_eq!((set.pool_index, set.set_index, set.set_drive_count), (1, 0, 4), "a set knows the pool it belongs to");
    assert!(PoolTopology::erasure_set(&*object_layer, 0, 1).is_none(), "a pool of this node has one set, so the second one is not there");
    assert!(PoolTopology::erasure_set(&*object_layer, 2, 0).is_none(), "a pool the node does not hold has no set to answer with");
}

#[test]
fn the_lockers_of_a_pool_are_the_lockers_of_its_own_sets() {
    let (pools, _drives) = dist_writable_pools(2, 4);
    let object_layer: Arc<dyn ObjectLayer> = pools.clone();

    assert_eq!(PoolTopology::pool_lockers(&*object_layer, 0).len(), 2, "a distributed node locks every one of its two sets through the lockers of its own hosts");
    assert!(PoolTopology::pool_lockers(&*object_layer, 1).is_empty(), "the node has one pool, so a second pool releases no locker");
}

#[test]
fn the_sets_of_a_node_that_is_not_distributed_ask_no_remote_locker() {
    let (pools, _drives) = writable_pools(2, 4);
    let object_layer: Arc<dyn ObjectLayer> = pools.clone();

    assert_eq!(PoolTopology::pool_count(&*object_layer), 2);
    assert!(PoolTopology::pool_lockers(&*object_layer, 0).is_empty(), "the sets of a single-node pool layer hold their locks in the process");
}