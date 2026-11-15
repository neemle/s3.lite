//! `Validate` of every target kind's arguments. The argument types are compiled whether or not the broker client of the
//! kind is part of the build, so these run with every feature combination.
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::*;

fn host(s: &str) -> xnet::Host {
    xnet::ParseHost(s).unwrap()
}

fn url(s: &str) -> xnet::URL {
    xnet::ParseURL(s).unwrap()
}

fn msg<T>(r: anyhow::Result<T>) -> String {
    r.err().expect("expected a validation error").to_string()
}

#[test]
fn disabled_arguments_are_never_validated() {
    // A disabled target keeps whatever junk is stored for it.
    assert!(AMQPArgs { URL: "junk".into(), QueueDir: "relative".into(), ..Default::default() }.Validate().is_ok());
    assert!(ElasticsearchArgs::default().Validate().is_ok());
    assert!(KafkaArgs { QueueDir: "relative".into(), ..Default::default() }.Validate().is_ok());
    assert!(MQTTArgs { QueueDir: "relative".into(), ..Default::default() }.Validate().is_ok());
    assert!(MySQLArgs { QueueDir: "relative".into(), ..Default::default() }.Validate().is_ok());
    assert!(NATSArgs::default().Validate().is_ok());
    assert!(NSQArgs::default().Validate().is_ok());
    assert!(PostgreSQLArgs { QueueDir: "relative".into(), ..Default::default() }.Validate().is_ok());
    assert!(RedisArgs::default().Validate().is_ok());
    assert!(WebhookArgs::default().Validate().is_ok());
}

