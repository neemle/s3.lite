use parking_lot::Mutex;
use crate::reloc::replication::running_stat_inner::RunningStatInner;

// RunningStat keeps the mean and the maximum of every value reported so far (the replication queue and worker gauges are
// sampled every few seconds, so exact all-time figures cost three numbers).
#[derive(Debug, Default)]
pub struct RunningStat(pub(super) Mutex<RunningStatInner>);

impl RunningStat {
pub fn update(&self, value: f64) {
        let mut state = self.0.lock();
        state.count += 1;
        state.mean += (value - state.mean) / state.count as f64;
        state.max = if state.count == 1 { value } else { state.max.max(value) };
    }

pub fn mean(&self) -> f64 {
        self.0.lock().mean
    }

pub fn max(&self) -> f64 {
        self.0.lock().max
    }
}

impl Clone for RunningStat {
    fn clone(&self) -> Self {
        RunningStat(Mutex::new(*self.0.lock()))
    }
}
