//! DOS-83: persistent multi-pool state written by the Go reference and by the Rust port while a decommission of pool 2, a
//! rebalance and a drive that missed writes were in progress (fixtures cut from a Go reference run).
//! Both sides must read the files of the other and write the same msgp layout (field names, types, order), because a volume has
//! to be mountable by either binary after the other one was killed half way.
//!  * pool_*_decom_p2_killed.bin     .minio.sys/pool.bin: pool 2 (index 1) decommission SIGKILLed with buckets queued;
//!  * rebalance_*_killed.bin         .minio.sys/rebalance.bin: rebalance SIGKILLed mid bucket;
//!  * mrf_*_list.bin                 .minio.sys/buckets/.heal/mrf/list.bin: header + queued partial operations;
//!  * pool_*_decom_p2_canceled.bin   pool.bin after the admin API canceled the pool 2 decommission half way;
//!  * rebalance_*_ms_stopped.bin     rebalance.bin of 2 pools x 2 sets, rebalance stopped through the admin API.

use s3lite_api::cmd::*;
use std::path::PathBuf;

fn fx(name: &str) -> Vec<u8> {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", "go_pools", name].iter().collect();
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {}", path.display(), error))
}

fn value(bytes: &[u8]) -> rmpv::Value {
    rmpv::decode::read_value(&mut std::io::Cursor::new(bytes)).expect("msgp value")
}

/// shape replaces every leaf by its msgp type and keeps map keys and nesting: two writers have the same layout when
/// the shapes are equal, whatever the values.
fn shape(value: &rmpv::Value) -> String {
    use rmpv::Value::*;
    match value {
        Map(map) => format!("{{{}}}", map.iter().map(|(k, value)| format!("{}:{}", k, shape(value))).collect::<Vec<_>>().join(",")),
        Array(array) => format!("[{}]", array.first().map(shape).unwrap_or_default()),
        Integer(_) => "int".into(),
        F32(_) | F64(_) => "float".into(),
        String(_) => "str".into(),
        Binary(_) => "bin".into(),
        Boolean(_) => "bool".into(),
        Ext(ext_type, payload) => format!("ext{}/{}", ext_type, payload.len()),
        Nil => "nil".into(),
    }
}

fn pool_meta(name: &str) -> (PoolMeta, Vec<u8>) {
    let data = fx(name);
    assert_eq!((u16::from_le_bytes([data[0], data[1]]), u16::from_le_bytes([data[2], data[3]])), (1, 1), "poolMetaFormat/Version");
    let mut pm = PoolMeta::default();
    let rest = pm.unmarshal_msg(&data[4..]).unwrap_or_else(|error| panic!("{} decode: {:#}", name, error));
    assert!(rest.is_empty(), "{}: trailing bytes", name);
    (pm, data[4..].to_vec())
}

#[test]
fn pool_bin_of_a_killed_pool_2_decommission_is_read_and_rewritten_identically() {
    for name in ["pool_go_decom_p2_killed.bin", "pool_rust_decom_p2_killed.bin"] {
        let (pm, body) = pool_meta(name);
        assert_eq!(pm.pools.len(), 2, "{}", name);
        assert!(pm.pools[0].decommission.is_none(), "{}: pool 1 must not decommission", name);
        let pool = pm.pools[1].decommission.as_ref().unwrap_or_else(|| panic!("{}: no decommission info for pool 2", name));
        assert!(!pool.complete && !pool.failed && !pool.canceled, "{}", name);
        assert!(!pool.queued_buckets.is_empty(), "{}: killed with buckets queued", name);
        assert_eq!(pm.pools[1].cmd_line, "/data/p2/d{1...4}");
        assert_eq!(pm.marshal_msg(Vec::new()).unwrap(), body, "{}: re-encode must be byte identical", name);
    }
}

#[test]
fn pool_bin_layout_written_by_rust_equals_go() {
    let go = shape(&value(&pool_meta("pool_go_decom_p2_killed.bin").1));
    let rust = shape(&value(&pool_meta("pool_rust_decom_p2_killed.bin").1));
    assert_eq!(go, rust);
}

