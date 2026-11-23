//! Tag reads and writes proxied to the targets of the replication: every replica that holds the object is authorized
//! before any tag is returned or changed, and a replica that cannot be read fails closed.
use crate::bed::{Pair, request_ctx, request_head, root_credentials, target_system, user_without_rights};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots;
use s3lite_notify::internal::event::target;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ReplicationStateSlots;
use s3lite_replication::bucket_replication::{
    ProxyRequest, get_proxy_targets, proxy_get_tagging_to_rep_target, proxy_tagging_to_rep_target,
};
use s3lite_s3client::pkg::tags;
use s3lite_service_core::cmd::AuthCtx;
use s3lite_service_core::cmd::hub_ports::{NotificationTargets, RemoteTargetAdministration, RemoteTargetCatalog};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_ACCESS_DENIED, ERR_NONE};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::replication::{Replication, SOURCE};
use crate::support::TestServer;
use s3lite_admin_types as admin_types;
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_s3client::tags::{Tags, map_to_object_tags};
use std::collections::HashMap;

fn tags_of(pairs: &[(&str, &str)]) -> Tags {
    let map: HashMap<String, String> = pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    map_to_object_tags(&map).expect("tags")
}

async fn targets_for(server: &TestServer, object: &str) -> admin_types::BucketTargets {
    get_proxy_targets(server.app, &Ctx::background(), SOURCE, object, &ObjectOptions::default()).await
}

fn set_remote_tags(remote: &crate::remote_s3::RemoteS3, object: &str, pairs: &[(&str, &str)]) {
    let mut state = remote.state.lock();
    let versions = state.versions.get_mut(object).expect("the object is on the remote");
    versions.last_mut().unwrap().tags = pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
}

fn remote_tags(remote: &crate::remote_s3::RemoteS3, object: &str) -> Vec<(String, String)> {
    remote.versions(object).last().map(|version| version.tags.clone()).unwrap_or_default()
}

/// One call of the proxied read of the tags as the root user; the tags as a string, the error, the answer of the authorization.
async fn read_as(server: &TestServer, object: &str, options: &ObjectOptions, targets: &admin_types::BucketTargets, user: Option<&s3lite_services::internal::auth::Credentials>) -> (Option<String>, Option<String>, APIErrorCode) {
    let ctx = match user {
        Some(user) => request_ctx(user, false, object),
        None => request_ctx(&root_credentials(), true, object),
    };
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object, options, targets };
    let head = request_head("GET", &format!("/{SOURCE}/{object}?tagging"));
    let (tags, proxy, code) = proxy_get_tagging_to_rep_target(&AuthCtx::of(server.app), &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;
    (tags.map(|tags| tags.string()), proxy.err.map(|error| error.to_string()), code)
}

async fn write_as(server: &TestServer, object: &str, targets: &admin_types::BucketTargets, tags: Option<&Tags>) -> (Option<String>, APIErrorCode) {
    let (ctx, options) = (request_ctx(&root_credentials(), true, object), ObjectOptions::default());
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object, options: &options, targets };
    let head = request_head("PUT", &format!("/{SOURCE}/{object}?tagging"));
    let action = if tags.is_some() { policy::PUT_OBJECT_TAGGING_ACTION } else { policy::DELETE_OBJECT_TAGGING_ACTION };
    let (proxy, code) = proxy_tagging_to_rep_target(&AuthCtx::of(server.app), &request, tags, &head, action).await;
    (proxy.err.map(|error| error.to_string()), code)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_a_replica_are_read_through_the_proxy_and_a_request_that_was_proxied_is_not_proxied_again() {
    let replication = Replication::start("tagging-read").await;
    let server = &replication.server;
    replication.remote.store("obj", b"data", &[]);
    set_remote_tags(&replication.remote, "obj", &[("color", "blue")]);
    let targets = targets_for(server, "obj").await;

    let (tags, error, code) = read_as(server, "obj", &ObjectOptions::default(), &targets, None).await;
    assert_eq!((tags.as_deref(), error, code), (Some("color=blue"), None, ERR_NONE));

    replication.remote.store("untagged", b"data", &[]);
    let (tags, error, code) = read_as(server, "untagged", &ObjectOptions::default(), &targets, None).await;
    assert_eq!((tags.as_deref(), error, code), (Some(""), None, ERR_NONE), "a replica without tags has an empty tag set");

    let requests = replication.remote.fake.requests().len();
    for proxied in [ObjectOptions { proxy_request: true, ..Default::default() }, ObjectOptions { proxy_header_set: true, ..Default::default() }] {
        let (tags, error, code) = read_as(server, "obj", &proxied, &targets, None).await;
        assert_eq!((tags, error, code), (None, None, ERR_NONE));
        assert_eq!(write_as_options(server, "obj", &targets, &proxied).await, (None, ERR_NONE));
    }
    assert_eq!(replication.remote.fake.requests().len(), requests, "a proxied request goes nowhere");
}

