use crate::*;

/// Sum of the rates of one kind (large or small objects) over the targets of a node.
#[derive(Default)]
pub(super) struct RateSum {
    pub(super) avg: f64,
    pub(super) curr: f64,
    pub(super) peak: f64,
}

impl RateSum {
    pub(super) fn add(&mut self, rate: &XferStats) {
        self.avg += rate.avg;
        self.curr += rate.curr;
        self.peak = f64::max(f64::max(rate.peak, self.peak), rate.curr);
    }

    pub(super) fn mean(&self, count: f64) -> XferStats {
        XferStats { avg: self.avg / count, curr: self.curr / count, peak: self.peak, ..Default::default() }
    }
}
