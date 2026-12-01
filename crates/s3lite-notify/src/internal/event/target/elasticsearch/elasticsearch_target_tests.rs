use super::{ElasticsearchArgs, ElasticsearchTarget, event, store};
use super::super::new_elasticsearch_target;
use crate::pkg::net::parse_httpurl;
use std::sync::Arc;

fn target() -> Arc<ElasticsearchTarget> {
    let args = ElasticsearchArgs {
        enable: true,
        url: parse_httpurl("https://search.example:9200").unwrap(),
        index: "archived-objects".into(),
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    new_elasticsearch_target("index", args, Arc::new(|_, _, _, _| {})).unwrap()
}

#[test]
fn sending_before_initializing_an_elasticsearch_target_reports_offline() {
    let target = target();
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "daily.json".into();

    let error = target.send(entry).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn closing_elasticsearch_releases_the_notification_client() {
    let target = target();
    let client = Arc::new(super::new_client_v7(&target.args));
    let handle = Arc::downgrade(&client);
    *target.client.lock().unwrap() = Some(client);

    target.close().unwrap();

    assert!(handle.upgrade().is_none());
    assert!(target.client.lock().unwrap().is_none());
}

#[test]
fn elasticsearch_namespace_id_is_stable_across_encodings_of_the_same_object() {
    use base64::Engine;

    let mut entry = event::Event::default();
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = "logs%2Fdaily%20summary".into();
    let id = super::document_id(&entry).unwrap();
    entry.s3.object.key = "logs/daily+summary".into();
    assert_eq!(super::document_id(&entry).unwrap(), id);
    assert_eq!(base64::engine::general_purpose::URL_SAFE.decode(&id).unwrap().len(), 32);

    entry.s3.bucket.name = "another-archive".into();
    assert_ne!(super::document_id(&entry).unwrap(), id);
}

#[test]
fn elasticsearch_reports_invalid_versions_and_rejects_old_servers() {
    super::check_server_version("7.17.20").unwrap();
    super::check_server_version("8.15.1").unwrap();
    assert!(super::check_server_version("6.8.23").unwrap_err().to_string().contains("not supported"));
    assert!(super::check_server_version("unknown").unwrap_err().to_string().contains("bad ES version"));
}
