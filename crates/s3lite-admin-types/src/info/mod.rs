#![warn(unused_must_use)]

// ---------------------------------------------------------------------------
// small helpers
// ---------------------------------------------------------------------------

/// A `Copy` string-valued enum (Go: `type X string` with constants).
macro_rules! static_str_newtype {
    ($name:ident, [$($known:expr_2021),*]) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub struct $name(pub &'static str);

        impl Default for $name {
            fn default() -> Self {
                $name("")
            }
        }

        impl $name {
            pub fn as_str(&self) -> &str {
                self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.0)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }
        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }
        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                self.0 == other.as_str()
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                $(
                    if text == $known {
                        return Ok($name($known));
                    }
                )*
                // unknown value: leak (dirty; the set of values is tiny in practice)
                Ok($name(Box::leak(text.into_boxed_str())))
            }
        }
    };
}

macro_rules! impl_node_info {
    ($t:ty) => {
        impl NodeInfo for $t {
            fn get_addr(&self) -> String {
                self.node_common.addr.clone()
            }
            fn set_addr(&mut self, address: &str) {
                self.node_common.addr = address.to_string();
            }
            fn set_error(&mut self, err: &str) {
                self.node_common.error = err.to_string();
            }
        }
    };
}

mod sysroot;
#[cfg(test)]
#[path = "os_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "collectors_tests/mod.rs"]
mod tests;
#[cfg(test)]
#[path = "proc_tests.rs"]
mod tests;

pub(crate) mod dur_ns;
mod dur_ns_vec;
mod zero_info;
mod parse_read;
mod sys_info;
mod info_time;
pub(crate) mod constants;
mod backend_type;
mod buckets;
mod objects;
mod versions;
mod delete_markers;
mod usage;
mod status;
mod logger;
mod audit;
mod ldap;
mod services;
mod backend_disks;
mod erasure_backend;
mod backend_info;
mod storage_info;
mod timed_action;
mod disk_metrics;
mod disk;
mod erasure_set_info;
mod mem_stats;
mod gc_stats;
mod server_properties;
mod info_message;
mod node_info;
mod node_common;
mod sys_errors;
mod sys_service;
mod sys_services;
mod time_info;
mod sys_config;
mod cpu;
mod cpu_freq_stats;
mod cp_us;
mod partition;
mod partitions;
mod host_info_stat;
mod temperature_stat;
mod os_info;
mod mem_info;
mod proc_info;
mod net_settings;
mod net_info;
mod kubernetes_info;
mod sys_health_info;
mod srv_config;
mod tls_cert;
mod tls_info;
mod server_info;
mod srv_info;
mod srv_health_info;
mod health_info;
mod cluster_info;
mod cluster_registration_info;
mod lock_entry;
mod lock_entries;
mod profiler_type_impls;
mod res;
mod mount_entry;
mod drive_hw;
mod ethtool_drvinfo;
mod ethtool_ring;
mod ethtool_channels;
mod ifreq;
mod ethtool;
mod ioctl_socket;
mod proc_times_stat;
mod io_counters_stat;
mod memory_info_stat;
mod memory_maps_stat;
mod num_ctx_switches_stat;
mod page_faults_stat;
mod process;

