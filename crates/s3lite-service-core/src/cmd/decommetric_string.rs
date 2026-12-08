#![warn(unused_must_use)]
use super::*;

const _DECOM_METRIC_NAME: &str = "DecommissionBucketDecommissionObjectDecommissionRemoveObject";

static _DECOM_METRIC_INDEX: [u8; 4] = [0, 18, 36, 60];

impl DecomMetric {
    pub fn string(&self) -> String {
        let index = usize::from(self.0);
        if index >= _DECOM_METRIC_INDEX.len() - 1 {
            return format!("decomMetric({})", self.0);
        }
        _DECOM_METRIC_NAME[_DECOM_METRIC_INDEX[index] as usize.._DECOM_METRIC_INDEX[index + 1] as usize].to_string()
    }
}
