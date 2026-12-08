use s3lite_time::Timestamp;

// Number of averages considered = 1/(1-beta)

// rateMeasurementData is the part of rateMeasurement guarded by `lock`.
pub struct RateMeasurementData {
    pub start_time: Timestamp, // Start time for window
    pub exp_moving_avg: f64, // Previously calculated exponential moving average
}
