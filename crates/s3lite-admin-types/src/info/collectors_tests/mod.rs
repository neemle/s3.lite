//! Unit tests of the collectors of part 05 against fixture trees of /proc, /sys and /etc.

mod constants;
mod cpufreq_system;
mod socket_ioctls;
mod fake_ethtool;

use constants::{CPUINFO, FREQ_FILES};
use fake_ethtool::{FakeEthtool};
