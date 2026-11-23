//! PORT OF go-src/cmd/dynamic-timeouts.go (155 lines)
#![warn(unused_must_use)]
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use std::sync::atomic::{AtomicI64, Ordering};

pub const DYNAMIC_TIMEOUT_INCREASE_THRESHOLD_PCT: f64 = 0.33; // Upper threshold for failures in order to increase timeout
pub const DYNAMIC_TIMEOUT_DECREASE_THRESHOLD_PCT: f64 = 0.10; // Lower threshold for failures in order to decrease timeout
pub const DYNAMIC_TIMEOUT_LOG_SIZE: usize = 16;
pub const MAX_DURATION: i64 = i64::MAX; // math.MaxInt64 (time.Duration as nanoseconds)
pub const MAX_DYNAMIC_TIMEOUT: i64 = 24 * 3600 * 1_000_000_000; // 24 * time.Hour; Never set timeout bigger than this.

// timeouts that are dynamically adapted based on actual usage results
// NOTE: time.Duration is represented as i64 nanoseconds.
pub struct DynamicTimeout {
    pub timeout: AtomicI64,
    pub minimum: i64,
    pub entries: AtomicI64,
    pub log: parking_lot::Mutex<[i64; DYNAMIC_TIMEOUT_LOG_SIZE]>,
    pub retry_interval: Duration,
}

pub struct DynamicTimeoutOpts {
    pub timeout: Duration,
    pub minimum: Duration,
    pub retry_interval: Duration,
}

pub fn new_dynamic_timeout_with_opts(options: DynamicTimeoutOpts) -> Arc<DynamicTimeout> {
    let mut dt = new_dynamic_timeout(options.timeout, options.minimum);
    Arc::get_mut(&mut dt).unwrap().retry_interval = options.retry_interval;
    dt
}

// newDynamicTimeout returns a new dynamic timeout initialized with timeout value
pub fn new_dynamic_timeout(timeout: Duration, minimum: Duration) -> Arc<DynamicTimeout> {
    let mut minimum = minimum;
    if timeout.is_zero() || minimum.is_zero() {
        panic!("newDynamicTimeout: negative or zero timeout");
    }
    if minimum > timeout {
        minimum = timeout;
    }
    Arc::new(DynamicTimeout {
        timeout: AtomicI64::new(timeout.as_nanos() as i64),
        minimum: minimum.as_nanos() as i64,
        entries: AtomicI64::new(0),
        log: parking_lot::Mutex::new([0i64; DYNAMIC_TIMEOUT_LOG_SIZE]),
        retry_interval: Duration::ZERO,
    })
}

impl DynamicTimeout {
    // Timeout returns the current timeout value
    pub fn timeout(&self) -> Duration {
        Duration::from_nanos(self.timeout.load(Ordering::SeqCst) as u64)
    }

    pub fn retry_interval(&self) -> Duration {
        self.retry_interval
    }

    // LogSuccess logs the duration of a successful action that
    // did not hit the timeout
    pub fn log_success(&self, duration: Duration) {
        self.log_entry(duration.as_nanos() as i64);
    }

    // LogFailure logs an action that hit the timeout
    pub fn log_failure(&self) {
        self.log_entry(MAX_DURATION);
    }

    // logEntry stores a log entry
    pub fn log_entry(&self, duration: i64) {
        if duration < 0 {
            return;
        }
        let entries = (self.entries.fetch_add(1, Ordering::SeqCst) + 1) as i64 as isize as i64;
        let index = entries - 1;
        if index < DYNAMIC_TIMEOUT_LOG_SIZE as i64 {
            let mut log = self.log.lock();
            log[index as usize] = duration;

            // We leak entries while we copy
            if entries == DYNAMIC_TIMEOUT_LOG_SIZE as i64 {
                // Make copy on stack in order to call adjust()
                let mut log_copy = [0i64; DYNAMIC_TIMEOUT_LOG_SIZE];
                log_copy.copy_from_slice(&log[..]);

                // reset log entries
                self.entries.store(0, Ordering::SeqCst);
                drop(log);

                self.adjust(log_copy);
                return;
            }
            drop(log);
        }
    }

    // adjust changes the value of the dynamic timeout based on the
    // previous results
    pub fn adjust(&self, entries: [i64; DYNAMIC_TIMEOUT_LOG_SIZE]) {
        let (mut failures, mut max_dur): (i64, i64) = (0, 0);
        for dur in entries.iter() {
            let dur = *dur;
            if dur == MAX_DURATION {
                failures += 1;
            } else if dur > max_dur {
                max_dur = dur;
            }
        }

        let fail_pct = failures as f64 / entries.len() as f64;

        if fail_pct > DYNAMIC_TIMEOUT_INCREASE_THRESHOLD_PCT {
            // We are hitting the timeout too often, so increase the timeout by 25%
            let mut timeout = std::cmp::min(
                // Set upper cap.
                self.timeout.load(Ordering::SeqCst).wrapping_mul(125) / 100,
                MAX_DYNAMIC_TIMEOUT,
            );
            // Safety, shouldn't happen
            if timeout < self.minimum {
                timeout = self.minimum;
            }
            self.timeout.store(timeout, Ordering::SeqCst);
        } else if fail_pct < DYNAMIC_TIMEOUT_DECREASE_THRESHOLD_PCT {
            // We are hitting the timeout relatively few times,
            // so decrease the timeout towards 25 % of maximum time spent.
            max_dur = max_dur * 125 / 100;

            let mut timeout = self.timeout.load(Ordering::SeqCst);
            if max_dur < timeout {
                // Move 50% toward the max.
                timeout = i64::midpoint(max_dur, timeout);
            }
            if timeout < self.minimum {
                timeout = self.minimum;
            }
            self.timeout.store(timeout, Ordering::SeqCst);
        }
    }
}
