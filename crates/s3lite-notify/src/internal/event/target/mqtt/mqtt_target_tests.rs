use super::super::{MQTTArgs, new_mqtt_target};
use super::MQTTTarget;
use crate::internal::{event, store};
use crate::pkg::net::parse_url;
use std::sync::Arc;

fn target_without_connection() -> Arc<MQTTTarget> {
    let args = MQTTArgs {
        enable: true,
        broker: parse_url("tcp://mqtt.example:1883").unwrap(),
        topic: "objects".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    new_mqtt_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap()
}

#[test]
fn mqtt_send_before_connecting_reports_not_connected() {
    let target = target_without_connection();

    let error = target.send(event::Event::default()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn mqtt_connection_check_before_connecting_reports_not_connected() {
    let target = target_without_connection();

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}
