use super::{AMQPArgs, amqp_dial_uri, dial_amqp_with};
use std::cell::RefCell;

#[test]
fn a_configured_amqp_ipv6_address_reaches_the_dialer() {
    let args = AMQPArgs {
        enable: true,
        url: "amqps://[2001:db8::9]:5673/events".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();

    let address = amqp_dial_uri(&args.url).unwrap();

    assert_eq!(address.authority.host, "2001:db8::9");
    assert_eq!(address.authority.port, 5673);
    assert_eq!(address.vhost, "events");
}

#[test]
fn amqp_uses_the_default_virtual_host_when_the_path_is_empty() {
    let address = amqp_dial_uri("amqp://queue.example/").unwrap();
    assert_eq!(address.authority.host, "queue.example");
    assert_eq!(address.authority.port, 5672);
    assert_eq!(address.vhost, "/");
}

#[test]
fn an_amqp_legacy_uri_object_preserves_userinfo_port_and_virtual_host() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["enable"] = serde_json::Value::Bool(true);
    legacy["url"] = serde_json::json!({
        "Scheme": "amqps",
        "Host": "queue.example",
        "Port": 5678,
        "Username": "notify@archive",
        "Password": "fixture:password",
        "Vhost": "archive events",
    });

    let config = serde_json::from_value::<AMQPArgs>(legacy).unwrap();
    config.ensure_valid().unwrap();
    let address = amqp_dial_uri(&config.url).unwrap();

    assert_eq!(address.authority.host, "queue.example");
    assert_eq!(address.authority.port, 5678);
    assert_eq!(address.authority.userinfo.username, "notify@archive");
    assert_eq!(address.authority.userinfo.password, "fixture:password");
    assert_eq!(address.vhost, "archive events");
}

#[test]
fn an_unconfigured_legacy_amqp_target_has_no_endpoint() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["url"] = serde_json::json!({});

    let config = serde_json::from_value::<AMQPArgs>(legacy).unwrap();

    assert!(config.url.is_empty());
    assert!(!config.enable);
    config.ensure_valid().unwrap();
}

#[test]
fn the_legacy_amqp_object_omits_default_guest_credentials_and_port() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["enable"] = serde_json::Value::Bool(true);
    legacy["url"] = serde_json::json!({
        "Scheme": "amqp",
        "Host": "queue.example",
        "Port": 5672,
        "Username": "guest",
        "Password": "guest",
        "Vhost": "/",
    });

    let configuration = serde_json::from_value::<AMQPArgs>(legacy).unwrap();

    assert_eq!(configuration.url, "amqp://queue.example/");
    configuration.ensure_valid().unwrap();
}

#[test]
fn the_legacy_amqp_string_form_preserves_the_endpoint() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["enable"] = serde_json::Value::Bool(true);
    legacy["url"] = serde_json::json!("amqps://queue.example:5673/events");

    let configuration = serde_json::from_value::<AMQPArgs>(legacy).unwrap();
    assert_eq!(configuration.url, "amqps://queue.example:5673/events");
    configuration.ensure_valid().unwrap();
}

#[test]
fn an_invalid_amqp_endpoint_never_reaches_the_connector() {
    let attempts = RefCell::new(Vec::new());
    let result = dial_amqp_with("amqp://[2001:db8::9", |address| {
        attempts.borrow_mut().push(address.authority.host);
        Ok(())
    });

    assert!(attempts.borrow().is_empty(), "unexpected broker attempts: {:?}", attempts.borrow());
    let error = result.unwrap_err();
    assert!(error.to_string().contains("invalid AMQP endpoint"));
}

#[test]
fn a_legacy_amqp_user_with_the_default_password_keeps_the_password_out_of_the_endpoint() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["enable"] = serde_json::Value::Bool(true);
    legacy["url"] = serde_json::json!({
        "Scheme": "amqp",
        "Host": "queue.example",
        "Port": 5672,
        "Username": "notify",
        "Password": "guest",
        "Vhost": "/",
    });

    let configuration = serde_json::from_value::<AMQPArgs>(legacy).unwrap();

    assert_eq!(configuration.url, "amqp://notify@queue.example/");
    configuration.ensure_valid().unwrap();
}

#[test]
fn a_legacy_amqp_scheme_without_a_known_default_keeps_the_configured_port() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["enable"] = serde_json::Value::Bool(true);
    legacy["url"] = serde_json::json!({
        "Scheme": "tcp",
        "Host": "queue.example",
        "Port": 5672,
        "Username": "guest",
        "Password": "guest",
        "Vhost": "events",
    });

    let configuration = serde_json::from_value::<AMQPArgs>(legacy).unwrap();

    assert_eq!(configuration.url, "tcp://queue.example:5672/events");
}

#[test]
fn a_legacy_amqp_host_the_url_parser_rejects_leaves_the_target_without_an_endpoint() {
    let mut legacy = serde_json::to_value(AMQPArgs::default()).unwrap();
    legacy["url"] = serde_json::json!({
        "Scheme": "amqp",
        "Host": "queue example",
        "Port": 5672,
        "Username": "guest",
        "Password": "guest",
        "Vhost": "/",
    });

    let configuration = serde_json::from_value::<AMQPArgs>(legacy).unwrap();

    assert!(configuration.url.is_empty(), "an unparsable host must not become an endpoint: {}", configuration.url);
}