fn rebal(name: &str) -> (RebalanceMeta, Vec<u8>) {
    let data = fx(name);
    assert_eq!((u16::from_le_bytes([data[0], data[1]]), u16::from_le_bytes([data[2], data[3]])), (1, 1), "rebalMetaFmt/Version");
    let mut rm = RebalanceMeta::default();
    let rest = rm.unmarshal_msg(&data[4..]).unwrap_or_else(|error| panic!("{} decode: {:#}", name, error));
    assert!(rest.is_empty(), "{}: trailing bytes", name);
    (rm, data[4..].to_vec())
}

#[test]
fn rebalance_bin_of_a_killed_rebalance_is_read_and_rewritten_identically() {
    for name in ["rebalance_go_killed.bin", "rebalance_rust_killed.bin"] {
        let (rm, body) = rebal(name);
        assert!(!rm.id.is_empty() && rm.percent_free_goal > 0.0, "{}", name);
        assert_eq!(rm.pool_stats.len(), 2, "{}", name);
        let state = rm.pool_stats[0].as_ref().unwrap_or_else(|| panic!("{}: pool 1 has stats", name));
        assert!(state.participating && !state.buckets.is_empty(), "{}: pool 1 takes part, buckets left", name);
        assert_eq!(rm.marshal_msg(Vec::new()).unwrap(), body, "{}: re-encode must be byte identical", name);
    }
}

#[test]
fn rebalance_bin_layout_written_by_rust_equals_go() {
    assert_eq!(shape(&value(&rebal("rebalance_go_killed.bin").1)), shape(&value(&rebal("rebalance_rust_killed.bin").1)));
}

fn mrf_ops(name: &str) -> Vec<(PartialOperation, Vec<u8>)> {
    let data = fx(name);
    assert_eq!((u16::from_le_bytes([data[0], data[1]]), u16::from_le_bytes([data[2], data[3]])), (1, 1), "healMRFMetaFormat/Version");
    let mut rest = &data[4..];
    let mut ops = Vec::new();
    while !rest.is_empty() {
        let mut op = PartialOperation::default();
        let next = op.unmarshal_msg(rest).unwrap_or_else(|error| panic!("{} op {}: {:#}", name, ops.len(), error));
        ops.push((op, rest[..rest.len() - next.len()].to_vec()));
        rest = next;
    }
    ops
}

#[test]
fn mrf_list_bin_operations_are_read_and_rewritten_identically() {
    for name in ["mrf_go_list.bin", "mrf_rust_list.bin"] {
        let ops = mrf_ops(name);
        assert_eq!(ops.len(), 12, "{}", name);
        for (op, raw) in &ops {
            assert_eq!(op.bucket, "many", "{}", name);
            assert!(!op.object.is_empty() && op.set_index == 0 && op.pool_index == 0 && !op.bitrot_scan, "{}", name);
            assert_eq!(&op.marshal_msg(Vec::new()).unwrap(), raw, "{}: re-encode must be byte identical", name);
        }
    }
}

#[test]
fn mrf_list_bin_layout_written_by_rust_equals_go() {
    let go = shape(&value(&mrf_ops("mrf_go_list.bin")[0].1));
    let rust = shape(&value(&mrf_ops("mrf_rust_list.bin")[0].1));
    assert_eq!(go, rust);
}

#[test]
fn pool_bin_of_a_canceled_decommission_is_read_and_rewritten_identically() {
    for name in ["pool_go_decom_p2_canceled.bin", "pool_rust_decom_p2_canceled.bin"] {
        let (pm, body) = pool_meta(name);
        assert!(pm.pools[0].decommission.is_none(), "{}", name);
        let pool = pm.pools[1].decommission.as_ref().unwrap_or_else(|| panic!("{}: no decommission info", name));
        assert!(pool.canceled && !pool.complete && !pool.failed, "{}: canceled only", name);
        assert!(pool.start_time.is_zero(), "{}: cancel resets the start time", name);
        assert!(!pool.queued_buckets.is_empty(), "{}: the bucket queue is kept", name);
        assert!(pm.return_resumable_pools().is_empty(), "{}: a canceled decommission is not resumed at startup", name);
        assert_eq!(pm.marshal_msg(Vec::new()).unwrap(), body, "{}: re-encode must be byte identical", name);
    }
}

