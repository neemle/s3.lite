// Wire shapes of the CPU realtime metrics (the field names of the former gopsutil cpu.TimesStat and load.AvgStat).
use crate::prelude::*;

/// TimesStat contains the amounts of time the CPU has spent performing different kinds of work (seconds).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TimesStat {
    #[serde(rename = "cpu")]
    pub CPU: String,
    #[serde(rename = "user")]
    pub User: f64,
    #[serde(rename = "system")]
    pub System: f64,
    #[serde(rename = "idle")]
    pub Idle: f64,
    #[serde(rename = "nice")]
    pub Nice: f64,
    #[serde(rename = "iowait")]
    pub Iowait: f64,
    #[serde(rename = "irq")]
    pub Irq: f64,
    #[serde(rename = "softirq")]
    pub Softirq: f64,
    #[serde(rename = "steal")]
    pub Steal: f64,
    #[serde(rename = "guest")]
    pub Guest: f64,
    #[serde(rename = "guestNice")]
    pub GuestNice: f64,
}

impl TimesStat {
    /// Total returns the total number of seconds in a CPUTimesStat.
    pub fn Total(&self) -> f64 {
        self.User + self.System + self.Nice + self.Iowait + self.Irq + self.Softirq + self.Steal
    }
}

/// AvgStat contains the load averages.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AvgStat {
    #[serde(rename = "load1")]
    pub Load1: f64,
    #[serde(rename = "load5")]
    pub Load5: f64,
    #[serde(rename = "load15")]
    pub Load15: f64,
}
