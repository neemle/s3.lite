use super::{NATSArgs, new_nats_target};
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use std::sync::Arc;

#[test]
fn directly_sending_an_event_before_connecting_returns_not_connected() {
    let args = NATSArgs {
        enable: true,
        address: parse_host("broker.example:4222").unwrap(),
        subject: "objects.created".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let target = new_nats_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    let mut event = event::Event {
        event_name: event::parse_name("s3:ObjectCreated:Put").unwrap(),
        ..Default::default()
    };
    event.s3.bucket.name = "archive".into();
    event.s3.object.key = "daily/report".into();

    let error = target.send(event).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}
