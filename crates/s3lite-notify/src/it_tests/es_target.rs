//! The Elasticsearch target against an in-process HTTP server that answers like an ES 7 node: the version check, the index
//! creation, the namespace format (document per object, removed with the object) and the access format (document per event),
//! failures, basic authentication and the persistent queue.
//!
//! Not verified against a real Elasticsearch: the document ids it accepts, mappings and the retry behaviour of the client.
use crate::it_tests::common::{clean, dead_addr, ev, is_not_connected, server, wait_for, Server, TempDir};
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_kernel::domain::kernel::net as xnet;
use crate::internal::event::target::{self, ElasticsearchArgs, ElasticsearchTarget};
use std::sync::Arc;

const INFO: &str = "GET / HTTP/1.1";

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

/// A server that is an ES 7 node with the index `events`.
fn node() -> Server {
    let node = server(200);
    node.answer(INFO, 200, r#"{"version":{"number":"7.17.3"}}"#);
    node.answer("GET /_resolve/index/events", 200, r#"{"indices":[{"name":"events"}]}"#);
    node
}

fn args_for(url: &str, format: &str) -> ElasticsearchArgs {
    ElasticsearchArgs { enable: true, format: format.to_string(), url: xnet::parse_url(url).unwrap(), index: "events".to_string(), ..Default::default() }
}

fn target_for(url: &str, format: &str, tweak: impl FnOnce(&mut ElasticsearchArgs)) -> Arc<ElasticsearchTarget> {
    let mut args = args_for(url, format);
    tweak(&mut args);
    target::new_elasticsearch_target("1", args, quiet()).unwrap()
}

/// The address of the node: the test server names a path (`/hook`) that an ES node does not have.
fn root(node: &Server) -> String {
    node.url.trim_end_matches("/hook").to_string()
}

fn request_lines(node: &Server) -> Vec<String> {
    node.reqs.lock().iter().map(|request| request.head.lines().next().unwrap_or_default().to_string()).collect()
}

fn document_requests(node: &Server, method: &str) -> Vec<crate::it_tests::common::Req> {
    node.reqs.lock().iter().filter(|request| request.head.starts_with(&format!("{method} /events/_doc"))).cloned().collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_format_writes_one_document_per_object() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |_| {});
    assert_eq!(target.name(), "1:elasticsearch");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let writes = document_requests(&node, "PUT");
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].head.lines().next(), writes[1].head.lines().next(), "the same object is the same document");
    assert_eq!(writes[0].header("content-type").as_deref(), Some("application/json"));
    let document: serde_json::Value = serde_json::from_str(writes[0].body.trim()).unwrap();
    assert_eq!(document["Records"][0]["s3"]["bucket"]["name"], "photos");
    assert!(request_lines(&node).contains(&"GET /_resolve/index/events HTTP/1.1".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_format_name_is_case_insensitive_and_empty_means_namespace() {
    let _e = clean();
    for format in ["Namespace", ""] {
        let node = node();
        target_for(&root(&node), format, |_| {}).save(ev("b", "k")).unwrap();
        assert_eq!(document_requests(&node, "PUT").len(), 1, "format {format:?}");
    }
    let node = node();
    target_for(&root(&node), "ACCESS", |_| {}).save(ev("b", "k")).unwrap();
    assert_eq!(document_requests(&node, "POST").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_an_object_deletes_its_document_when_there_is_one() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |_| {});
    let mut removal = ev("photos", "old.png");
    removal.event_name = OBJECT_REMOVED_DELETE;
    node.answer("HEAD /events/_doc", 404, "");
    target.save(removal.clone()).unwrap();
    assert!(document_requests(&node, "DELETE").is_empty(), "no document, nothing to delete");
    node.answers.lock().clear();
    node.answer(INFO, 200, r#"{"version":{"number":"7.17.3"}}"#);
    node.answer("DELETE /events/_doc", 200, "");
    target.save(removal.clone()).unwrap();
    assert_eq!(document_requests(&node, "DELETE").len(), 1);
    node.answers.lock().insert(0, ("DELETE /events/_doc".to_string(), 500, String::new()));
    assert!(target.save(removal).unwrap_err().to_string().starts_with("Delete err"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_access_format_adds_a_document_per_event() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), ACCESS_FORMAT, |_| {});
    target.save(ev("photos", "a.png")).unwrap();
    target.save(ev("photos", "a.png")).unwrap();
    assert_eq!(document_requests(&node, "POST").len(), 2);
    node.answer("POST /events/_doc", 500, "");
    assert!(target.save(ev("photos", "a.png")).unwrap_err().to_string().starts_with("Add err"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_document_write_is_an_error() {
    let _e = clean();
    let node = node();
    node.answer("PUT /events/_doc", 400, "");
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |_| {});
    assert!(target.save(ev("b", "k")).unwrap_err().to_string().starts_with("Update err"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_format_is_an_error_at_save_time() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), "bogus", |_| {});
    assert_eq!(target.save(ev("b", "k")).unwrap_err().to_string(), "unrecognized format");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_index_that_is_missing_is_created_and_a_failure_to_create_it_is_tolerated() {
    let _e = clean();
    let node = server(200);
    node.answer(INFO, 200, r#"{"version":{"number":"8.1.0"}}"#);
    node.answer("GET /_resolve/index/events", 200, r#"{"indices":[]}"#);
    target_for(&root(&node), NAMESPACE_FORMAT, |_| {}).save(ev("b", "k")).unwrap();
    assert!(request_lines(&node).contains(&"PUT /events HTTP/1.1".to_string()));
    let broken = server(200);
    broken.answer(INFO, 200, r#"{"version":{"number":"8.1.0"}}"#);
    broken.answer("GET /_resolve/index/events", 200, r#"{"indices":[]}"#);
    broken.answer("PUT /events HTTP", 400, "{}");
    target_for(&root(&broken), NAMESPACE_FORMAT, |_| {}).save(ev("b", "k")).unwrap();
    let unreadable = server(200);
    unreadable.answer(INFO, 200, r#"{"version":{"number":"8.1.0"}}"#);
    unreadable.answer("GET /_resolve/index/events", 200, "not json");
    target_for(&root(&unreadable), NAMESPACE_FORMAT, |_| {}).save(ev("b", "k")).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_of_the_server_decides_whether_it_is_used() {
    let _e = clean();
    let cases = [
        (r#"{"version":{"number":"6.8.0"}}"#, "Elasticsearch version '6.8.0' is not supported! Please use at least version 7.x."),
        (r#"{"version":{"number":"x.y"}}"#, "bad ES version string: x.y"),
        (r#"{"name":"node"}"#, "Unable to get ES Server Version - got INFO response"),
        ("not json", "unable to get ES Server version - json parse error"),
    ];
    for (body, expected) in cases {
        let node = server(200);
        node.answer(INFO, 200, body);
        let error = target_for(&root(&node), NAMESPACE_FORMAT, |_| {}).is_active().unwrap_err().to_string();
        assert!(error.starts_with(expected), "{body}: {error}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ping_reports_the_status_of_the_head_request() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |_| {});
    assert!(target.is_active().unwrap());
    node.answer("HEAD / HTTP", 503, "");
    assert!(!target.check_active().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_nobody_listens_at_is_not_connected() {
    let _e = clean();
    let target = target_for(&format!("http://{}", dead_addr()), NAMESPACE_FORMAT, |_| {});
    assert!(is_not_connected(&target.is_active().unwrap_err()));
    assert!(is_not_connected(&target.save(ev("b", "k")).unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_credentials_are_sent_as_basic_authentication() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |args| {
        args.username = "elastic".to_string();
        args.password = "changeme".to_string();
    });
    target.save(ev("b", "k")).unwrap();
    assert!(node.reqs.lock().iter().all(|request| request.header("authorization").as_deref() == Some("Basic ZWxhc3RpYzpjaGFuZ2VtZQ==")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_node() {
    let _e = clean();
    let node = node();
    let directory = TempDir::new("es");
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !document_requests(&node, "PUT").is_empty());
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("es-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("http://127.0.0.1:1", NAMESPACE_FORMAT);
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_elasticsearch_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of Elasticsearch `2`"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_transport_is_used_and_half_a_login_is_not_sent() {
    let _e = clean();
    let node = node();
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |args| {
        args.transport = Some(Arc::new(reqwest::Client::new()));
        args.username = "events".to_string();
    });
    target.save(ev("b", "k")).unwrap();
    assert!(node.reqs.lock().iter().all(|request| request.header("authorization").is_none()), "a username without a password is not sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_hangs_up_fails_every_operation_and_a_name_that_cannot_be_unescaped_is_not_sent() {
    let _e = clean();
    let node = node();
    let namespace = target_for(&root(&node), NAMESPACE_FORMAT, |_| {});
    let access = target_for(&root(&node), ACCESS_FORMAT, |_| {});
    assert!(namespace.is_active().unwrap());
    assert!(access.is_active().unwrap());
    assert!(namespace.save(ev("b", "100%")).is_err());
    node.hang_up.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(namespace.save(ev("b", "k")).is_err(), "the update gets no answer");
    let mut removal = ev("b", "k");
    removal.event_name = OBJECT_REMOVED_DELETE;
    assert!(namespace.save(removal).is_err(), "the existence check gets no answer");
    assert!(access.save(ev("b", "k")).is_err(), "the add gets no answer");
    assert!(is_not_connected(&namespace.is_active().unwrap_err()), "the ping gets no answer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_index_listing_that_is_no_json_or_a_refused_creation_leaves_the_target_working() {
    let _e = clean();
    let node = server(200);
    node.answer(INFO, 200, r#"{"version":{"number":"7.17.3"}}"#);
    node.answer("GET /_resolve/index/events", 200, "not json");
    let target = target_for(&root(&node), NAMESPACE_FORMAT, |_| {});
    target.save(ev("b", "k")).unwrap();
    assert!(request_lines(&node).iter().all(|line| !line.starts_with("PUT /events ")), "an index that cannot be listed is not created");
    let refusing = server(200);
    refusing.answer(INFO, 200, r#"{"version":{"number":"7.17.3"}}"#);
    refusing.answer("GET /_resolve/index/events", 200, r#"{"indices":[]}"#);
    refusing.answer("PUT /events ", 400, "{}");
    target_for(&root(&refusing), NAMESPACE_FORMAT, |_| {}).save(ev("b", "k")).unwrap();
    assert!(request_lines(&refusing).iter().any(|line| line.starts_with("PUT /events ")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_node_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("es-full");
    let target = target_for(&format!("http://{}", dead_addr()), NAMESPACE_FORMAT, |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    // no replay may run in the background: the test drives the replay of the stored event itself
    target.quit_ch.cancel();
    target.save(ev("b", "one")).unwrap();
    assert!(target.save(ev("b", "two")).unwrap_err().to_string().contains("limit"));
    let key = target.store().unwrap().list_all().pop().unwrap();
    assert!(target.send_from_store(key).is_err());
    assert_eq!(target.store().unwrap().length(), 1, "an event that could not be sent stays queued");
    target.close().unwrap();
}
