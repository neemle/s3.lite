//! Settings of an MQTT target that are out of range.
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::MQTTArgs;
use std::time::Duration;

fn args(qos: u8, keep_alive: Duration) -> MQTTArgs {
    let broker = xnet::parse_url("tcp://broker.test:1883").unwrap();
    MQTTArgs { enable: true, broker, topic: "events".to_string(), qo_s: qos, keep_alive, ..Default::default() }
}

#[test]
fn a_qos_above_two_and_a_keep_alive_out_of_range_are_refused() {
    args(2, Duration::ZERO).ensure_valid().unwrap();
    args(0, Duration::from_secs(65_535)).ensure_valid().unwrap();
    assert_eq!(args(3, Duration::ZERO).ensure_valid().unwrap_err().to_string(), "qos must be 0, 1, or 2");
    for keep_alive in [Duration::from_millis(500), Duration::from_secs(65_536)] {
        let error = args(1, keep_alive).ensure_valid().unwrap_err().to_string();
        assert_eq!(error, "keepAliveInterval must be zero or between 1 and 65535 seconds", "{keep_alive:?}");
    }
}
