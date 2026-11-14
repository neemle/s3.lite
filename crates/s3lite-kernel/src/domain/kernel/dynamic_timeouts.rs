//! PORT OF go-src/cmd/dynamic-timeouts.go (155 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::atomic::{AtomicI64, Ordering};

pub const dynamicTimeoutIncreaseThresholdPct: f64 = 0.33; // Upper threshold for failures in order to increase timeout
pub const dynamicTimeoutDecreaseThresholdPct: f64 = 0.10; // Lower threshold for failures in order to decrease timeout
pub const dynamicTimeoutLogSize: usize = 16;
pub const maxDuration: i64 = i64::MAX; // math.MaxInt64 (time.Duration as nanoseconds)
pub const maxDynamicTimeout: i64 = 24 * 3600 * 1_000_000_000; // 24 * time.Hour; Never set timeout bigger than this.

// timeouts that are dynamically adapted based on actual usage results
// NOTE: time.Duration is represented as i64 nanoseconds.
pub struct dynamicTimeout {
    pub timeout: AtomicI64,
    pub minimum: i64,
    pub entries: AtomicI64,
    pub log: parking_lot::Mutex<[i64; dynamicTimeoutLogSize]>,
    pub retryInterval: Duration,
}

pub struct dynamicTimeoutOpts {
    pub timeout: Duration,
    pub minimum: Duration,
    pub retryInterval: Duration,
}

pub fn newDynamicTimeoutWithOpts(opts: dynamicTimeoutOpts) -> Arc<dynamicTimeout> {
    let mut dt = newDynamicTimeout(opts.timeout, opts.minimum);
    Arc::get_mut(&mut dt).unwrap().retryInterval = opts.retryInterval;
    dt
}

// newDynamicTimeout returns a new dynamic timeout initialized with timeout value
pub fn newDynamicTimeout(timeout: Duration, minimum: Duration) -> Arc<dynamicTimeout> {
    let mut minimum = minimum;
    if timeout.is_zero() || minimum.is_zero() {
        panic!("newDynamicTimeout: negative or zero timeout");
    }
    if minimum > timeout {
        minimum = timeout;
    }
    Arc::new(dynamicTimeout {
        timeout: AtomicI64::new(timeout.as_nanos() as i64),
        minimum: minimum.as_nanos() as i64,
        entries: AtomicI64::new(0),
        log: parking_lot::Mutex::new([0i64; dynamicTimeoutLogSize]),
        retryInterval: Duration::ZERO,
    })
}

impl dynamicTimeout {
    // Timeout returns the current timeout value
    pub fn Timeout(&self) -> Duration {
        Duration::from_nanos(self.timeout.load(Ordering::SeqCst) as u64)
    }

    pub fn RetryInterval(&self) -> Duration {
        self.retryInterval
    }

    // LogSuccess logs the duration of a successful action that
    // did not hit the timeout
    pub fn LogSuccess(&self, duration: Duration) {
        self.logEntry(duration.as_nanos() as i64);
    }

    // LogFailure logs an action that hit the timeout
    pub fn LogFailure(&self) {
        self.logEntry(maxDuration);
    }

    // logEntry stores a log entry
    pub fn logEntry(&self, duration: i64) {
        if duration < 0 {
            return;
        }
        let entries = (self.entries.fetch_add(1, Ordering::SeqCst) + 1) as i64 as isize as i64;
        let index = entries - 1;
        if index < dynamicTimeoutLogSize as i64 {
            let mut log = self.log.lock();
            log[index as usize] = duration;

            // We leak entries while we copy
            if entries == dynamicTimeoutLogSize as i64 {
                // Make copy on stack in order to call adjust()
                let mut logCopy = [0i64; dynamicTimeoutLogSize];
                logCopy.copy_from_slice(&log[..]);

                // reset log entries
                self.entries.store(0, Ordering::SeqCst);
                drop(log);

                self.adjust(logCopy);
                return;
            }
            drop(log);
        }
    }

    // adjust changes the value of the dynamic timeout based on the
    // previous results
    pub fn adjust(&self, entries: [i64; dynamicTimeoutLogSize]) {
        let (mut failures, mut maxDur): (i64, i64) = (0, 0);
        for dur in entries.iter() {
            let dur = *dur;
            if dur == maxDuration {
                failures += 1;
            } else if dur > maxDur {
                maxDur = dur;
            }
        }

        let failPct = failures as f64 / entries.len() as f64;

        if failPct > dynamicTimeoutIncreaseThresholdPct {
            // We are hitting the timeout too often, so increase the timeout by 25%
            let mut timeout = std::cmp::min(
                // Set upper cap.
                self.timeout.load(Ordering::SeqCst).wrapping_mul(125) / 100,
                maxDynamicTimeout,
            );
            // Safety, shouldn't happen
            if timeout < self.minimum {
                timeout = self.minimum;
            }
            self.timeout.store(timeout, Ordering::SeqCst);
        } else if failPct < dynamicTimeoutDecreaseThresholdPct {
            // We are hitting the timeout relatively few times,
            // so decrease the timeout towards 25 % of maximum time spent.
            maxDur = maxDur * 125 / 100;

            let mut timeout = self.timeout.load(Ordering::SeqCst);
            if maxDur < timeout {
                // Move 50% toward the max.
                timeout = (maxDur + timeout) / 2;
            }
            if timeout < self.minimum {
                timeout = self.minimum;
            }
            self.timeout.store(timeout, Ordering::SeqCst);
        }
    }
}
