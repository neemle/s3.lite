use super::{
    DynTarget, new_amqp_target, new_elasticsearch_target, new_kafka_target, new_mqtt_target, new_my_sql_target,
    new_nats_target, new_nsq_target, new_postgre_sql_target, new_redis_target,
};
use crate::internal::event::target;
use crate::internal::{event, store};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

// The `impl_event_target!` blocks of this module are the only place where the inherent API of a target becomes the
// trait the target list drives. A target without a queueDir and without a reachable server must answer every call of
// that trait with an error, must not report itself active, and must keep its queue store empty.
fn record() -> event::Event {
    let mut record = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    record.s3.bucket.name = "reports".into();
    record.s3.object.key = "weekly%20archive.csv".into();
    record
}

fn assert_offline(target: DynTarget, name: &str) {
    assert_eq!(target.id().string(), name);
    assert!(target.store().is_none(), "`{name}` has no queue store without a queueDir");

    let failure = target.save(record()).unwrap_err();
    assert!(!failure.to_string().is_empty(), "`{name}` refused to save without naming a reason");
    assert!(target.is_active().is_err(), "`{name}` is not active without a server");
    let failure = target.send_from_store(store::Key::default()).unwrap_err();
    assert!(!failure.to_string().is_empty(), "`{name}` refused to replay without naming a reason");

    target.close().unwrap();
    assert!(target.is_active().is_err(), "`{name}` stays inactive once closed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_notification_target_answers_the_event_api_while_offline() {
    let quiet: crate::internal::logger::LogOnce = Arc::new(|_, _, _, _| {});

    #[cfg(feature = "amqp")]
    assert_offline(new_amqp_target("archive", target::AMQPArgs::default()).unwrap(), "archive:amqp");
    #[cfg(feature = "elasticsearch")]
    assert_offline(new_elasticsearch_target("archive", target::ElasticsearchArgs::default()).unwrap(), "archive:elasticsearch");
    #[cfg(feature = "kafka")]
    assert_offline(new_kafka_target("archive", target::KafkaArgs::default()).unwrap(), "archive:kafka");
    #[cfg(feature = "mqtt")]
    assert_offline(new_mqtt_target("archive", target::MQTTArgs::default()).unwrap(), "archive:mqtt");
    #[cfg(feature = "mysql")]
    assert_offline(new_my_sql_target("archive", target::MySQLArgs::default()).unwrap(), "archive:mysql");
    #[cfg(feature = "nats")]
    assert_offline(new_nats_target("archive", target::NATSArgs::default()).unwrap(), "archive:nats");
    #[cfg(feature = "nsq")]
    assert_offline(new_nsq_target("archive", target::NSQArgs::default()).unwrap(), "archive:nsq");
    #[cfg(feature = "postgres")]
    assert_offline(new_postgre_sql_target("archive", target::PostgreSQLArgs::default()).unwrap(), "archive:postgresql");
    #[cfg(feature = "redis")]
    assert_offline(new_redis_target("archive", target::RedisArgs::default()).unwrap(), "archive:redis");

    let endpoint = crate::pkg::net::parse_httpurl("http://127.0.0.1:1/notifications").unwrap();
    let webhook = target::WebhookArgs { enable: true, endpoint, ..Default::default() };
    let webhook = target::new_webhook_target(CancellationToken::new(), "archive", webhook, quiet, None).unwrap();
    assert_offline(webhook, "archive:webhook");
}