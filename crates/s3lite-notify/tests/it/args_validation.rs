//! `Validate` of every target kind's arguments. The argument types are compiled whether or not the broker client of the
//! kind is part of the build, so these run with every feature combination.
use s3lite_kernel::domain::kernel::net as xnet;
use anyhow::anyhow;
use s3lite_notify::internal::event::target::{
    AMQPArgs, ElasticsearchArgs, KafkaArgs, MQTTArgs, MySQLArgs, NATSArgs, NSQArgs, PostgreSQLArgs,
    RedisArgs, WebhookArgs, quote_conn_param, validate_psql_table_name,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

fn host(text: &str) -> xnet::Host {
    xnet::parse_host(text).unwrap()
}

fn url(text: &str) -> xnet::URL {
    xnet::parse_url(text).unwrap()
}

fn msg<T>(result: anyhow::Result<T>) -> String {
    result.err().expect("expected a validation error").to_string()
}

#[test]
fn disabled_arguments_are_never_validated() {
    // A disabled target keeps whatever junk is stored for it.
    assert!(AMQPArgs { url: "junk".into(), queue_dir: "relative".into(), ..Default::default() }.ensure_valid().is_ok());
    assert!(ElasticsearchArgs::default().ensure_valid().is_ok());
    assert!(KafkaArgs { queue_dir: "relative".into(), ..Default::default() }.ensure_valid().is_ok());
    assert!(MQTTArgs { queue_dir: "relative".into(), ..Default::default() }.ensure_valid().is_ok());
    assert!(MySQLArgs { queue_dir: "relative".into(), ..Default::default() }.ensure_valid().is_ok());
    assert!(NATSArgs::default().ensure_valid().is_ok());
    assert!(NSQArgs::default().ensure_valid().is_ok());
    assert!(PostgreSQLArgs { queue_dir: "relative".into(), ..Default::default() }.ensure_valid().is_ok());
    assert!(RedisArgs::default().ensure_valid().is_ok());
    assert!(WebhookArgs::default().ensure_valid().is_ok());
}

#[test]
fn webhook() {
    let ok = WebhookArgs { enable: true, endpoint: xnet::parse_httpurl("http://hooks.test/x").unwrap(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(WebhookArgs { enable: true, ..Default::default() }.ensure_valid()), "endpoint empty");
    assert_eq!(msg(WebhookArgs { queue_dir: "rel/dir".into(), ..ok.clone() }.ensure_valid()), "queueDir path should be absolute");
    let abs = std::env::temp_dir().to_string_lossy().to_string();
    WebhookArgs { queue_dir: abs, ..ok.clone() }.ensure_valid().unwrap();
    let pair = "cert and key must be specified as a pair";
    assert_eq!(msg(WebhookArgs { client_cert: "c.pem".into(), ..ok.clone() }.ensure_valid()), pair);
    assert_eq!(msg(WebhookArgs { client_key: "k.pem".into(), ..ok.clone() }.ensure_valid()), pair);
    WebhookArgs { client_cert: "c.pem".into(), client_key: "k.pem".into(), ..ok }.ensure_valid().unwrap();
}

#[test]
fn amqp() {
    let ok = AMQPArgs { enable: true, url: "amqp://user:pw@broker.test:5672/vhost".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert!(AMQPArgs { url: "this is not a url".into(), ..ok.clone() }.ensure_valid().is_err());
    assert!(AMQPArgs { url: "http://broker.test/".into(), ..ok.clone() }.ensure_valid().is_err(), "only amqp and amqps URLs are brokers");
    assert_eq!(msg(AMQPArgs { queue_dir: "rel".into(), ..ok }.ensure_valid()), "queueDir path should be absolute");
}

#[test]
fn elasticsearch() {
    let ok = ElasticsearchArgs { enable: true, url: url("http://es.test:9200"), index: "events".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(ElasticsearchArgs { enable: true, index: "i".into(), ..Default::default() }.ensure_valid()), "empty URL");
    assert_eq!(msg(ElasticsearchArgs { index: String::new(), ..ok.clone() }.ensure_valid()), "empty index value");
    assert_eq!(msg(ElasticsearchArgs { format: "bogus".into(), ..ok.clone() }.ensure_valid()), "format value unrecognized");
    for f in ["namespace", "access", "NAMESPACE", "Access"] {
        ElasticsearchArgs { format: f.into(), ..ok.clone() }.ensure_valid().unwrap_or_else(|error| panic!("format {f}: {error}"));
    }
    let pair = "username and password should be set in pairs";
    assert_eq!(msg(ElasticsearchArgs { username: "u".into(), ..ok.clone() }.ensure_valid()), pair);
    assert_eq!(msg(ElasticsearchArgs { password: "p".into(), ..ok.clone() }.ensure_valid()), pair);
    ElasticsearchArgs { username: "u".into(), password: "p".into(), ..ok }.ensure_valid().unwrap();
}

#[test]
fn kafka() {
    let ok = KafkaArgs { enable: true, brokers: vec![host("kafka1.test:9092"), host("kafka2.test:9092")], topic: "t".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(KafkaArgs { brokers: vec![], ..ok.clone() }.ensure_valid()), "no broker address found");
    assert_eq!(msg(KafkaArgs { queue_dir: "rel".into(), ..ok.clone() }.ensure_valid()), "queueDir path should be absolute");
    assert!(KafkaArgs { version: "not-a-version".into(), ..ok.clone() }.ensure_valid().is_err());
    KafkaArgs { version: "2.1.0".into(), ..ok.clone() }.ensure_valid().unwrap();
    let directory = std::env::temp_dir().to_string_lossy().to_string();
    assert_eq!(msg(KafkaArgs { batch_size: 10, ..ok.clone() }.ensure_valid()), "batch should be enabled only if queue dir is enabled");
    KafkaArgs { batch_size: 10, queue_dir: directory.clone(), ..ok.clone() }.ensure_valid().unwrap();
    KafkaArgs { batch_size: 1, ..ok.clone() }.ensure_valid().unwrap();
    let timeout = "batch commit timeout should be set only if queue dir is enabled and batch size > 1";
    assert_eq!(msg(KafkaArgs { batch_commit_timeout: std::time::Duration::from_secs(1), ..ok.clone() }.ensure_valid()), timeout);
    assert_eq!(msg(KafkaArgs { batch_commit_timeout: std::time::Duration::from_secs(1), queue_dir: directory.clone(), batch_size: 1, ..ok.clone() }.ensure_valid()), timeout);
    KafkaArgs { batch_commit_timeout: std::time::Duration::from_secs(1), queue_dir: directory, batch_size: 5, ..ok }.ensure_valid().unwrap();
}

#[test]
fn mqtt() {
    let ok = MQTTArgs { enable: true, broker: url("tcp://mqtt.test:1883"), topic: "t".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    for scheme in ["ws", "wss", "tcp", "ssl", "tls", "tcps"] {
        MQTTArgs { broker: url(&format!("{scheme}://mqtt.test:1883")), ..ok.clone() }.ensure_valid().unwrap_or_else(|error| panic!("{scheme}: {error}"));
    }
    assert_eq!(msg(MQTTArgs { broker: url("http://mqtt.test:1883"), ..ok.clone() }.ensure_valid()), "unknown protocol in broker address");
    assert_eq!(msg(MQTTArgs { queue_dir: "rel".into(), qo_s: 1, ..ok.clone() }.ensure_valid()), "queueDir path should be absolute");
    let directory = std::env::temp_dir().to_string_lossy().to_string();
    assert_eq!(msg(MQTTArgs { queue_dir: directory.clone(), qo_s: 0, ..ok.clone() }.ensure_valid()), "qos should be set to 1 or 2 if queueDir is set");
    MQTTArgs { queue_dir: directory, qo_s: 2, ..ok }.ensure_valid().unwrap();
}

#[test]
fn mysql() {
    let ok = MySQLArgs { enable: true, table: "events".into(), port: "3306".into(), database: "db".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(MySQLArgs { table: String::new(), ..ok.clone() }.ensure_valid()), "table unspecified");
    assert_eq!(msg(MySQLArgs { format: "x".into(), ..ok.clone() }.ensure_valid()), "unrecognized format");
    assert_eq!(msg(MySQLArgs { port: String::new(), ..ok.clone() }.ensure_valid()), "unspecified port");
    assert_eq!(msg(MySQLArgs { port: "abc".into(), ..ok.clone() }.ensure_valid()), "invalid port");
    assert_eq!(msg(MySQLArgs { database: String::new(), ..ok.clone() }.ensure_valid()), "database unspecified");
    assert_eq!(msg(MySQLArgs { queue_dir: "rel".into(), ..ok.clone() }.ensure_valid()), "queueDir path should be absolute");
    assert_eq!(msg(MySQLArgs { max_open_connections: -1, ..ok }.ensure_valid()), "maxOpenConnections cannot be less than zero");
    // With a DSN the discrete connection fields are not needed.
    MySQLArgs { enable: true, table: "events".into(), dsn: "user:pw@tcp(db.test:3306)/events".into(), ..Default::default() }.ensure_valid().unwrap();
    assert_eq!(msg(MySQLArgs { enable: true, table: "events".into(), dsn: "no-database-part".into(), ..Default::default() }.ensure_valid()), "invalid DSN: missing the slash separating the database name");
}

#[test]
fn nats() {
    let ok = NATSArgs { enable: true, address: host("nats.test:4222"), subject: "s".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(NATSArgs { enable: true, subject: "s".into(), ..Default::default() }.ensure_valid()), "empty address");
    assert_eq!(msg(NATSArgs { subject: String::new(), ..ok.clone() }.ensure_valid()), "empty subject");
    let cert = "cert and key must be specified as a pair";
    assert_eq!(msg(NATSArgs { client_cert: "c".into(), ..ok.clone() }.ensure_valid()), cert);
    assert_eq!(msg(NATSArgs { client_key: "k".into(), ..ok.clone() }.ensure_valid()), cert);
    let user = "username and password must be specified as a pair";
    assert_eq!(msg(NATSArgs { username: "u".into(), ..ok.clone() }.ensure_valid()), user);
    assert_eq!(msg(NATSArgs { password: "p".into(), ..ok.clone() }.ensure_valid()), user);
    assert_eq!(msg(NATSArgs { queue_dir: "rel".into(), ..ok }.ensure_valid()), "queueDir path should be absolute");
}

#[test]
fn nsq() {
    let ok = NSQArgs { enable: true, nsqd_address: host("nsqd.test:4150"), topic: "t".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(NSQArgs { enable: true, topic: "t".into(), ..Default::default() }.ensure_valid()), "empty nsqdAddress");
    assert_eq!(msg(NSQArgs { topic: String::new(), ..ok.clone() }.ensure_valid()), "empty topic");
    assert_eq!(msg(NSQArgs { queue_dir: "rel".into(), ..ok }.ensure_valid()), "queueDir path should be absolute");
}

#[test]
fn postgresql() {
    let ok = PostgreSQLArgs { enable: true, table: "events".into(), port: "5432".into(), database: "db".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(PostgreSQLArgs { table: String::new(), ..ok.clone() }.ensure_valid()), "empty table name");
    assert_eq!(msg(PostgreSQLArgs { format: "x".into(), ..ok.clone() }.ensure_valid()), "unrecognized format value");
    assert_eq!(msg(PostgreSQLArgs { port: String::new(), ..ok.clone() }.ensure_valid()), "unspecified port");
    assert_eq!(msg(PostgreSQLArgs { port: "x".into(), ..ok.clone() }.ensure_valid()), "invalid port");
    assert_eq!(msg(PostgreSQLArgs { database: String::new(), ..ok.clone() }.ensure_valid()), "database unspecified");
    assert_eq!(msg(PostgreSQLArgs { queue_dir: "rel".into(), ..ok.clone() }.ensure_valid()), "queueDir path should be absolute");
    assert_eq!(msg(PostgreSQLArgs { max_open_connections: -2, ..ok }.ensure_valid()), "maxOpenConnections cannot be less than zero");
    // A connection string replaces the discrete fields (it is not parsed before connecting).
    PostgreSQLArgs { enable: true, table: "events".into(), connection_string: "host=db.test dbname=x".into(), ..Default::default() }.ensure_valid().unwrap();
}

#[test]
fn postgresql_table_names_are_checked_as_identifiers() {
    for good in ["events", "Events1", "_t", "t$1", "\"any text, with spaces\""] {
        validate_psql_table_name(good).unwrap_or_else(|error| panic!("{good}: {error}"));
    }
    for bad in ["", "1events", "ev ents", "events;drop table x", "my_schema.events", "ev-ents", "\"\""] {
        assert!(validate_psql_table_name(bad).is_err(), "{bad:?} must be rejected");
    }
    assert_eq!(quote_conn_param("a'b\\c"), "'a\\'b\\\\c'", "single quotes and backslashes are escaped, the value is always quoted");
    assert_eq!(quote_conn_param("plain"), "'plain'");
}

#[test]
fn redis() {
    let ok = RedisArgs { enable: true, addr: host("redis.test:6379"), key: "events".into(), ..Default::default() };
    ok.ensure_valid().unwrap();
    assert_eq!(msg(RedisArgs { key: String::new(), ..ok.clone() }.ensure_valid()), "empty key");
    assert_eq!(msg(RedisArgs { format: "x".into(), ..ok.clone() }.ensure_valid()), "unrecognized format");
    for f in ["namespace", "access", "Namespace"] {
        RedisArgs { format: f.into(), ..ok.clone() }.ensure_valid().unwrap_or_else(|error| panic!("{f}: {error}"));
    }
    assert_eq!(msg(RedisArgs { queue_dir: "rel".into(), ..ok }.ensure_valid()), "queueDir path should be absolute");
}
