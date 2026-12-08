use super::es_client_v7::{HttpResponse, SendRequest};
use super::es_document::{document_id, new_client_v7};
use super::{ElasticsearchArgs, ElasticsearchTarget, new_elasticsearch_target};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use crate::pkg::net::parse_httpurl;
use crate::prelude::Result;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use s3lite_logger::internal::store::Store;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Reply(StatusCode, &'static str);

impl HttpResponse for Reply {
    fn status(&self) -> StatusCode {
        self.0
    }

    fn json(self: Box<Self>) -> Result<HashMap<String, Value>> {
        Ok(serde_json::from_str(self.1)?)
    }
}

struct Exchange {
    method: Method,
    path: String,
    record: Option<Value>,
    reply: Result<Reply>,
}

impl Exchange {
    fn reply(method: Method, path: impl Into<String>, status: StatusCode, body: &'static str) -> Self {
        Self { method, path: path.into(), record: None, reply: Ok(Reply(status, body)) }
    }

    fn offline(method: Method, path: &str) -> Self {
        Self {
            method, path: path.into(), record: None,
            reply: Err(io::Error::from(io::ErrorKind::ConnectionRefused).into()),
        }
    }

    fn with_record(mut self, record: &event::Event) -> Self {
        self.record = Some(json!({"Records": [record]}));
        self
    }
}

struct Server(Arc<Mutex<VecDeque<Exchange>>>);

impl Server {
    fn expect(exchanges: impl IntoIterator<Item = Exchange>) -> Self {
        Self(Arc::new(Mutex::new(exchanges.into_iter().collect())))
    }

    fn sender(&self) -> SendRequest {
        let exchanges = Arc::clone(&self.0);
        Arc::new(move |builder| {
            let request = builder.build()?;
            let expected = exchanges.lock().unwrap().pop_front()
                .unwrap_or_else(|| panic!("unexpected Elasticsearch request {} {}", request.method(), request.url()));
            assert_eq!(request.method(), expected.method);
            assert_eq!(request.url().host_str(), Some("search.example"));
            assert_eq!(request.url().path(), expected.path);
            if let Some(record) = expected.record {
                let body = request.body().and_then(reqwest::Body::as_bytes).unwrap();
                assert_eq!(serde_json::from_slice::<Value>(body).unwrap(), record);
            }
            expected.reply.map(|reply| Box::new(reply) as Box<dyn HttpResponse>)
        })
    }

    fn assert_finished(&self) {
        assert!(self.0.lock().unwrap().is_empty(), "Elasticsearch requests remain pending");
    }
}

fn args(format: &str) -> ElasticsearchArgs {
    ElasticsearchArgs {
        enable: true,
        format: format.into(),
        url: parse_httpurl("https://search.example:9200").unwrap(),
        index: "events".into(),
        ..Default::default()
    }
}

fn target(format: &str, server: &Server) -> Arc<ElasticsearchTarget> {
    let args = args(format);
    args.ensure_valid().unwrap();
    let mut target = new_elasticsearch_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    Arc::get_mut(&mut target).unwrap().sender = server.sender();
    target
}

fn record() -> event::Event {
    let mut item = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    item.s3.bucket.name = "photos".into();
    item.s3.object.key = "reports%2Fdaily+summary.json".into();
    item
}

#[test]
fn an_elasticsearch_delete_preserves_failures_and_accepts_that_the_document_is_already_gone() {
    let path = "/events/_doc/daily";
    let server = Server::expect([
        Exchange::reply(Method::HEAD, path, StatusCode::NOT_FOUND, ""),
        Exchange::reply(Method::HEAD, path, StatusCode::FORBIDDEN, ""),
        Exchange::reply(Method::HEAD, path, StatusCode::OK, ""),
        Exchange::reply(Method::DELETE, path, StatusCode::NOT_FOUND, ""),
        Exchange::reply(Method::HEAD, path, StatusCode::OK, ""),
        Exchange::reply(Method::DELETE, path, StatusCode::SERVICE_UNAVAILABLE, ""),
    ]);
    let mut client = new_client_v7(&args("namespace"));
    client.sender = server.sender();
    let timeout = Duration::from_secs(1);

    client.remove_entry(timeout, "events", "daily").unwrap();
    let failure = client.remove_entry(timeout, "events", "daily").unwrap_err();
    assert!(failure.to_string().contains("403"));
    client.remove_entry(timeout, "events", "daily").unwrap();
    let failure = client.remove_entry(timeout, "events", "daily").unwrap_err();
    assert!(failure.to_string().contains("503"));
    server.assert_finished();
}

#[test]
fn namespace_delivery_creates_an_index_and_uses_the_same_id_to_write_and_remove_an_object() {
    let item = record();
    let path = format!("/events/_doc/{}", document_id(&item).unwrap());
    let server = Server::expect([
        Exchange::reply(Method::GET, "/", StatusCode::OK, r#"{"version":{"number":"8.15.1"}}"#),
        Exchange::reply(Method::GET, "/_resolve/index/events", StatusCode::OK, r#"{"indices":[]}"#),
        Exchange::reply(Method::PUT, "/events", StatusCode::OK, ""),
        Exchange::reply(Method::PUT, &path, StatusCode::CREATED, "").with_record(&item),
        Exchange::reply(Method::HEAD, "/", StatusCode::OK, ""),
        Exchange::reply(Method::HEAD, &path, StatusCode::OK, ""),
        Exchange::reply(Method::DELETE, &path, StatusCode::NO_CONTENT, ""),
    ]);
    let target = target("namespace", &server);
    target.save(item.clone()).unwrap();
    assert!(target.is_active().unwrap());
    let mut removed = item;
    removed.event_name = event::OBJECT_REMOVED_DELETE;
    target.send(removed).unwrap();
    server.assert_finished();
}

#[test]
fn access_replay_keeps_an_event_while_offline_or_refused_and_deletes_it_after_acceptance() {
    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let item = record();
    let server = Server::expect([
        Exchange::offline(Method::GET, "/"),
        Exchange::reply(Method::GET, "/", StatusCode::OK, r#"{"version":{"number":"7.17.20"}}"#),
        Exchange::reply(Method::GET, "/_resolve/index/events", StatusCode::OK, r#"{"indices":[{"name":"events"}]}"#),
        Exchange::reply(Method::POST, "/events/_doc", StatusCode::FORBIDDEN, "").with_record(&item),
        Exchange::reply(Method::POST, "/events/_doc", StatusCode::CREATED, "").with_record(&item),
    ]);
    let mut target = target("access", &server);
    Arc::get_mut(&mut target).unwrap().store = Some(Arc::new(queue));
    let replay = target.as_ref() as &dyn store::Target;
    assert_eq!(replay.name(), "archive:elasticsearch");
    target.save(item).unwrap();
    let queue = target.store().unwrap();
    let [key]: [_; 1] = queue.list_all().try_into().unwrap();

    let offline = replay.send_from_store(key.clone()).unwrap_err();
    assert_eq!(offline.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(queue.length(), 1);
    let rejected = replay.send_from_store(key.clone()).unwrap_err();
    assert!(rejected.to_string().contains("403"));
    assert_eq!(queue.length(), 1);

    replay.send_from_store(key.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    replay.send_from_store(key).unwrap();
    server.assert_finished();
}

#[test]
fn malformed_elasticsearch_version_responses_are_logged_and_the_client_is_not_retained() {
    let reports = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&reports);
    let mut target = new_elasticsearch_target("archive", args("access"), Arc::new(move |_, error, id, _| {
        captured.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    })).unwrap();
    let server = Server::expect([
        Exchange::reply(Method::GET, "/", StatusCode::OK, "{broken"),
        Exchange::reply(Method::GET, "/", StatusCode::OK, "{}"),
    ]);
    Arc::get_mut(&mut target).unwrap().sender = server.sender();
    let parse = target.init().unwrap_err().to_string();
    assert!(parse.contains("json parse error"));
    let missing = target.init().unwrap_err().to_string();
    assert!(missing.contains("got INFO response"));
    assert!(target.client.lock().unwrap().is_none());
    assert_eq!(*reports.lock().unwrap(), [("archive:elasticsearch".into(), parse), ("archive:elasticsearch".into(), missing)]);
    server.assert_finished();
}

#[test]
fn elasticsearch_index_setup_reports_a_malformed_probe_and_a_refused_create() {
    let config = args("namespace");
    let server = Server::expect([
        Exchange::reply(Method::GET, "/_resolve/index/events", StatusCode::OK, "{broken"),
        Exchange::reply(Method::GET, "/_resolve/index/events", StatusCode::OK, r#"{"indices":[]}"#),
        Exchange::reply(Method::PUT, "/events", StatusCode::FORBIDDEN, ""),
        Exchange::reply(Method::HEAD, "/", StatusCode::FORBIDDEN, ""),
        Exchange::offline(Method::HEAD, "/"),
    ]);
    let mut client = new_client_v7(&config);
    client.sender = server.sender();

    assert!(client.create_index(&config).unwrap_err().to_string().contains("parsing response body"));
    assert!(client.create_index(&config).unwrap_err().to_string().contains("Create index err"));
    let timeout = Duration::from_secs(5);
    assert!(!client.ping(timeout).unwrap());
    let offline = client.ping(timeout).unwrap_err();
    assert_eq!(offline.downcast_ref(), Some(&store::StoreError::NotConnected));
    server.assert_finished();
}

#[test]
fn elasticsearch_reports_a_forbidden_delete_after_checking_the_document() {
    let server = Server::expect([
        Exchange::reply(Method::HEAD, "/events/_doc/archive", StatusCode::OK, ""),
        Exchange::reply(Method::DELETE, "/events/_doc/archive", StatusCode::FORBIDDEN, ""),
    ]);
    let mut client = new_client_v7(&args("namespace"));
    client.sender = server.sender();

    let error = client.remove_entry(Duration::from_secs(5), "events", "archive").unwrap_err();

    assert!(error.to_string().contains("Delete err: 403 Forbidden"));
    server.assert_finished();
}

#[test]
fn closing_elasticsearch_prevents_further_activity_checks() {
    let server = Server::expect([]);
    let target = target("namespace", &server);
    target.close().unwrap();

    let error = target.is_active().unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    server.assert_finished();
}

#[test]
fn elasticsearch_settings_require_an_index_url_and_complete_credentials() {
    assert!(ElasticsearchArgs::default().ensure_valid().is_ok());
    let mut settings = ElasticsearchArgs { enable: true, ..Default::default() };
    assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "empty URL");
    settings.url = parse_httpurl("https://search.example:9200").unwrap();
    assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "empty index value");
    settings.index = "events".into();

    for (user, password) in [("writer", ""), ("", "fixture")] {
        settings.username = user.into();
        settings.password = password.into();
        assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "username and password should be set in pairs");
    }
}

#[tokio::test]
async fn elasticsearch_creates_its_queue_and_reports_an_unusable_directory() {
    let directory = QueueDirectory::new();
    let settings = ElasticsearchArgs {
        queue_dir: directory.path().to_string_lossy().into_owned(),
        queue_limit: 8,
        ..args("namespace")
    };
    let target = new_elasticsearch_target("archive", settings.clone(), Arc::new(|_, _, _, _| {})).unwrap();
    assert!(directory.path().join("s3lite-elasticsearch-archive").is_dir());
    assert_eq!(target.store().unwrap().length(), 0);
    target.close().unwrap();

    let blocker = directory.path().join("settings.json");
    std::fs::write(&blocker, "{}").unwrap();
    let settings = ElasticsearchArgs { queue_dir: blocker.to_string_lossy().into_owned(), ..settings };
    let error = new_elasticsearch_target("archive", settings, Arc::new(|_, _, _, _| {})).err().unwrap();
    assert!(error.to_string().contains("unable to initialize the queue store of Elasticsearch `archive`"));
}
