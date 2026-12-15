use super::MQTTArgs;
use crate::pkg::net::parse_url;

#[test]
fn enabled_mqtt_targets_reject_qos_values_outside_the_protocol_range() {
    let mut args = MQTTArgs {
        enable: true,
        broker: parse_url("tcp://mqtt.example:1883").unwrap(),
        topic: "objects".into(),
        qo_s: 3,
        ..Default::default()
    };

    let error = args.ensure_valid().unwrap_err();
    assert_eq!(error.to_string(), "qos must be 0, 1, or 2");

    for qos in 0..=2 {
        args.qo_s = qos;
        assert!(args.ensure_valid().is_ok(), "qos {qos}");
    }
}

#[test]
fn an_enabled_mqtt_target_rejects_a_broker_address_that_does_not_parse() {
    let args = MQTTArgs {
        enable: true,
        broker: crate::pkg::net::URL { scheme: "tcp".to_string(), host: "[::1".to_string(), ..Default::default() },
        ..Default::default()
    };

    assert!(args.ensure_valid().is_err());
}
