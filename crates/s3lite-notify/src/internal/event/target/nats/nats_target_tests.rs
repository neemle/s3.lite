use super::super::new_nats_target;
use super::{NATSArgs, NATSTarget};
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use std::io;
use std::sync::Arc;

#[test]
fn directly_sending_an_event_before_connecting_returns_not_connected() {
    let args = args();
    args.ensure_valid().unwrap();
    let target = new_nats_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();

    let error = target.send(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn the_first_save_reports_a_refused_nats_connection_as_offline() {
    let mut target = NATSTarget::new("archive", args(), Arc::new(|_, _, _, _| {}), None);
    target.dial = Arc::new(|_, address| {
        assert_eq!(address, "broker.example:4222");
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });

    let error = target.save(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn configured_nats_ping_interval_reaches_the_sdk_options() {
    // ConnectOptions exposes its timer setting through Debug, without opening a connection.
    let mut nats_args = args();
    nats_args.ping_interval = 25_000_000_000;
    let options = nats_args.connect_options().unwrap();

    assert!(format!("{options:?}").contains(r#""ping_interval": 25s"#));
}

fn args() -> NATSArgs {
    NATSArgs {
        enable: true,
        address: parse_host("broker.example:4222").unwrap(),
        subject: "objects.created".into(),
        ..Default::default()
    }
}

fn created_event() -> event::Event {
    let mut event = event::Event {
        event_name: event::parse_name("s3:ObjectCreated:Put").unwrap(),
        ..Default::default()
    };
    event.s3.bucket.name = "archive".into();
    event.s3.object.key = "daily/report".into();

    event
}
