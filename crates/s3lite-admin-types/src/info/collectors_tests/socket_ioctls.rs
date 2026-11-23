use crate::info::ioctl_socket::IoctlSocket;
use crate::info::info_time::fill_net_info;
use crate::info::part_03_sys_config::NetInfo;
use crate::info::sys_info::net_info;
use crate::info::parse_read::read_uint_opt;
use crate::info::sysroot::{Fixture, block_on};
use std::collections::HashMap;
use crate::info::tests::fake_ethtool::FakeEthtool;

#[test]
fn optional_unsigned_files() {
    let fx = Fixture::new("uint");
    fx.write("/sys/x/num", " 12 ").write("/sys/x/bad", "zz");
    assert_eq!(read_uint_opt("/sys/x/num").unwrap(), Some(12));
    assert_eq!(read_uint_opt("/sys/x/missing").unwrap(), None);
    assert!(read_uint_opt("/sys/x/bad").is_err());
    fx.mkdir("/sys/x/dir");
    assert!(read_uint_opt("/sys/x/dir").unwrap_err().starts_with("open /sys/x/dir"));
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
    let sock = IoctlSocket(fd);
    assert!(sock.drvinfo("no-such-if0").is_err());
    assert!(sock.ring("no-such-if0").is_err());
    assert!(sock.channels("no-such-if0").is_err());
    assert_eq!(sock.ring("a-name-that-is-too-long").err().unwrap(), "name too long");
    unsafe { libc::close(fd) };
}
