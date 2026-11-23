use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

//msgp:encode ignore currentScannerCycle
//msgp:decode ignore currentScannerCycle

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "currentScannerCycle")]
pub struct CurrentScannerCycle {
    pub current: u64,
    pub next: u64,
    pub started: Timestamp,
    #[serde(rename = "cycleCompleted")]
    pub cycle_completed: Vec<Timestamp>,
}

impl CurrentScannerCycle {
pub fn msgsize(&self) -> usize {
        // upper bound estimate
        64 + self.cycle_completed.len() * 16
    }
}