async fn write_as_options(server: &TestServer, object: &str, targets: &admin_types::BucketTargets, options: &ObjectOptions) -> (Option<String>, APIErrorCode) {
    let ctx = request_ctx(&root_credentials(), true, object);
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object, options, targets };
    let head = request_head("PUT", &format!("/{SOURCE}/{object}?tagging"));
    let tags = tags_of(&[("a", "b")]);
    let (proxy, code) = proxy_tagging_to_rep_target(&AuthCtx::of(server.app), &request, Some(&tags), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;
    (proxy.err.map(|error| error.to_string()), code)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_a_replica_are_written_and_removed_through_the_proxy() {
    let replication = Replication::start("tagging-write").await;
    let server = &replication.server;
    replication.remote.store("obj", b"data", &[]);
    let targets = targets_for(server, "obj").await;

    let tags = tags_of(&[("env", "prod"), ("team", "storage")]);
    assert_eq!(write_as(server, "obj", &targets, Some(&tags)).await, (None, ERR_NONE));
    let mut stored = remote_tags(&replication.remote, "obj");
    stored.sort();
    assert_eq!(stored, vec![("env".to_string(), "prod".to_string()), ("team".to_string(), "storage".to_string())]);
    let put = replication.remote.fake.requests().into_iter().find(|request| request.method == "PUT" && request.target.contains("tagging")).expect("a tagging write");
    assert_eq!(put.header(&xhttp::SRV_SOURCE_PROXY_REQUEST.to_ascii_lowercase()), Some("true"), "the write says it was proxied: {:?}", put.headers);

    assert_eq!(write_as(server, "obj", &targets, None).await, (None, ERR_NONE));
    assert!(remote_tags(&replication.remote, "obj").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_that_no_replica_takes_reports_the_last_error_and_one_that_one_takes_is_done() {
    let pair = Pair::start("tagging-write-pair").await;
    let server = pair.server();
    pair.base.remote.store("obj", b"data", &[]);
    pair.second.store("obj", b"data", &[]);
    let targets = targets_for(server, "obj").await;
    let tags = tags_of(&[("k", "v")]);

    pair.base.remote.fail_always("PUT", "/dst/obj", 403, "AccessDenied");
    assert_eq!(write_as(server, "obj", &targets, Some(&tags)).await, (None, ERR_NONE), "the replica that took the tags is enough");
    assert_eq!(remote_tags(&pair.second, "obj"), vec![("k".to_string(), "v".to_string())]);
    assert!(remote_tags(&pair.base.remote, "obj").is_empty());

    pair.second.fail_always("PUT", "/dst2/obj", 403, "AccessDenied");
    let (error, code) = write_as(server, "obj", &targets, Some(&tags)).await;
    assert_eq!(code, ERR_NONE);
    assert!(error.is_some_and(|error| error.contains("AccessDenied") || !error.is_empty()), "no replica took the tags");

    pair.base.remote.clear_failures();
    pair.second.clear_failures();
    pair.base.remote.fail_always("DELETE", "/dst/obj", 403, "AccessDenied");
    pair.second.fail_always("DELETE", "/dst2/obj", 403, "AccessDenied");
    let (error, _) = write_as(server, "obj", &targets, None).await;
    assert!(error.is_some(), "the removal failed on every replica");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_no_replica_has_is_reported_as_missing_and_one_that_one_replica_has_is_read_from_it() {
    let pair = Pair::start("tagging-missing").await;
    let server = pair.server();
    let targets = targets_for(server, "obj").await;
    let (tags, error, code) = read_as(server, "obj", &ObjectOptions::default(), &targets, None).await;
    assert!(tags.is_none() && error.is_some() && code == ERR_NONE, "no replica has the object: {error:?}");
    assert_eq!(write_as(server, "obj", &targets, Some(&tags_of(&[("k", "v")]))).await.1, ERR_NONE);
    assert!(write_as(server, "obj", &targets, Some(&tags_of(&[("k", "v")]))).await.0.is_some(), "there is nothing to write the tags to");

    pair.second.store("obj", b"data", &[]);
    set_remote_tags(&pair.second, "obj", &[("where", "second")]);
    let (tags, error, code) = read_as(server, "obj", &ObjectOptions::default(), &targets, None).await;
    assert_eq!((tags.as_deref(), error, code), (Some("where=second"), None, ERR_NONE), "a replica that lags does not hide the one that has the object");
    assert_eq!(write_as(server, "obj", &targets, Some(&tags_of(&[("k", "v")]))).await, (None, ERR_NONE));
    assert_eq!(remote_tags(&pair.second, "obj"), vec![("k".to_string(), "v".to_string())]);
    assert!(pair.base.remote.versions("obj").is_empty(), "nothing is written to the replica that does not have the object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replica_that_cannot_be_read_fails_the_request_closed() {
    let pair = Pair::start("tagging-unreadable").await;
    let server = pair.server();
    pair.base.remote.store("obj", b"data", &[]);
    pair.second.store("obj", b"data", &[]);
    pair.base.remote.fail_always("GET", "/dst/obj", 403, "AccessDenied");
    let targets = targets_for(server, "obj").await;

    let (tags, error, code) = read_as(server, "obj", &ObjectOptions::default(), &targets, None).await;
    assert!(tags.is_none() && error.is_some() && code == ERR_NONE, "the tags of the replica that could be read are not disclosed: {tags:?} {error:?}");
    let (error, code) = write_as(server, "obj", &targets, Some(&tags_of(&[("k", "v")]))).await;
    assert!(error.is_some() && code == ERR_NONE);
    assert!(remote_tags(&pair.second, "obj").is_empty(), "nothing is written while one replica cannot be read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_an_available_target_the_request_fails_with_the_connection_error() {
    let replication = Replication::start("tagging-unavailable").await;
    let server = &replication.server;
    replication.remote.store("obj", b"data", &[]);
    let (ctx, system) = (Ctx::background(), target_system(server));

    let none = admin_types::BucketTargets::default();
    let (tags, error, code) = read_as(server, "obj", &ObjectOptions::default(), &none, None).await;
    assert!(tags.is_none() && code == ERR_NONE);
    assert!(error.is_some_and(|error| error.contains("no available remote replication target")), "the reason is told");
    assert!(write_as(server, "obj", &none, None).await.0.is_some());

    let mut target = system.get_remote_bucket_target_by_arn(&ctx, SOURCE, &replication.arn);
    target.disable_proxy = true;
    system.set_target(&ctx, SOURCE, &target, true).await.expect("update the target");
    let targets = targets_for(server, "obj").await;
    assert_eq!(targets.targets.len(), 1);
    let (tags, error, _) = read_as(server, "obj", &ObjectOptions::default(), &targets, None).await;
    assert!(tags.is_none() && error.is_some(), "a target that does not proxy is not available");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_without_the_permission_is_refused_before_any_tag_is_returned_or_changed() {
    let replication = Replication::start("tagging-denied").await;
    let server = &replication.server;
    replication.remote.store("obj", b"data", &[]);
    set_remote_tags(&replication.remote, "obj", &[("color", "blue")]);
    let user = user_without_rights(server, "taguserwithoutrights").await;
    let targets = targets_for(server, "obj").await;

    let (tags, error, code) = read_as(server, "obj", &ObjectOptions::default(), &targets, Some(&user)).await;
    assert_eq!((tags, error, code), (None, None, ERR_ACCESS_DENIED), "the tags of a replica that was read are authorized first");

    let missing = targets_for(server, "missing").await;
    let (tags, _, code) = read_as(server, "missing", &ObjectOptions::default(), &missing, Some(&user)).await;
    assert!(tags.is_none() && code == ERR_ACCESS_DENIED, "the absence of an object is not disclosed either");

    let none = admin_types::BucketTargets::default();
    let (_, _, code) = read_as(server, "obj", &ObjectOptions::default(), &none, Some(&user)).await;
    assert_eq!(code, ERR_ACCESS_DENIED);

    let (ctx, options) = (request_ctx(&user, false, "obj"), ObjectOptions::default());
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "obj", options: &options, targets: &targets };
    let (proxy, code) = proxy_tagging_to_rep_target(&AuthCtx::of(server.app), &request, Some(&tags_of(&[("k", "v")])), &request_head("PUT", &format!("/{SOURCE}/obj?tagging")), policy::PUT_OBJECT_TAGGING_ACTION).await;
    assert!(proxy.err.is_none() && code == ERR_ACCESS_DENIED, "the write is refused before any replica is written to");
    assert_eq!(remote_tags(&replication.remote, "obj"), vec![("color".to_string(), "blue".to_string())]);

    replication.remote.fail_always("GET", "/dst/obj", 403, "AccessDenied");
    let (tags, _, code) = read_as(server, "obj", &ObjectOptions::default(), &targets, Some(&user)).await;
    assert!(tags.is_none() && code == ERR_ACCESS_DENIED, "an unreadable replica is authorized too");
    assert_eq!(remote_tags(&replication.remote, "obj"), vec![("color".to_string(), "blue".to_string())], "nothing changed");
}
