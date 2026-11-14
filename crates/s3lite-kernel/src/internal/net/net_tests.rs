use super::*;

#[cfg(target_os = "linux")]
#[test]
fn a_failed_procfs_read_is_reported_and_a_known_interface_is_picked() {
    let e = netStatsOf(Err(procfs::ProcError::Other("proc is gone".into())), "eth0").unwrap_err();
    assert!(e.to_string().contains("proc is gone"), "{e}");
    let mut devs = std::collections::HashMap::new();
    let st = procfs::net::DeviceStatus {
        name: "eth0".into(),
        recv_bytes: 7,
        recv_packets: 0,
        recv_errs: 0,
        recv_drop: 0,
        recv_fifo: 0,
        recv_frame: 0,
        recv_compressed: 0,
        recv_multicast: 0,
        sent_bytes: 9,
        sent_packets: 0,
        sent_errs: 0,
        sent_drop: 0,
        sent_fifo: 0,
        sent_colls: 0,
        sent_carrier: 0,
        sent_compressed: 0,
    };
    devs.insert("eth0".to_string(), st);
    let l = netStatsOf(Ok(devs.clone()), "eth0").unwrap();
    assert_eq!((l.Name.as_str(), l.RxBytes, l.TxBytes), ("eth0", 7, 9));
    assert_eq!(netStatsOf(Ok(devs), "wlan0").unwrap_err().to_string(), "wlan0 interface not found");
}
