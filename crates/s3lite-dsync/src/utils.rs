//! PORT OF go-src/internal/dsync/utils.go (39 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use rand::Rng;

// *rand.Rand -> &mut dyn RngCore
pub fn backoffWait(
    minSleep: Duration,
    unit: Duration,
    maxSleep: Duration,
) -> Box<dyn Fn(&mut dyn rand::RngCore, u32) -> Duration + Send + Sync> {
    if unit > Duration::from_secs(3600) {
        // Protect against integer overflow
        panic!("unit cannot exceed one hour");
    }
    Box::new(move |r: &mut dyn rand::RngCore, attempt: u32| -> Duration {
        let mut sleep = minSleep;
        sleep += unit * attempt;
        if sleep > maxSleep {
            sleep = maxSleep;
        }
        sleep -= Duration::from_nanos((r.gen::<f64>() * sleep.as_nanos() as f64) as u64);
        sleep
    })
}
