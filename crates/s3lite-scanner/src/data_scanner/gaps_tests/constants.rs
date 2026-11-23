use s3lite_time::Timestamp;

/// The instant the test objects are aged from: one fixed value, so that no clock read decides a rule that fires at a day edge.
pub(super) static TEST_NOW: std::sync::LazyLock<Timestamp> = std::sync::LazyLock::new(|| Timestamp(chrono::Utc::now()));

// ----------------------------------------------------------------------------- the lifecycle action of a version

pub(super) const NAMESPACE: &str = "http://s3.amazonaws.com/doc/2006-03-01/";
