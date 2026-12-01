use super::super::new_amqp_target;
use super::{AMQPArgs, event};
use lapin::types::{AMQPValue, FieldTable};
use std::sync::Arc;

#[test]
fn amqp_event_properties_expose_the_bucket_event_name_and_configured_delivery_mode() {
    let args = AMQPArgs {
        enable: true,
        url: "amqp://queue.example:5672/archive".into(),
        delivery_mode: 2,
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let target = new_amqp_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();

    let properties = target.publish_properties(&entry);

    let mut expected_headers = FieldTable::default();
    expected_headers.insert("minio-bucket".into(), AMQPValue::LongString("archive".into()));
    expected_headers.insert("minio-event".into(), AMQPValue::LongString("s3:ObjectCreated:Put".into()));
    assert_eq!(properties.headers().as_ref(), Some(&expected_headers));
    assert_eq!(properties.delivery_mode().as_ref(), Some(&2));
    assert_eq!(properties.content_type().as_ref().unwrap().as_str(), "application/json");
    assert_eq!(target.name(), "archive:amqp");
    assert!(target.store().is_none());
    target.close().unwrap();
    assert!(target.quit_ch.is_cancelled());
}
