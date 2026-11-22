//! PORT OF go-src/cmd/metrics-v3-system-cpu.go (86 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::SYS_CPU_AVG_IDLE;
use s3lite_service_core::cmd::SYS_CPU_AVG_IO_WAIT;
use s3lite_service_core::cmd::SYS_CPU_LOAD;
use s3lite_service_core::cmd::SYS_CPU_LOAD_PERC;
use s3lite_service_core::cmd::SYS_CPU_NICE;
use s3lite_service_core::cmd::SYS_CPU_STEAL;
use s3lite_service_core::cmd::SYS_CPU_SYSTEM;
use s3lite_service_core::cmd::SYS_CPU_USER;
use s3lite_service_core::cmd::new_gauge_md;
use std::sync::LazyLock;


pub(crate) static SYS_CPU_AVG_IDLE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_AVG_IDLE, "Average CPU idle time", &[]));
pub(crate) static SYS_CPU_AVG_IO_WAIT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_AVG_IO_WAIT, "Average CPU IOWait time", &[]));
pub(crate) static SYS_CPU_LOAD_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_LOAD, "CPU load average 1min", &[]));
pub(crate) static SYS_CPU_LOAD_PERC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_LOAD_PERC, "CPU load average 1min (percentage)", &[]));
pub(crate) static SYS_CPU_NICE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_NICE, "CPU nice time", &[]));
pub(crate) static SYS_CPU_STEAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_STEAL, "CPU steal time", &[]));
pub(crate) static SYS_CPU_SYSTEM_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_SYSTEM, "CPU system time", &[]));
pub(crate) static SYS_CPU_USER_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_USER, "CPU user time", &[]));


