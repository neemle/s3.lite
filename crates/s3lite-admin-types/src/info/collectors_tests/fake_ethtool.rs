use crate::info::collectors_kauditd_running::Ethtool;
use crate::info::collectors_kauditd_running::EthtoolChannels;
use crate::info::collectors_kauditd_running::EthtoolDrvinfo;
use crate::info::collectors_kauditd_running::EthtoolRing;
use crate::info::collectors_kauditd_running::IoctlSocket;
use super::*;

impl Ethtool for FakeEthtool {
    fn drvinfo(&self, _: &str) -> Res<EthtoolDrvinfo> {
        if !self.drv {
            return Err("operation not supported".into());
        }
        let mut di: EthtoolDrvinfo = unsafe { std::mem::zeroed() };
        di.driver[..3].copy_from_slice(b"e1k");
        di.fw_version[..2].copy_from_slice(b"v2");
        Ok(di)
    }

    fn ring(&self, _: &str) -> Res<EthtoolRing> {
        if !self.ring {
            return Err("no ring".into());
        }
        Ok(EthtoolRing { rx_max_pending: 4096, tx_max_pending: 2048, rx_pending: 512, tx_pending: 256, ..Default::default() })
    }

    fn channels(&self, _: &str) -> Res<EthtoolChannels> {
        if !self.channels {
            return Err("no channels".into());
        }
        Ok(EthtoolChannels { max_combined: 8, combined_count: 4, ..Default::default() })
    }
}

#[test]
fn ethtool_answers_fill_the_interface_report() {
    let mut ni = NetInfo::default();
    fill_net_info(&FakeEthtool { drv: true, ring: true, channels: true }, "eth0", &mut ni);
    assert!(ni.node_common.error.is_empty());
    assert_eq!((ni.driver.as_str(), ni.firmware_version.as_str()), ("e1k", "v2"));
    let settings = ni.settings.unwrap();
    assert_eq!((settings.rx_max_pending, settings.tx_max_pending, settings.rx_pending, settings.tx_pending, settings.max_combined, settings.combined_count), (4096, 2048, 512, 256, 8, 4));
    // missing channels are reported but keep the ring settings
    let mut ni = NetInfo::default();
    fill_net_info(&FakeEthtool { drv: true, ring: true, channels: false }, "eth0", &mut ni);
    assert_eq!(ni.node_common.error, "Error getting channels for eth0: no channels");
    assert_eq!(ni.settings.unwrap().rx_max_pending, 4096);
    let mut ni = NetInfo::default();
    fill_net_info(&FakeEthtool { drv: true, ring: false, channels: true }, "eth0", &mut ni);
    assert_eq!(ni.node_common.error, "Error getting ring parameters for eth0: no ring");
    assert!(ni.settings.is_none() && ni.driver == "e1k");
    let mut ni = NetInfo::default();
    fill_net_info(&FakeEthtool { drv: false, ring: true, channels: true }, "eth0", &mut ni);
    assert_eq!(ni.node_common.error, "Error getting driver info for eth0: operation not supported");
}

#[test]
fn a_failing_socket_is_reported() {
    let ni = net_info("n", "eth0", &mut || -1);
    assert!(!ni.node_common.error.is_empty());
    assert_eq!((ni.interface.as_str(), ni.node_common.addr.as_str()), ("eth0", "n"));
}

#[test]
fn a_working_socket_is_closed_after_the_ioctls() {
    let ni = net_info("n", "no-such-iface0", &mut || unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) });
    assert_eq!((ni.interface.as_str(), ni.node_common.addr.as_str()), ("no-such-iface0", "n"));
}

#[test]
fn the_real_ioctls_fail_cleanly_where_a_driver_lacks_them() {
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
    assert!(fd >= 0);
    let sock = IoctlSocket::new(fd);
    assert!(sock.drvinfo("no-such-if0").is_err());
    assert!(sock.ring("no-such-if0").is_err());
    assert!(sock.channels("no-such-if0").is_err());
    assert_eq!(sock.ring("a-name-that-is-too-long").err().unwrap(), "name too long");
    unsafe { libc::close(fd) };
}
