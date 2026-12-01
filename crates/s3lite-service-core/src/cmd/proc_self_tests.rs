use super::*;

#[test]
fn process_metrics_report_the_live_process_in_bytes_and_seconds() {
    let process = stat().unwrap();
    assert!(process.cpu_seconds.is_finite() && process.cpu_seconds >= 0.0);
    assert!(process.resident_bytes > 0);
    assert!(process.virtual_bytes >= process.resident_bytes);
    assert!(process.start_time > 0.0);
    assert!(process.start_time <= s3lite_time::Timestamp::now().unix() as f64 + 1.0);

    assert!(open_fds().unwrap() > 0);
    let limits = limits().unwrap();
    assert!(limits.open_files > 0);
    assert!(limits.address_space > 0);
    let before = io().unwrap();
    let after = io().unwrap();
    assert!(after.rchar >= before.rchar);
    assert!(after.syscr > before.syscr);
}
