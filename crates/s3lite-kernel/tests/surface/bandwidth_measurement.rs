use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
use std::time::{Duration, Instant};

#[test]
fn a_same_tick_sample_preserves_bytes_for_the_next_bandwidth_window() {
    let start = Instant::now();
    let measurement = new_bucket_measurement(start);
    measurement.increment_bytes(200);

    measurement.update_exponential_moving_average(start);
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 0.0);

    measurement.update_exponential_moving_average(start + Duration::from_secs(2));
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 100.0);
}

#[test]
fn an_older_sample_preserves_the_start_of_the_current_bandwidth_window() {
    let older = Instant::now();
    let start = older + Duration::from_secs(2);
    let measurement = new_bucket_measurement(start);
    measurement.increment_bytes(200);

    measurement.update_exponential_moving_average(older);
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 0.0);

    measurement.update_exponential_moving_average(start + Duration::from_secs(2));
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 100.0);
}
