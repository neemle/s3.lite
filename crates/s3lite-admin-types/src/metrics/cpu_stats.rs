// Wire shapes of the CPU realtime metrics (the field names of the former gopsutil cpu.TimesStat and load.AvgStat).
use crate::prelude::*;

/// TimesStat contains the amounts of time the CPU has spent performing different kinds of work (seconds).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TimesStat {
    #[serde(rename = "cpu")]
    pub cpu: String,
    #[serde(rename = "user")]
    pub user: f64,
    #[serde(rename = "system")]
    pub system: f64,
    #[serde(rename = "idle")]
    pub idle: f64,
    #[serde(rename = "nice")]
    pub nice: f64,
    #[serde(rename = "iowait")]
    pub iowait: f64,
    #[serde(rename = "irq")]
    pub irq: f64,
    #[serde(rename = "softirq")]
    pub softirq: f64,
    #[serde(rename = "steal")]
    pub steal: f64,
    #[serde(rename = "guest")]
    pub guest: f64,
    #[serde(rename = "guestNice")]
    pub guest_nice: f64,
}

impl TimesStat {
    /// Total returns the total number of seconds in a CPUTimesStat.
    pub fn total(&self) -> f64 {
        self.user + self.system + self.nice + self.iowait + self.irq + self.softirq + self.steal
    }
}

/// AvgStat contains the load averages.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AvgStat {
    #[serde(rename = "load1")]
    pub load1: f64,
    #[serde(rename = "load5")]
    pub load5: f64,
    #[serde(rename = "load15")]
    pub load15: f64,
}
