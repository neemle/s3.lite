//! PORT OF go-src/internal/dsync/utils.go (39 lines)
#![warn(unused_must_use)]
use std::time::Duration;

use rand::RngExt;

// *rand.Rand -> &mut dyn RngCore
pub fn backoff_wait(
    min_sleep: Duration,
    unit: Duration,
    max_sleep: Duration,
) -> Box<dyn Fn(&mut dyn rand::Rng, u32) -> Duration + Send + Sync> {
    if unit > Duration::from_hours(1) {
        // Protect against integer overflow
        panic!("unit cannot exceed one hour");
    }
    Box::new(move |rng: &mut dyn rand::Rng, attempt: u32| -> Duration {
        let mut sleep = min_sleep;
        sleep += unit * attempt;
        if sleep > max_sleep {
            sleep = max_sleep;
        }
        sleep -= Duration::from_nanos((rng.random::<f64>() * sleep.as_nanos() as f64) as u64);
        sleep
    })
}
