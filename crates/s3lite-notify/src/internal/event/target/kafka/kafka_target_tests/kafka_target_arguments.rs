use super::*;

pub(super) fn args() -> KafkaArgs {
    KafkaArgs {
        enable: true,
        brokers: vec![parse_host("broker.example:9092").unwrap()],
        topic: "objects".into(),
        ..Default::default()
    }
}

pub(super) fn created_object(key: &str) -> event::Event {
    let mut record = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    record.s3.bucket.name = "archive".into();
    record.s3.object.key = key.into();
    record
}

#[test]
fn kafka_target_passes_only_enabled_security_options_to_the_producer() {
    let mut settings = args();
    let plain = producer_config(&settings);
    assert_eq!(plain.brokers, ["broker.example:9092"]);
    assert!(plain.tls.is_none());
    assert!(plain.sasl.is_none());
    assert_eq!(plain.compression, s3lite_kafka::Compression::None);
    assert_eq!(plain.deadline, Duration::from_secs(5));

    settings.sasl = KafkaArgsSASL {
        enable: true,
        user: "events".into(),
        password: "fixture-password".into(),
        mechanism: "sha512".into(),
    };
    settings.tls = KafkaArgsTLS {
        enable: true,
        client_tls_cert: "notify-client.pem".into(),
        client_tls_key: "notify-client.key".into(),
        ..Default::default()
    };
    settings.producer = KafkaArgsProducer { compression: "GZIP".into(), ..Default::default() };

    let secured = producer_config(&settings);

    let sasl = secured.sasl.unwrap();
    assert_eq!(sasl.mechanism, s3lite_kafka::SaslMechanism::ScramSha512);
    assert_eq!(sasl.username, "events");
    assert_eq!(sasl.password, "fixture-password");
    let tls = secured.tls.unwrap();
    assert!(!tls.skip_verify);
    assert_eq!(tls.client_cert_file, "notify-client.pem");
    assert_eq!(tls.client_key_file, "notify-client.key");
    assert_eq!(secured.compression, s3lite_kafka::Compression::Gzip);
}

#[test]
fn kafka_requires_brokers_and_a_batch_before_accepting_a_batch_timeout() {
    let mut settings = KafkaArgs::default();
    settings.ensure_valid().unwrap();
    settings.enable = true;
    assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "no broker address found");

    let directory = QueueDirectory::new();
    settings = args();
    settings.queue_dir = directory.path().to_string_lossy().into_owned();
    settings.batch_size = 1;
    settings.batch_commit_timeout = Duration::from_secs(30);
    assert!(settings.ensure_valid().unwrap_err().to_string().contains("batch size > 1"));
}

#[test]
fn kafka_delivery_before_initializing_the_target_reports_offline() {
    let target = new_kafka_target("archive", args(), Arc::new(|_, _, _, _| {})).unwrap();
    assert_eq!(target.name(), "archive:kafka");
    assert!(target.store().is_none());
    assert!(target.batch.is_none());

    for error in [
        target.check_active().unwrap_err(),
        target.send(created_object("hourly.json")).unwrap_err(),
        target.send_multiple(vec![created_object("hourly.json")]).unwrap_err(),
    ] {
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
    target.close().unwrap();
    assert!(target.quit_ch.is_cancelled());
}

#[test]
fn kafka_batch_uses_decoded_event_keys_and_stops_at_the_first_failed_publish() {
    let records = ["logs%2Fpart+01.json", "logs%2Fpart%2B02.json", "logs%2Fpart+03.json"]
        .into_iter()
        .map(created_object)
        .collect();
    let mut deliveries = Vec::new();

    let error = publish_batch(records, |key, bytes| {
        let key = std::str::from_utf8(key).unwrap().to_owned();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(payload["Key"], key);
        assert_eq!(payload["Records"].as_array().unwrap().len(), 1);
        deliveries.push(key);
        if deliveries.len() == 2 {
            return Err(io::Error::from(io::ErrorKind::ConnectionReset).into());
        }
        Ok(())
    })
    .unwrap_err();

    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
    assert_eq!(deliveries, ["archive/logs/part 01.json", "archive/logs/part+02.json"]);
}
