use super::{dial_amqp, AMQPArgs};
use serde_json::json;

// The legacy config.json form of an AMQP endpoint is an amqp091.URI object; every arm of its reconstruction decides
// what the target dials, so each arm is checked against the endpoint string the reference client would have
// produced.
fn legacy_endpoint(url: serde_json::Value) -> String {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["url"] = url;
    serde_json::from_value::<AMQPArgs>(legacy).unwrap().url
}

fn object(fields: serde_json::Value) -> serde_json::Value {
    let mut base = json!({ "Scheme": "amqp", "Host": "queue.example", "Port": 5672, "Username": "guest", "Password": "guest", "Vhost": "/" });
    for (field, value) in fields.as_object().unwrap() {
        base[field] = value.clone();
    }
    base
}

#[test]
fn a_legacy_amqp_object_without_a_scheme_never_becomes_an_endpoint() {
    let url = legacy_endpoint(object(json!({ "Scheme": "", "Host": "queue.example" })));

    assert_eq!(url, "", "a scheme-less object is not an AMQP endpoint");
}

#[test]
fn a_legacy_amqp_guest_user_with_a_real_password_keeps_both_of_them() {
    let url = legacy_endpoint(object(json!({ "Username": "guest", "Password": "fixture" })));

    assert_eq!(url, "amqp://guest:fixture@queue.example/");
}

#[test]
fn a_legacy_amqp_port_outside_the_tcp_range_is_left_out_of_the_endpoint() {
    for port in [0i64, 70000] {
        let url = legacy_endpoint(object(json!({ "Port": port })));

        assert_eq!(url, "amqp://queue.example/", "port {port} must not reach the endpoint");
    }
}

#[test]
fn a_legacy_amqp_object_without_a_virtual_host_uses_the_default_one() {
    let url = legacy_endpoint(object(json!({ "Vhost": "" })));

    assert_eq!(url, "amqp://queue.example/");
}

#[test]
fn an_amqp_endpoint_the_client_parser_rejects_is_reported_before_the_dial() {
    // An unusable queueDir would be reported too; the endpoint is checked first, so its reason is the one the operator sees.
    let args = AMQPArgs { enable: true, url: "amqp://[2001:db8::9".into(), queue_dir: "relative/dir".into(), ..Default::default() };

    let failure = args.ensure_valid().unwrap_err();

    assert_eq!(failure.to_string(), "invalid IPv6 address", "the parser reason for the endpoint is reported: {failure}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn amqp_dial_reports_a_broker_that_refuses_the_configured_endpoint() {
    let failure = dial_amqp("amqp://archive@127.0.0.1:1/events").unwrap_err();

    assert!(failure.to_string().to_lowercase().contains("refused"), "unexpected dial failure: {failure}");
}