pub use zero_info::{get_cp_us, get_mem_info, get_os_info};
pub use parse_read::{get_cpu_freq_stats, get_sys_config, go_errno_text, go_io_err};
pub use sys_info::{get_net_info, get_partitions, get_sys_errors, get_sys_services};
pub use info_time::get_proc_info;
pub use constants::{
    ERASURE, ERASURE_TYPE, HEALTH_DATA_TYPE_SYS_CONFIG, HEALTH_DATA_TYPE_SYS_ERRORS,
    HEALTH_DATA_TYPE_SYS_NET, HEALTH_DATA_TYPE_SYS_SERVICES, HEALTH_INFO_VERSION,
    ITEM_INITIALIZING, ITEM_OFFLINE, ITEM_ONLINE, PROFILER_BLOCK, PROFILER_CPU, PROFILER_CPUIO,
    PROFILER_GOROUTINES, PROFILER_MEM, PROFILER_MUTEX, PROFILER_THREADS, PROFILER_TRACE,
    SRV_SE_LINUX, SYS_ERR_AUDIT_ENABLED, SYS_ERR_UPDATEDB_INSTALLED, UNKNOWN,
};
pub(crate) use constants::{FS_TYPE_MAP, HEALTH_INFO_VERSION3, SRV_NOT_INSTALLED};
pub use backend_type::BackendType;
pub use buckets::Buckets;
pub use objects::Objects;
pub use versions::Versions;
pub use delete_markers::DeleteMarkers;
pub use usage::Usage;
pub use status::Status;
pub use logger::Logger;
pub use audit::Audit;
pub use ldap::LDAP;
pub use services::Services;
pub use backend_disks::BackendDisks;
pub use erasure_backend::ErasureBackend;
pub use backend_info::BackendInfo;
pub use storage_info::StorageInfo;
pub use timed_action::TimedAction;
pub use disk_metrics::DiskMetrics;
pub use disk::Disk;
pub use erasure_set_info::ErasureSetInfo;
pub use mem_stats::MemStats;
pub use gc_stats::GCStats;
pub use server_properties::ServerProperties;
pub use info_message::InfoMessage;
pub use node_info::NodeInfo;
pub use node_common::NodeCommon;
pub use sys_errors::SysErrors;
pub use sys_service::SysService;
pub use sys_services::SysServices;
pub use time_info::TimeInfo;
pub use sys_config::SysConfig;
pub use cpu::CPU;
pub use cpu_freq_stats::CPUFreqStats;
pub use cp_us::CPUs;
pub use partition::Partition;
pub use partitions::Partitions;
pub use host_info_stat::HostInfoStat;
pub use temperature_stat::TemperatureStat;
pub use os_info::OSInfo;
pub use mem_info::MemInfo;
pub use proc_info::ProcInfo;
pub use net_settings::NetSettings;
pub use net_info::NetInfo;
pub use kubernetes_info::KubernetesInfo;
pub use sys_health_info::SysHealthInfo;
pub use srv_config::SrvConfig;
pub use tls_cert::TLSCert;
pub use tls_info::TLSInfo;
pub use server_info::ServerInfo;
pub use srv_info::SrvInfo;
pub use srv_health_info::SrvHealthInfo;
pub use health_info::HealthInfo;
pub use cluster_info::ClusterInfo;
pub use cluster_registration_info::ClusterRegistrationInfo;
pub use lock_entry::LockEntry;
pub use lock_entries::LockEntries;
pub use proc_times_stat::ProcTimesStat;
pub use io_counters_stat::IOCountersStat;
pub use memory_info_stat::MemoryInfoStat;
pub use memory_maps_stat::MemoryMapsStat;
pub use num_ctx_switches_stat::NumCtxSwitchesStat;
pub use page_faults_stat::PageFaultsStat;
pub use crate::logger::LogKind;
pub use crate::logger::LOG_KIND_ALL;
pub use crate::logger::LOG_KIND_APPLICATION;
pub use crate::logger::LOG_KIND_ERROR;
pub use crate::logger::LOG_KIND_EVENT;
pub use crate::logger::LOG_KIND_FATAL;
pub use crate::logger::LOG_KIND_INFO;
pub use crate::logger::LOG_KIND_SRV;
pub use crate::logger::LOG_KIND_WARNING;
pub use crate::logger::LogMask;
pub use crate::logger::LOG_MASK_ALL;
pub use crate::logger::LOG_MASK_APPLICATION;
pub use crate::logger::LOG_MASK_ERROR;
pub use crate::logger::LOG_MASK_EVENT;
pub use crate::logger::LOG_MASK_FATAL;
pub use crate::logger::LOG_MASK_INFO;
pub use crate::logger::LOG_MASK_SRV;
pub use crate::logger::LOG_MASK_WARNING;

use zero_info::{cpus, is_false, is_zero_f64, is_zero_i32, is_zero_i64, is_zero_isize, is_zero_u32, is_zero_u64};
use parse_read::{cgroup_memory_limit, parse_meminfo, read_text, read_trim};
use sys_info::{cstr, ethtool_ioctl};
use info_time::{cpu_percent_of, create_time_of, fill_net_info, memory_percent_of, page_size, parse_ids, stat_u64, status_name, times_of, user_name};
use constants::{CPUFREQ_COUNTERS, CPUFREQ_TEXTS, ETHTOOL_GCHANNELS, ETHTOOL_GDRVINFO, ETHTOOL_GRINGPARAM, SIOCETHTOOL, SYS_CPU};
use usage::{Usage};
use res::{Res};
use mount_entry::{MountEntry};
use drive_hw::{DriveHw};
use ethtool_drvinfo::{EthtoolDrvinfo};
use ethtool_ring::{EthtoolRing};
use ethtool_channels::{EthtoolChannels};
use ifreq::{Ifreq};
use ethtool::{Ethtool};
use ioctl_socket::{IoctlSocket};
use process::{Process};

use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;

// ---------------------------------------------------------------------------
// Item states
// ---------------------------------------------------------------------------

static_str_newtype!(ItemState, ["offline", "initializing", "online"]);

static_str_newtype!(BackendTypeName, ["FS", "Erasure"]);

impl_node_info!(SysErrors);

impl_node_info!(SysServices);

impl_node_info!(SysConfig);

impl_node_info!(CPUs);

impl_node_info!(Partitions);

impl_node_info!(OSInfo);

impl_node_info!(MemInfo);

impl_node_info!(ProcInfo);

impl_node_info!(NetInfo);

static_str_newtype!(ProfilerType, ["cpu", "cpuio", "mem", "block", "mutex", "trace", "threads", "goroutines"]);
