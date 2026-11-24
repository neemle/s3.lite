use crate::*;
use crate::prelude::*;
use crate::bucket_replication_stats::rate_sum::RateSum;

/// The transfer rates of all the targets of a node added up.
#[derive(Default)]
pub(super) struct NodeTransferRates {
    pub(super) large: RateSum,
    pub(super) small: RateSum,
    pub(super) total_peak: f64,
    pub(super) count: u32,
}

impl NodeTransferRates {
    pub(super) fn add(&mut self, target: &HashMap<RMetricName, XferStats>) {
        let rate = |name: &str| target.get(name).cloned().unwrap_or_default();
        let total = rate(TOTAL);
        self.large.add(&rate(LARGE));
        self.small.add(&rate(SMALL));
        self.total_peak = f64::max(f64::max(total.peak, self.total_peak), total.curr);
        if (self.large.peak > 0.0) | (self.small.peak > 0.0) {
            self.count += 1;
        }
    }

    /// The mean rates over the targets that transferred; none while no target did.
    pub(super) fn into_stats(self) -> HashMap<RMetricName, XferStats> {
        if self.count == 0 {
            return HashMap::new();
        }
        let count = f64::from(self.count);
        HashMap::from([
            (LARGE.to_string(), self.large.mean(count)),
            (SMALL.to_string(), self.small.mean(count)),
            (TOTAL.to_string(), XferStats { avg: (self.small.avg + self.large.avg) / count, curr: (self.large.curr + self.small.curr) / count, peak: self.total_peak, ..Default::default() }),
        ])
    }
}

#[cfg(test)]
mod tests;
