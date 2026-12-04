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

// A closed target answers the activity check without asking the server: the client of the target is refused
// before the ping, so closing a target never leaves a request behind.
#[test]
fn a_closed_elasticsearch_target_refuses_the_activity_check() {
    let target = target();
    target.close().unwrap();

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

// The same for a delivery: the client slot of a closed target is not read at all.
#[test]
fn a_closed_elasticsearch_target_refuses_a_delivery() {
    let target = target();
    target.close().unwrap();

    let error = target.send(event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() }).unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

// The token can be cancelled while the version of the server is being read. The client built for that read is
// never published: the open check runs again before the slot of the client is written.
#[test]
fn an_elasticsearch_target_cancelled_while_reading_the_version_keeps_no_client() {
    use crate::prelude::Result;
    use super::super::es_client_v7::HttpResponse;
    use std::collections::HashMap;

    struct Version;

    impl HttpResponse for Version {
        fn status(&self) -> reqwest::StatusCode {
            reqwest::StatusCode::OK
        }

        fn json(self: Box<Self>) -> Result<HashMap<String, serde_json::Value>> {
            Ok(serde_json::from_str(r#"{"version":{"number":"7.17.20"}}"#).unwrap())
        }
    }

    let mut target = target();
    let cancel = target.quit_ch.clone();
    Arc::get_mut(&mut target).unwrap().sender = Arc::new(move |builder: reqwest::RequestBuilder| {
        let request = builder.build().unwrap();
        assert_eq!(request.method(), reqwest::Method::GET);
        assert_eq!(request.url().path(), "/");
        cancel.cancel();
        Ok(Box::new(Version) as Box<dyn HttpResponse>)
    });

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert!(target.client.lock().unwrap().is_none(), "a client built for a cancelled target is not published");
}

// The token can also be cancelled while the index is being created, after the client was published. The activity
// check then finds the target closed and reports it offline instead of pinging the server through a client of a
// closed target.
#[test]
fn an_elasticsearch_target_cancelled_while_creating_the_index_reports_offline() {
    use crate::prelude::Result;
    use super::super::es_client_v7::HttpResponse;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Version;

    impl HttpResponse for Version {
        fn status(&self) -> reqwest::StatusCode {
            reqwest::StatusCode::OK
        }

        fn json(self: Box<Self>) -> Result<HashMap<String, serde_json::Value>> {
            Ok(serde_json::from_str(r#"{"version":{"number":"7.17.20"}}"#).unwrap())
        }
    }

    let mut target = target();
    let cancel = target.quit_ch.clone();
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = requests.clone();
    Arc::get_mut(&mut target).unwrap().sender = Arc::new(move |builder: reqwest::RequestBuilder| {
        let request = builder.build().unwrap();
        match counted.fetch_add(1, Ordering::SeqCst) {
            0 => assert_eq!(request.url().path(), "/"),
            1 => {
                assert_eq!(request.url().path(), "/_resolve/index/archived-objects");
                cancel.cancel();
            }
            _ => {
                assert_eq!((request.method(), request.url().path()), (&reqwest::Method::PUT, "/archived-objects"));
            }
        }
        Ok(Box::new(Version) as Box<dyn HttpResponse>)
    });

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(requests.load(Ordering::SeqCst), 3, "the index creation ends with its PUT, no ping goes out after it");
}
