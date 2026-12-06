//! The reads of an object this node does not have that go to the targets of the replication: which targets are tried, what
//! a failing target costs, and what the proxied read answers.
use crate::bed::{Pair, target_system};
use crate::prelude::*;
use crate::replication::{Replication, SOURCE};
use s3lite_admin_types as admin_types;
use tokio::io::AsyncReadExt;

async fn targets_for(server: &crate::support::TestServer, object: &str) -> admin_types::BucketTargets {
    get_proxy_targets(server.app, &Ctx::background(), SOURCE, object, &ObjectOptions::default()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_is_offline_is_not_read_and_the_read_is_not_an_error() {
    let replication = Replication::start("proxy-offline").await;
    let app = replication.server.app;
    replication.remote.store("there", b"data", &[]);
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication.server, "there").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &targets };
    let (_, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(proxy.proxy, "the target is online and has the object");

    let system = target_system(&replication.server);
    let client = system.get_remote_target_client(SOURCE, &replication.arn).expect("the client of the target");
    let address = client.endpoint_url();
    let endpoint = url::Url::parse(&format!("{}://{}", address.scheme, address.host)).expect("the endpoint of the target");
    system.is_offline(&endpoint);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    system.mark_offline(&endpoint);
    assert!(system.is_offline(&endpoint));

    let requests_before = replication.remote.fake.requests().len();
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(!proxy.proxy && proxy.err.is_none() && info.name.is_empty(), "nobody was asked");
    assert_eq!(replication.remote.fake.requests().len(), requests_before, "no call went to the offline target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_whose_proxy_is_disabled_is_not_read() {
    let replication = Replication::start("proxy-disabled").await;
    let app = replication.server.app;
    replication.remote.store("there", b"data", &[]);
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let system = target_system(&replication.server);
    let mut target = system.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn);
    target.disable_proxy = true;
    system.set_target(&ctx, SOURCE, &target, true).await.expect("update the target");

    let targets = targets_for(&replication.server, "there").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &targets };
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(!proxy.proxy && proxy.err.is_none() && info.name.is_empty());
    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
    assert!(reader.is_none() && !proxy.proxy && error.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failing_target_is_passed_over_for_the_next_one_and_the_last_failure_is_reported_when_nobody_has_the_object() {
    let pair = Pair::start("proxy-pair").await;
    let app = pair.server().app;
    pair.second.store("obj", b"second", &[]);
    pair.base.remote.fail_always("HEAD", "/dst/obj", 403, "AccessDenied");
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(pair.server(), "obj").await;
    assert_eq!(targets.targets.len(), 2, "both rules select the object");
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "obj", options: &options, targets: &targets };
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(proxy.proxy && proxy.err.is_none(), "the target that has the object serves, whichever is asked first");
    assert_eq!((info.size, info.name.as_str(), info.bucket.as_str()), (6, "obj", SOURCE));

    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "nobody-has-it", options: &options, targets: &targets };
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(!proxy.proxy && info.name.is_empty());
    assert!(proxy.err.is_some(), "the answer of the last target is the reason");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_head_of_a_proxied_object_carries_its_encoding_version_and_storage_class() {
    let replication = Replication::start("proxy-head").await;
    let app = replication.server.app;
    let version_id = replication.remote.store("zipped", b"packed", &[("content-encoding", "gzip"), ("content-type", "application/x-tar"), ("x-amz-storage-class", "REDUCED_REDUNDANCY"), ("x-amz-meta-color", "blue"), ("x-amz-tagging-count", "2")]);
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication.server, "zipped").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "zipped", options: &options, targets: &targets };
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(proxy.proxy);
    assert_eq!(info.content_encoding, "gzip");
    assert_eq!((info.content_type.as_str(), info.storage_class.as_str(), info.version_id.as_str()), ("application/x-tar", "REDUCED_REDUNDANCY", version_id.as_str()));
    assert_eq!(info.size, 6);
    assert!(!info.user_defined.keys().any(|key| key.eq_ignore_ascii_case("x-amz-tagging-count")), "the tag count is not metadata of the object: {:?}", info.user_defined);
    assert!(info.user_defined.iter().any(|(key, value)| key.eq_ignore_ascii_case("x-amz-meta-color") && value == "blue"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_range_that_cannot_be_asked_for_is_not_sent_to_any_target() {
    let replication = Replication::start("proxy-bad-range").await;
    let app = replication.server.app;
    replication.remote.store("there", b"0123456789", &[]);
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication.server, "there").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &targets };
    let backwards = HTTPRangeSpec { is_suffix_length: false, start: 5, end: 2 };
    let before = replication.remote.fake.requests().len();
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, Some(&backwards)).await;
    assert!(!proxy.proxy && proxy.err.is_none() && info.name.is_empty(), "the range is dropped with a log, the target is not asked");
    assert_eq!(replication.remote.fake.requests().len(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_proxied_read_whose_body_the_target_refuses_reports_the_error_and_the_object_it_found() {
    let replication = Replication::start("proxy-get-fails").await;
    let app = replication.server.app;
    replication.remote.store("there", b"0123456789", &[]);
    replication.remote.fail_always("GET", "/dst/there", 403, "AccessDenied");
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication.server, "there").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &targets };
    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
    assert!(reader.is_none(), "no reader");
    assert!(proxy.proxy, "the head found the object");
    assert!(error.is_some());

    replication.remote.clear_failures();
    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
    assert!(proxy.proxy && error.is_none());
    let mut body = Vec::new();
    reader.expect("a reader").reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"0123456789");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ranged_read_of_a_proxied_object_reports_the_size_of_the_whole_object() {
    let replication = Replication::start("proxy-ranged").await;
    let app = replication.server.app;
    replication.remote.store("there", b"0123456789", &[]);
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication.server, "there").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &targets };
    let range = HTTPRangeSpec { is_suffix_length: false, start: 2, end: 5 };
    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, Some(&range), ::http::HeaderMap::new()).await;
    assert!(proxy.proxy && error.is_none());
    let mut reader = reader.expect("a reader of the range");
    assert_eq!(reader.obj_info.size, 10, "the size comes from the Content-Range of the answer");
    let mut body = Vec::new();
    reader.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"2345");

    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 500, end: 600 };
    let (_, proxy) = proxy_head_to_replication_target(&app.repl, &request, Some(&beyond)).await;
    assert!(!proxy.proxy && proxy.err.is_some(), "a range the target cannot satisfy is reported, and no other target is asked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_that_was_proxied_already_or_a_suspended_version_has_no_targets_to_read() {
    let replication = Replication::start("proxy-no-targets").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    replication.remote.store("there", b"data", &[]);
    for options in [ObjectOptions { version_suspended: true, ..Default::default() }, ObjectOptions { proxy_request: true, ..Default::default() }, ObjectOptions { proxy_header_set: true, ..Default::default() }] {
        assert!(get_proxy_targets(app, &ctx, SOURCE, "there", &options).await.targets.is_empty());
    }
    let targets = targets_for(&replication.server, "there").await;
    for proxied in [ObjectOptions { proxy_request: true, ..Default::default() }, ObjectOptions { proxy_header_set: true, ..Default::default() }] {
        let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &proxied, targets: &targets };
        let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
        assert!(info.name.is_empty() && !proxy.proxy && proxy.err.is_none(), "a proxied request is not proxied again");
    }
    replication.server.make_bucket("plain").await;
    assert!(get_proxy_targets(app, &ctx, "plain", "there", &ObjectOptions::default()).await.targets.is_empty(), "no replication configuration, no targets");
    assert!(get_proxy_targets(app, &ctx, "no-such-bucket", "there", &ObjectOptions::default()).await.targets.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_nobody_holds_is_passed_over_and_a_condition_that_fails_stops_the_read() {
    let replication = Replication::start("proxy-part-unheld").await;
    let app = replication.server.app;
    replication.remote.store("there", b"0123456789", &[]);
    let ctx = Ctx::background();
    let failing: CheckPreconditionFn = std::sync::Arc::new(|_info: ObjectInfo| Box::pin(async { true }));
    let conditional = ObjectOptions { check_precond_fn: Some(failing), ..Default::default() };
    let targets = targets_for(&replication.server, "there").await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &conditional, targets: &targets };
    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
    assert!(reader.is_none() && proxy.proxy && error.is_some(), "the object was found, and the condition of the request does not hold for it");

    let unheld = admin_types::BucketTargets { targets: vec![admin_types::BucketTarget { arn: "arn:s3lite:replication::unheld:dst".to_string(), ..Default::default() }], ..Default::default() };
    let options = ObjectOptions::default();
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &unheld };
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(info.name.is_empty() && !proxy.proxy && proxy.err.is_none(), "a target nobody holds is not asked");
}
