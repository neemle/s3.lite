use crate::info::collectors_kauditd_running::ETHTOOL_GCHANNELS;
use crate::info::collectors_kauditd_running::ETHTOOL_GDRVINFO;
use crate::info::collectors_kauditd_running::ETHTOOL_GRINGPARAM;
use crate::info::collectors_kauditd_running::Ethtool;
use crate::info::collectors_kauditd_running::EthtoolChannels;
use crate::info::collectors_kauditd_running::EthtoolDrvinfo;
use crate::info::collectors_kauditd_running::EthtoolIoctl;
use crate::info::collectors_kauditd_running::EthtoolRing;
use crate::info::collectors_kauditd_running::IoctlSocket;
use crate::info::collectors_kauditd_running::cstr;
use crate::info::collectors_kauditd_running::raw_ethtool_ioctl;
use crate::info::collectors_kauditd_running::syscall_result;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use crate::info::collectors::{wire_errno_text, Res};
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
        self.ethtool_ioctl(iface, &mut di)?;
        Ok(di)
    }

    fn ring(&self, iface: &str) -> Res<EthtoolRing> {
        let mut ring = EthtoolRing { cmd: ETHTOOL_GRINGPARAM, ..Default::default() };
        self.ethtool_ioctl(iface, &mut ring).and(Ok(ring))
    }

    fn channels(&self, iface: &str) -> Res<EthtoolChannels> {
        let mut ch = EthtoolChannels { cmd: ETHTOOL_GCHANNELS, ..Default::default() };
        self.ethtool_ioctl(iface, &mut ch).and(Ok(ch))
    }
}

/// GetNetInfo returns information of the given network interface
pub fn get_net_info(address: &str, iface: &str) -> NetInfo {
    net_info_on_socket(address, iface, open_ethtool_socket(), raw_ethtool_ioctl)
}

fn open_ethtool_socket() -> io::Result<OwnedFd> {
    let fd = syscall_result(unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) }, io::Error::last_os_error)?;
    // A successful socket call transfers ownership of a new descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn net_info_on_socket(address: &str, iface: &str, socket: io::Result<OwnedFd>, invoke: EthtoolIoctl) -> NetInfo {
    match socket {
        Ok(socket) => net_info(address, iface, Ok(&IoctlSocket::new(socket.as_raw_fd(), invoke))),
        Err(error) => net_info(address, iface, Err(error)),
    }
}

/// Fill the report from an ethtool socket or its opening error.
fn net_info(address: &str, iface: &str, ethtool: io::Result<&dyn Ethtool>) -> NetInfo {
    let mut ni = NetInfo::default();
    ni.node_common.addr = address.to_string();
    ni.interface = iface.to_string();
    match ethtool {
        Ok(ethtool) => fill_net_info(ethtool, iface, &mut ni),
        Err(error) => ni.node_common.error = wire_errno_text(&error),
    }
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
