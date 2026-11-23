use std::time::Duration;

// Options lock options.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub timeout: Duration,
    // TODO(port): Go RetryInterval is a signed Duration; `< 0` (give up after first attempt) is not representable.
    pub retry_interval: Duration,
}
