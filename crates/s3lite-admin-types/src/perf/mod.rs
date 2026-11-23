#![warn(unused_must_use)]

pub(crate) mod dur_ns;
mod timings;
mod time_durations;
mod sorted_durations;
mod speed_test_stat_server;
mod speed_test_stats;
mod nil_when;
mod speed_test_result;
mod drive_speed_test_opts;
mod drive_perf;
mod drive_speed_test_result;
mod netperf_node_result;
mod netperf_result;
mod site_net_perf_node_result;
mod site_net_perf_result;

pub use timings::Timings;
pub use time_durations::TimeDurations;
pub use speed_test_stat_server::SpeedTestStatServer;
pub use speed_test_stats::SpeedTestStats;
pub use speed_test_result::SpeedTestResult;
pub use drive_speed_test_opts::DriveSpeedTestOpts;
pub use drive_perf::DrivePerf;
pub use drive_speed_test_result::DriveSpeedTestResult;
pub use netperf_node_result::NetperfNodeResult;
pub use netperf_result::NetperfResult;
pub use site_net_perf_node_result::SiteNetPerfNodeResult;
pub use site_net_perf_result::SiteNetPerfResult;

use sorted_durations::{SortedDurations};
