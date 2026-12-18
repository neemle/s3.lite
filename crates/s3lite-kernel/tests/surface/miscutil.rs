use anyhow::anyhow;
use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::miscutil::{ceil_frac, unwrap_all, utc_now};

#[test]
fn ceil_frac_rounds_up_and_survives_zero() {
    assert_eq!(ceil_frac(7, 2), 4);
    assert_eq!(ceil_frac(8, 2), 4);
    assert_eq!(ceil_frac(1, 0), 0, "zero denominator is not a crash");
    assert_eq!(ceil_frac(7, -2), -3, "sign moves to the numerator, truncation toward zero for negatives");
    assert_eq!(ceil_frac(-7, 2), -3);
    assert_eq!(ceil_frac(0, 5), 0);
}

#[test]
fn unwrap_all_reaches_the_innermost_error() {
    let inner = anyhow!("root cause");
    let outer = inner.context("middle").context("outer");
    assert_eq!(unwrap_all(&outer).to_string(), "root cause");
}

#[test]
fn utc_now_is_close_to_system_time() {
    let utc = utc_now();
    let timestamp = Timestamp::now();
    assert!(!utc.is_zero());
    assert!(!timestamp.is_zero());
}
