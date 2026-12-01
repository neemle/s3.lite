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

#[test]
fn network_totals_add_receive_and_transmit_counters_without_replacing_the_label() {
    let mut total = NetDevLine {
        name: "all".into(),
        rx_bytes: 1024,
        rx_packets: 2,
        tx_bytes: 512,
        tx_packets: 1,
        ..Default::default()
    };
    let interface = NetDevLine {
        name: "eth1".into(),
        rx_bytes: 2560,
        rx_packets: 5,
        rx_errors: 1,
        rx_dropped: 2,
        rx_fifo: 3,
        rx_frame: 4,
        rx_compressed: 5,
        rx_multicast: 6,
        tx_bytes: 7680,
        tx_packets: 8,
        tx_errors: 7,
        tx_dropped: 8,
        tx_fifo: 9,
        tx_collisions: 10,
        tx_carrier: 11,
        tx_compressed: 12,
    };
    total.add(&interface);
    assert_eq!(
        total,
        NetDevLine {
            name: "all".into(),
            rx_bytes: 3584,
            rx_packets: 7,
            tx_bytes: 8192,
            tx_packets: 9,
            ..interface
        }
    );
}

#[test]
fn procfs_reports_the_loopback_interface_for_this_linux_process() {
    assert_eq!(get_interface_net_stats("lo").unwrap().name, "lo");
}
