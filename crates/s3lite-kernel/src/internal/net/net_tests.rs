use super::*;

#[test]
fn a_failed_procfs_read_is_reported_and_a_known_interface_is_picked() {
    let error = net_stats_of(Err(procfs::ProcError::Other("proc is gone".into())), "eth0").unwrap_err();
    assert!(error.to_string().contains("proc is gone"), "{error}");
    let mut devs = std::collections::HashMap::new();
    let state = procfs::net::DeviceStatus {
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
    devs.insert("eth0".to_string(), state);
    let stats = net_stats_of(Ok(devs.clone()), "eth0").unwrap();
    assert_eq!((stats.name.as_str(), stats.rx_bytes, stats.tx_bytes), ("eth0", 7, 9));
    assert_eq!(net_stats_of(Ok(devs), "wlan0").unwrap_err().to_string(), "wlan0 interface not found");
}
