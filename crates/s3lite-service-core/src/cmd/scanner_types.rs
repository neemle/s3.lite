//! Vocabulary of the scanner context that the core and the crates below the scanner crate share.
#![warn(unused_must_use)]
use super::*;
use std::sync::Arc;
use std::time::Duration;

pub struct DynamicSleeper {
    pub mu: parking_lot::RwLock<DynamicSleeperInner>,

    // isScanner should be set when this is used by the scanner
    // to record metrics.
    pub is_scanner: bool,
}

pub struct DynamicSleeperInner {
    // Sleep factor
    pub factor: f64,

    // maximum sleep cap,
    // set to <= 0 to disable.
    pub max_sleep: Duration,

    // Don't sleep at all, if time taken is below this value.
    // This is to avoid too small costly sleeps.
    pub min_sleep: Duration,

    // cycle will be closed
    pub cycle: Arc<tokio::sync::Notify>,
}

// newDynamicSleeper
pub fn new_dynamic_sleeper(factor: f64, max_wait: Duration, is_scanner: bool) -> Arc<DynamicSleeper> {
    Arc::new(DynamicSleeper {
        mu: parking_lot::RwLock::new(DynamicSleeperInner {
            factor: factor,
            cycle: Arc::new(tokio::sync::Notify::new()),
            max_sleep: max_wait,
            min_sleep: Duration::from_micros(100),
        }),
        is_scanner: is_scanner,
    })
}
