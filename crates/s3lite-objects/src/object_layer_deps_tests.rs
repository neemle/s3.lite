//! The shard buffer pool of a node: how many buffers it keeps and when they are made up front.
use crate::object_layer_deps::{new_shard_buffer_pool_populated_from, shard_buffer_count, shard_buffer_count_of};
use std::sync::Arc;

const GIB: u64 = 1 << 30;

#[test]
fn the_shard_buffer_count_depends_on_the_deployment_the_memory_and_the_width_of_a_pointer() {
    assert_eq!(shard_buffer_count(false, true, 64 * GIB), 256, "CI/CD uses the small pool");
    assert_eq!(shard_buffer_count_of(32, false, false, 64 * GIB), 256, "a 32 bit platform too, whatever the memory is");
    assert_eq!(shard_buffer_count_of(64, false, false, 64 * GIB), 1024);
    assert_eq!(shard_buffer_count_of(64, true, false, 64 * GIB), 2048);
}

#[test]
fn a_pool_is_filled_up_front_only_from_its_threshold() {
    let filled = new_shard_buffer_pool_populated_from(2, 1);
    let lazy = new_shard_buffer_pool_populated_from(2, 3);
    assert_eq!((Arc::strong_count(&filled), Arc::strong_count(&lazy)), (1, 1));
}

#[test]
fn the_trace_of_a_boot_reads_the_layer_it_boots() {
    let deps = crate::object_layer_deps::ObjectLayerDeps::standalone();
    let trace = crate::BootTrace::from(&*deps);
    assert!(std::ptr::eq(trace.tele, deps.tele), "the trace reports the telemetry of the layer it was built from");
}
