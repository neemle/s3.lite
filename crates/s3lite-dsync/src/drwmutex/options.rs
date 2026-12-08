use std::time::Duration;

// Options lock options.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub timeout: Duration,
    pub retry_interval: Duration,
}