#[test]
fn pool_bin_layout_of_a_canceled_decommission_written_by_rust_equals_go() {
    let go = shape(&value(&pool_meta("pool_go_decom_p2_canceled.bin").1));
    let rust = shape(&value(&pool_meta("pool_rust_decom_p2_canceled.bin").1));
    assert_eq!(go, rust);
    // a canceled pool.bin has the layout of a running one: only values change
    assert_eq!(go, shape(&value(&pool_meta("pool_go_decom_p2_killed.bin").1)));
}

#[test]
fn canceling_a_killed_decommission_gives_the_state_both_sides_wrote() {
    for name in ["pool_go_decom_p2_killed.bin", "pool_rust_decom_p2_killed.bin"] {
        let (mut pm, _) = pool_meta(name);
        assert!(pm.decommission_cancel(1), "{}", name);
        let pool = pm.pools[1].decommission.as_ref().unwrap();
        assert!(pool.canceled && !pool.complete && !pool.failed && pool.start_time.is_zero(), "{}", name);
        assert!(!pm.decommission_cancel(1), "{}: a second cancel changes nothing", name);
        assert!(!pm.decommission_cancel(0), "{}: pool 1 has no decommission to cancel", name);
        assert_eq!(shape(&value(&pm.marshal_msg(Vec::new()).unwrap())), shape(&value(&pool_meta("pool_go_decom_p2_canceled.bin").1)));
    }
}

#[test]
fn rebalance_bin_of_a_stopped_multi_set_rebalance_is_read_and_rewritten_identically() {
    for name in ["rebalance_go_ms_stopped.bin", "rebalance_rust_ms_stopped.bin"] {
        let (rm, body) = rebal(name);
        assert!(!rm.stopped_at.is_zero(), "{}: stop time", name);
        assert_eq!(rm.pool_stats.len(), 2, "{}", name);
        let p1 = rm.pool_stats[0].as_ref().unwrap_or_else(|| panic!("{}: pool 1 stats", name));
        assert!(p1.participating && p1.info.status == REBAL_STOPPED, "{}: pool 1 stopped", name);
        assert!(!p1.info.start_time.is_zero() && !p1.info.end_time.is_zero(), "{}", name);
        let p2 = rm.pool_stats[1].as_ref().unwrap_or_else(|| panic!("{}: pool 2 stats", name));
        assert!(!p2.participating && p2.info.status == REBAL_NONE, "{}: pool 2 takes no part", name);
        assert_eq!(rm.marshal_msg(Vec::new()).unwrap(), body, "{}: re-encode must be byte identical", name);
    }
}

#[test]
fn rebalance_bin_layout_of_a_stopped_multi_set_rebalance_written_by_rust_equals_go() {
    let go = shape(&value(&rebal("rebalance_go_ms_stopped.bin").1));
    assert_eq!(go, shape(&value(&rebal("rebalance_rust_ms_stopped.bin").1)));
    assert_eq!(go, shape(&value(&rebal("rebalance_go_killed.bin").1)));
}

#[test]
fn rebalance_eta_of_a_pool_that_moved_nothing_is_min_int64_like_go_on_amd64() {
    assert_eq!(go_float_to_duration(f64::INFINITY), i64::MIN);
    assert_eq!(go_float_to_duration(f64::NAN), i64::MIN);
    assert_eq!(go_float_to_duration(-f64::INFINITY), i64::MIN);
    assert_eq!(go_float_to_duration(1.5e9), 1_500_000_000);
    assert_eq!(go_float_to_duration(-2.9), -2);
}
