//! What a target refuses before it has a connection and after it was closed, the same for every kind that is checked.
use crate::common::{clean, dead_addr, ev, is_not_connected, TempDir};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, AMQPArgs, ElasticsearchArgs, MQTTArgs, NATSArgs, NSQArgs, WebhookArgs};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn refused<T>(outcome: anyhow::Result<T>, operation: &str) {
    let error = outcome.err().unwrap_or_else(|| panic!("{operation} is accepted"));
    assert!(is_not_connected(&error), "{operation}: {error}");
}

/// A closed target without a queue refuses every operation.
macro_rules! closed_target_refuses_everything {
    ($target:expr) => {{
        let target = $target;
        target.close().unwrap();
        refused(target.init(), "init");
        refused(target.is_active(), "is_active");
        refused(target.check_active(), "check_active");
        refused(target.save(ev("photos", "cat.png")), "save");
    }};
}

fn webhook(queue_dir: &str) -> Arc<target::WebhookTarget> {
    let endpoint = xnet::parse_httpurl(&format!("http://{}/hook", dead_addr())).unwrap();
    let args = WebhookArgs { enable: true, endpoint, queue_dir: queue_dir.to_string(), ..Default::default() };
    target::new_webhook_target(CancellationToken::new(), "closed", args, quiet(), None).unwrap()
}

fn amqp(queue_dir: &str) -> Arc<target::AMQPTarget> {
    let url = format!("amqp://{}/", dead_addr());
    let args = AMQPArgs { enable: true, url, exchange_type: "direct".to_string(), queue_dir: queue_dir.to_string(), ..Default::default() };
    target::new_amqp_target("closed", args, quiet()).unwrap()
}

fn elasticsearch() -> Arc<target::ElasticsearchTarget> {
    let url = xnet::parse_url(&format!("http://{}", dead_addr())).unwrap();
    let args = ElasticsearchArgs { enable: true, format: "access".to_string(), url, index: "events".to_string(), ..Default::default() };
    target::new_elasticsearch_target("closed", args, quiet()).unwrap()
}

fn mqtt(queue_dir: &str) -> Arc<target::MQTTTarget> {
    let broker = xnet::parse_url(&format!("tcp://{}", dead_addr())).unwrap();
    let args = MQTTArgs { enable: true, broker, topic: "events".to_string(), qo_s: 1, queue_dir: queue_dir.to_string(), ..Default::default() };
    target::new_mqtt_target("closed", args, quiet()).unwrap()
}

fn nats() -> Arc<target::NATSTarget> {
    let address = xnet::parse_host(&dead_addr()).unwrap();
    target::new_nats_target("closed", NATSArgs { enable: true, address, subject: "events".to_string(), ..Default::default() }, quiet()).unwrap()
}

fn nsq() -> Arc<target::NSQTarget> {
    let nsqd_address = xnet::parse_host(&dead_addr()).unwrap();
    target::new_nsq_target("closed", NSQArgs { enable: true, nsqd_address, topic: "events".to_string(), ..Default::default() }, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_never_connected_refuses_to_send() {
    let _e = clean();
    refused(webhook("").send(ev("photos", "cat.png")), "webhook send");
    refused(elasticsearch().send(ev("photos", "cat.png")), "elasticsearch send");
    refused(mqtt("").send(ev("photos", "cat.png")), "mqtt send");
    refused(nats().send(ev("photos", "cat.png")), "nats send");
    refused(nsq().send(ev("photos", "cat.png")), "nsq send");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_target_refuses_every_operation() {
    let _e = clean();
    closed_target_refuses_everything!(webhook(""));
    closed_target_refuses_everything!(amqp(""));
    closed_target_refuses_everything!(elasticsearch());
    closed_target_refuses_everything!(mqtt(""));
    closed_target_refuses_everything!(nats());
    closed_target_refuses_everything!(nsq());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_target_sends_nothing_that_is_handed_to_it() {
    let _e = clean();
    let webhook = webhook("");
    webhook.close().unwrap();
    refused(webhook.send(ev("photos", "cat.png")), "webhook send");
    let elasticsearch = elasticsearch();
    elasticsearch.close().unwrap();
    refused(elasticsearch.send(ev("photos", "cat.png")), "elasticsearch send");
    let mqtt = mqtt("");
    mqtt.close().unwrap();
    refused(mqtt.send(ev("photos", "cat.png")), "mqtt send");
    let nats = nats();
    nats.close().unwrap();
    refused(nats.send(ev("photos", "cat.png")), "nats send");
    let nsq = nsq();
    nsq.close().unwrap();
    refused(nsq.send(ev("photos", "cat.png")), "nsq send");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_target_takes_no_more_events_into_its_queue() {
    let _e = clean();
    let directory = TempDir::new("closed-queue");
    let amqp = amqp(&directory.path());
    amqp.close().unwrap();
    refused(amqp.save(ev("photos", "cat.png")), "amqp save");
    let mqtt = mqtt(&directory.path());
    mqtt.close().unwrap();
    refused(mqtt.save(ev("photos", "cat.png")), "mqtt save");
    assert_eq!(amqp.store().unwrap().length() + mqtt.store().unwrap().length(), 0);
}
