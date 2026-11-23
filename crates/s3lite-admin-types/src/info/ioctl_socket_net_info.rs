use crate::info::collectors_kauditd_running::ETHTOOL_GCHANNELS;
use crate::info::collectors_kauditd_running::ETHTOOL_GDRVINFO;
use crate::info::collectors_kauditd_running::ETHTOOL_GRINGPARAM;
use crate::info::collectors_kauditd_running::Ethtool;
use crate::info::collectors_kauditd_running::EthtoolChannels;
use crate::info::collectors_kauditd_running::EthtoolDrvinfo;
use crate::info::collectors_kauditd_running::EthtoolRing;
use crate::info::collectors_kauditd_running::IoctlSocket;
use crate::info::collectors_kauditd_running::cstr;
use crate::info::collectors_kauditd_running::ethtool_ioctl;
use std::io;

use crate::info::collectors::{go_errno_text, Res};
use crate::info::sys_config_procinfo::{NetInfo, NetSettings};
// the unit tests of the collectors (`collectors_tests.rs`, a child of this module) name these through `use super::*`
#[cfg(test)]
use crate::info::collectors::{get_cpu_freq_stats, get_sys_config, get_sys_services, SRV_NOT_INSTALLED, SRV_SE_LINUX, SYS_ERR_AUDIT_ENABLED, SYS_ERR_UPDATEDB_INSTALLED};
#[cfg(test)]
use crate::info::collectors_kauditd_running::{get_partitions, get_sys_errors};
#[cfg(test)]
use crate::info::sys_config::{CPUFreqStats, Partition};
#[cfg(test)]
use crate::info::sys_config_procinfo::get_cp_us;
impl Ethtool for IoctlSocket {
    fn drvinfo(&self, iface: &str) -> Res<EthtoolDrvinfo> {
        let mut di: EthtoolDrvinfo = unsafe { std::mem::zeroed() };
        di.cmd = ETHTOOL_GDRVINFO;
        ethtool_ioctl(self.0, iface, &mut di)?;
        Ok(di)
    }

    fn ring(&self, iface: &str) -> Res<EthtoolRing> {
        let mut ring = EthtoolRing { cmd: ETHTOOL_GRINGPARAM, ..Default::default() };
        ethtool_ioctl(self.0, iface, &mut ring).and(Ok(ring))
    }

    fn channels(&self, iface: &str) -> Res<EthtoolChannels> {
        let mut ch = EthtoolChannels { cmd: ETHTOOL_GCHANNELS, ..Default::default() };
        ethtool_ioctl(self.0, iface, &mut ch).and(Ok(ch))
    }
}

/// GetNetInfo returns information of the given network interface
pub fn get_net_info(address: &str, iface: &str) -> NetInfo {
    net_info(address, iface, &mut || unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) })
}

/// GetNetInfo with the socket opener of the ioctls injected (a negative descriptor is a failure).
fn net_info(address: &str, iface: &str, open_socket: &mut dyn FnMut() -> i32) -> NetInfo {
    let mut ni = NetInfo::default();
    ni.node_common.addr = address.to_string();
    ni.interface = iface.to_string();
    let fd = open_socket();
    if fd < 0 {
        ni.node_common.error = go_errno_text(&io::Error::last_os_error());
        return ni;
    }
    fill_net_info(&IoctlSocket(fd), iface, &mut ni);
    unsafe { libc::close(fd) };
    ni
}

fn fill_net_info(et: &dyn Ethtool, iface: &str, ni: &mut NetInfo) {
    let di = match et.drvinfo(iface) {
        Ok(di) => di,
        Err(error) => {
            ni.node_common.error = format!("Error getting driver info for {iface}: {error}");
            return;
        }
    };
    ni.driver = cstr(&di.driver);
    ni.firmware_version = cstr(&di.fw_version);
    let ring = match et.ring(iface) {
        Ok(ring) => ring,
        Err(error) => {
            ni.node_common.error = format!("Error getting ring parameters for {iface}: {error}");
            return;
        }
    };
    let mut settings = NetSettings {
        rx_max_pending: ring.rx_max_pending,
        tx_max_pending: ring.tx_max_pending,
        rx_pending: ring.rx_pending,
        tx_pending: ring.tx_pending,
        ..Default::default()
    };
    let ch = et.channels(iface).unwrap_or_else(|error| {
        ni.node_common.error = format!("Error getting channels for {iface}: {error}");
        EthtoolChannels::default()
    });
    settings.combined_count = ch.combined_count;
    settings.max_combined = ch.max_combined;
    ni.settings = Some(settings);
}

#[cfg(test)]
#[path = "collectors_tests.rs"]
mod tests;
