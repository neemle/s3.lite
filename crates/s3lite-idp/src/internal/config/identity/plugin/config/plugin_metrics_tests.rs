use super::*;

#[test]
fn late_plugin_requests_update_their_original_minute_without_rewinding_health() {
    let metrics = PluginMetrics::new();
    let minute = 1_700_000_040_i64;
    let at = |offset| Timestamp::from_unix(minute + offset, 0).unwrap();
    metrics.set_conn_success(at(0));
    metrics.set_conn_failure(at(0));
    metrics.accum_request_rtt(at(3), 20.0, true);
    metrics.accum_request_rtt(at(6), 7.0, true);
    metrics.accum_request_rtt(at(5), 4.0, false);
    metrics.accum_request_rtt(at(61), 30.0, true);
    metrics.accum_request_rtt(at(10), 35.0, true);
    metrics.accum_request_rtt(at(4), 2.0, false);
    metrics.accum_request_rtt(at(-5), 300.0, true);

    let state = metrics.mutex.lock();
    assert_eq!(state.last_check_success, at(61));
    assert_eq!(state.last_check_failure, at(5));
    assert_eq!(state.last_full_minute.stats_time, at(0));
    assert_eq!(state.last_full_minute.success_request_count, 3);
    assert_eq!(state.last_full_minute.failed_request_count, 2);
    assert_eq!(state.last_full_minute.rtt_ms_sum, 62.0);
    assert_eq!(state.last_full_minute.max_rtt_ms, 35.0);
    assert_eq!(state.current_minute.stats_time, at(60));
    assert_eq!(state.current_minute.success_request_count, 1);
    assert_eq!(state.current_minute.rtt_ms_sum, 30.0);
}
