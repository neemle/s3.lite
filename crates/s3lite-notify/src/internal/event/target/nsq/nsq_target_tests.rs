use super::super::{NSQArgs, new_nsq_target};
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use std::sync::Arc;

#[test]
fn sending_to_nsq_before_connecting_reports_not_connected() {
    let args = NSQArgs {
        enable: true,
        nsqd_address: parse_host("nsq.example:4150").unwrap(),
        topic: "objects".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let target = new_nsq_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();

    let error = target.send(event::Event::default()).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}