#[test]
fn webhook() {
    let ok = WebhookArgs { Enable: true, Endpoint: xnet::ParseHTTPURL("http://hooks.test/x").unwrap(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(WebhookArgs { Enable: true, ..Default::default() }.Validate()), "endpoint empty");
    assert_eq!(msg(WebhookArgs { QueueDir: "rel/dir".into(), ..ok.clone() }.Validate()), "queueDir path should be absolute");
    let abs = std::env::temp_dir().to_string_lossy().to_string();
    WebhookArgs { QueueDir: abs, ..ok.clone() }.Validate().unwrap();
    let pair = "cert and key must be specified as a pair";
    assert_eq!(msg(WebhookArgs { ClientCert: "c.pem".into(), ..ok.clone() }.Validate()), pair);
    assert_eq!(msg(WebhookArgs { ClientKey: "k.pem".into(), ..ok.clone() }.Validate()), pair);
    WebhookArgs { ClientCert: "c.pem".into(), ClientKey: "k.pem".into(), ..ok }.Validate().unwrap();
}

#[test]
fn amqp() {
    let ok = AMQPArgs { Enable: true, URL: "amqp://user:pw@broker.test:5672/vhost".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert!(AMQPArgs { URL: "this is not a url".into(), ..ok.clone() }.Validate().is_err());
    assert!(AMQPArgs { URL: "http://broker.test/".into(), ..ok.clone() }.Validate().is_err(), "only amqp and amqps URLs are brokers");
    assert_eq!(msg(AMQPArgs { QueueDir: "rel".into(), ..ok }.Validate()), "queueDir path should be absolute");
}

#[test]
fn elasticsearch() {
    let ok = ElasticsearchArgs { Enable: true, URL: url("http://es.test:9200"), Index: "events".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(ElasticsearchArgs { Enable: true, Index: "i".into(), ..Default::default() }.Validate()), "empty URL");
    assert_eq!(msg(ElasticsearchArgs { Index: String::new(), ..ok.clone() }.Validate()), "empty index value");
    assert_eq!(msg(ElasticsearchArgs { Format: "bogus".into(), ..ok.clone() }.Validate()), "format value unrecognized");
    for f in ["namespace", "access", "NAMESPACE", "Access"] {
        ElasticsearchArgs { Format: f.into(), ..ok.clone() }.Validate().unwrap_or_else(|e| panic!("format {f}: {e}"));
    }
    let pair = "username and password should be set in pairs";
    assert_eq!(msg(ElasticsearchArgs { Username: "u".into(), ..ok.clone() }.Validate()), pair);
    assert_eq!(msg(ElasticsearchArgs { Password: "p".into(), ..ok.clone() }.Validate()), pair);
    ElasticsearchArgs { Username: "u".into(), Password: "p".into(), ..ok }.Validate().unwrap();
}

#[test]
fn kafka() {
    let ok = KafkaArgs { Enable: true, Brokers: vec![host("kafka1.test:9092"), host("kafka2.test:9092")], Topic: "t".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(KafkaArgs { Brokers: vec![], ..ok.clone() }.Validate()), "no broker address found");
    assert_eq!(msg(KafkaArgs { QueueDir: "rel".into(), ..ok.clone() }.Validate()), "queueDir path should be absolute");
    assert!(KafkaArgs { Version: "not-a-version".into(), ..ok.clone() }.Validate().is_err());
    KafkaArgs { Version: "2.1.0".into(), ..ok.clone() }.Validate().unwrap();
    let dir = std::env::temp_dir().to_string_lossy().to_string();
    assert_eq!(msg(KafkaArgs { BatchSize: 10, ..ok.clone() }.Validate()), "batch should be enabled only if queue dir is enabled");
    KafkaArgs { BatchSize: 10, QueueDir: dir.clone(), ..ok.clone() }.Validate().unwrap();
    KafkaArgs { BatchSize: 1, ..ok.clone() }.Validate().unwrap();
    let timeout = "batch commit timeout should be set only if queue dir is enabled and batch size > 1";
    assert_eq!(msg(KafkaArgs { BatchCommitTimeout: std::time::Duration::from_secs(1), ..ok.clone() }.Validate()), timeout);
    assert_eq!(msg(KafkaArgs { BatchCommitTimeout: std::time::Duration::from_secs(1), QueueDir: dir.clone(), BatchSize: 1, ..ok.clone() }.Validate()), timeout);
    KafkaArgs { BatchCommitTimeout: std::time::Duration::from_secs(1), QueueDir: dir, BatchSize: 5, ..ok }.Validate().unwrap();
}

#[test]
fn mqtt() {
    let ok = MQTTArgs { Enable: true, Broker: url("tcp://mqtt.test:1883"), Topic: "t".into(), ..Default::default() };
    ok.Validate().unwrap();
    for scheme in ["ws", "wss", "tcp", "ssl", "tls", "tcps"] {
        MQTTArgs { Broker: url(&format!("{scheme}://mqtt.test:1883")), ..ok.clone() }.Validate().unwrap_or_else(|e| panic!("{scheme}: {e}"));
    }
    assert_eq!(msg(MQTTArgs { Broker: url("http://mqtt.test:1883"), ..ok.clone() }.Validate()), "unknown protocol in broker address");
    assert_eq!(msg(MQTTArgs { QueueDir: "rel".into(), QoS: 1, ..ok.clone() }.Validate()), "queueDir path should be absolute");
    let dir = std::env::temp_dir().to_string_lossy().to_string();
    assert_eq!(msg(MQTTArgs { QueueDir: dir.clone(), QoS: 0, ..ok.clone() }.Validate()), "qos should be set to 1 or 2 if queueDir is set");
    MQTTArgs { QueueDir: dir, QoS: 2, ..ok }.Validate().unwrap();
}

#[test]
fn mysql() {
    let ok = MySQLArgs { Enable: true, Table: "events".into(), Port: "3306".into(), Database: "db".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(MySQLArgs { Table: String::new(), ..ok.clone() }.Validate()), "table unspecified");
    assert_eq!(msg(MySQLArgs { Format: "x".into(), ..ok.clone() }.Validate()), "unrecognized format");
    assert_eq!(msg(MySQLArgs { Port: String::new(), ..ok.clone() }.Validate()), "unspecified port");
    assert_eq!(msg(MySQLArgs { Port: "abc".into(), ..ok.clone() }.Validate()), "invalid port");
    assert_eq!(msg(MySQLArgs { Database: String::new(), ..ok.clone() }.Validate()), "database unspecified");
    assert_eq!(msg(MySQLArgs { QueueDir: "rel".into(), ..ok.clone() }.Validate()), "queueDir path should be absolute");
    assert_eq!(msg(MySQLArgs { MaxOpenConnections: -1, ..ok.clone() }.Validate()), "maxOpenConnections cannot be less than zero");
    // With a DSN the discrete connection fields are not needed.
    MySQLArgs { Enable: true, Table: "events".into(), DSN: "user:pw@tcp(db.test:3306)/events".into(), ..Default::default() }.Validate().unwrap();
    assert_eq!(msg(MySQLArgs { Enable: true, Table: "events".into(), DSN: "no-database-part".into(), ..Default::default() }.Validate()), "invalid DSN: missing the slash separating the database name");
}

#[test]
fn nats() {
    let ok = NATSArgs { Enable: true, Address: host("nats.test:4222"), Subject: "s".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(NATSArgs { Enable: true, Subject: "s".into(), ..Default::default() }.Validate()), "empty address");
    assert_eq!(msg(NATSArgs { Subject: String::new(), ..ok.clone() }.Validate()), "empty subject");
    let cert = "cert and key must be specified as a pair";
    assert_eq!(msg(NATSArgs { ClientCert: "c".into(), ..ok.clone() }.Validate()), cert);
    assert_eq!(msg(NATSArgs { ClientKey: "k".into(), ..ok.clone() }.Validate()), cert);
    let user = "username and password must be specified as a pair";
    assert_eq!(msg(NATSArgs { Username: "u".into(), ..ok.clone() }.Validate()), user);
    assert_eq!(msg(NATSArgs { Password: "p".into(), ..ok.clone() }.Validate()), user);
    let mut streaming = ok.clone();
    streaming.Streaming.Enable = true;
    assert_eq!(msg(streaming.Validate()), "empty cluster id");
    streaming.Streaming.ClusterID = "cluster".into();
    streaming.Validate().unwrap();
    assert_eq!(msg(NATSArgs { QueueDir: "rel".into(), ..ok }.Validate()), "queueDir path should be absolute");
}

#[test]
fn nsq() {
    let ok = NSQArgs { Enable: true, NSQDAddress: host("nsqd.test:4150"), Topic: "t".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(NSQArgs { Enable: true, Topic: "t".into(), ..Default::default() }.Validate()), "empty nsqdAddress");
    assert_eq!(msg(NSQArgs { Topic: String::new(), ..ok.clone() }.Validate()), "empty topic");
    assert_eq!(msg(NSQArgs { QueueDir: "rel".into(), ..ok }.Validate()), "queueDir path should be absolute");
}

#[test]
fn postgresql() {
    let ok = PostgreSQLArgs { Enable: true, Table: "events".into(), Port: "5432".into(), Database: "db".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(PostgreSQLArgs { Table: String::new(), ..ok.clone() }.Validate()), "empty table name");
    assert_eq!(msg(PostgreSQLArgs { Format: "x".into(), ..ok.clone() }.Validate()), "unrecognized format value");
    assert_eq!(msg(PostgreSQLArgs { Port: String::new(), ..ok.clone() }.Validate()), "unspecified port");
    assert_eq!(msg(PostgreSQLArgs { Port: "x".into(), ..ok.clone() }.Validate()), "invalid port");
    assert_eq!(msg(PostgreSQLArgs { Database: String::new(), ..ok.clone() }.Validate()), "database unspecified");
    assert_eq!(msg(PostgreSQLArgs { QueueDir: "rel".into(), ..ok.clone() }.Validate()), "queueDir path should be absolute");
    assert_eq!(msg(PostgreSQLArgs { MaxOpenConnections: -2, ..ok.clone() }.Validate()), "maxOpenConnections cannot be less than zero");
    // A connection string replaces the discrete fields (it is not parsed before connecting).
    PostgreSQLArgs { Enable: true, Table: "events".into(), ConnectionString: "host=db.test dbname=x".into(), ..Default::default() }.Validate().unwrap();
}

#[test]
fn postgresql_table_names_are_checked_as_identifiers() {
    for good in ["events", "Events1", "_t", "t$1", "\"any text, with spaces\""] {
        validatePsqlTableName(good).unwrap_or_else(|e| panic!("{good}: {e}"));
    }
    for bad in ["", "1events", "ev ents", "events;drop table x", "my_schema.events", "ev-ents", "\"\""] {
        assert!(validatePsqlTableName(bad).is_err(), "{bad:?} must be rejected");
    }
    assert_eq!(quoteConnParam("a'b\\c"), "'a\\'b\\\\c'", "single quotes and backslashes are escaped, the value is always quoted");
    assert_eq!(quoteConnParam("plain"), "'plain'");
}

#[test]
fn redis() {
    let ok = RedisArgs { Enable: true, Addr: host("redis.test:6379"), Key: "events".into(), ..Default::default() };
    ok.Validate().unwrap();
    assert_eq!(msg(RedisArgs { Key: String::new(), ..ok.clone() }.Validate()), "empty key");
    assert_eq!(msg(RedisArgs { Format: "x".into(), ..ok.clone() }.Validate()), "unrecognized format");
    for f in ["namespace", "access", "Namespace"] {
        RedisArgs { Format: f.into(), ..ok.clone() }.Validate().unwrap_or_else(|e| panic!("{f}: {e}"));
    }
    assert_eq!(msg(RedisArgs { QueueDir: "rel".into(), ..ok }.Validate()), "queueDir path should be absolute");
}
