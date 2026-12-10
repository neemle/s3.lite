use crate::info::collectors::{Res, wire_errno_text};
use std::io;

const SIOCETHTOOL: libc::c_ulong = 0x8946;
pub(crate) const ETHTOOL_GDRVINFO: u32 = 0x03;
pub(crate) const ETHTOOL_GRINGPARAM: u32 = 0x10;
pub(crate) const ETHTOOL_GCHANNELS: u32 = 0x3c;

#[repr(C)]
pub(crate) struct EthtoolDrvinfo {
    pub(crate) cmd: u32,
    pub(crate) driver: [u8; 32],
    version: [u8; 32],
    pub(crate) fw_version: [u8; 32],
    bus_info: [u8; 32],
    erom_version: [u8; 32],
    reserved1: [u8; 12],
    n_priv_flags: u32,
    n_stats: u32,
    testinfo_len: u32,
    eedump_len: u32,
    regdump_len: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct EthtoolRing {
    pub(crate) cmd: u32,
    pub(crate) rx_max_pending: u32,
    pub(crate) rx_mini_max_pending: u32,
    pub(crate) rx_jumbo_max_pending: u32,
    pub(crate) tx_max_pending: u32,
    pub(crate) rx_pending: u32,
    pub(crate) rx_mini_pending: u32,
    pub(crate) rx_jumbo_pending: u32,
    pub(crate) tx_pending: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct EthtoolChannels {
    pub(crate) cmd: u32,
    pub(crate) max_rx: u32,
    pub(crate) max_tx: u32,
    pub(crate) max_other: u32,
    pub(crate) max_combined: u32,
    pub(crate) rx_count: u32,
    pub(crate) tx_count: u32,
    pub(crate) other_count: u32,
    pub(crate) combined_count: u32,
}

#[repr(C)]
pub(in crate::info) struct Ifreq {
    name: [u8; 16],
    data: *mut libc::c_void,
    pad: [u8; 16],
}

pub(in crate::info) fn syscall_result(result: i32, last_error: fn() -> io::Error) -> io::Result<i32> {
    if result < 0 {
        return Err(last_error());
    }
    Ok(result)
}

pub(in crate::info) fn raw_ethtool_ioctl(fd: i32, request: &mut Ifreq) -> io::Result<()> {
    syscall_result(unsafe { libc::ioctl(fd, SIOCETHTOOL, request as *mut Ifreq) }, io::Error::last_os_error).map(|_| ())
}

pub(crate) fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// The three ethtool queries of the collector: ioctls on a socket in production, canned answers in the tests.
pub(crate) trait Ethtool {
    fn drvinfo(&self, iface: &str) -> Res<EthtoolDrvinfo>;
    fn ring(&self, iface: &str) -> Res<EthtoolRing>;
    fn channels(&self, iface: &str) -> Res<EthtoolChannels>;
}

/// An AF_INET datagram socket the ethtool ioctls are issued on.
pub(crate) struct IoctlSocket {
    fd: i32,
    invoke: EthtoolIoctl,
}

pub(in crate::info) type EthtoolIoctl = fn(i32, &mut Ifreq) -> io::Result<()>;

impl IoctlSocket {
    pub(in crate::info) fn new(fd: i32, invoke: EthtoolIoctl) -> Self {
        Self { fd, invoke }
    }

    pub(in crate::info) fn ethtool_ioctl<T>(&self, iface: &str, request: &mut T) -> Res<()> {
        let mut ifr = Ifreq { name: [0; 16], data: std::ptr::from_mut(request).cast(), pad: [0; 16] };
        if iface.len() >= ifr.name.len() {
            return Err("name too long".to_string());
        }
        ifr.name[..iface.len()].copy_from_slice(iface.as_bytes());
        (self.invoke)(self.fd, &mut ifr).map_err(|error| wire_errno_text(&error))
    }
}

#[cfg(test)]
#[path = "../ethtool_ioctl_tests.rs"]
mod ethtool_ioctl_tests;
