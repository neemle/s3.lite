//! Reading an object this node does not have from the replication target that has it (active-active replication).
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ReplicationStateSlots;
use s3lite_replication::bucket_replication::{
    ProxyRequest, get_proxy_targets, proxy_get_to_replication_target,
    proxy_head_to_replication_target,
};
use s3lite_service_core::cmd::hub_ports::NotificationTargets;
use s3lite_types::cmd::HTTPRangeSpec;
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
use tokio::io::AsyncReadExt;

async fn targets_for(replication: &Replication, object: &str, options: &ObjectOptions) -> s3lite_admin_types::BucketTargets {
    get_proxy_targets(replication.server.app, &Ctx::background(), SOURCE, object, options).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_only_the_target_has_is_read_through_the_proxy() {
    let replication = Replication::start("proxy-read").await;
    let app = replication.server.app;
    replication.remote.store("remote-only", b"remote data", &[("content-type", "text/plain"), ("x-amz-meta-color", "green")]);
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication, "remote-only", &options).await;
    assert_eq!(targets.targets.len(), 1);
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "remote-only", options: &options, targets: &targets };

    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(proxy.proxy && proxy.err.is_none());
    assert_eq!((info.size, info.content_type.as_str(), info.name.as_str()), (11, "text/plain", "remote-only"));
    assert_eq!(info.user_defined.get("X-Amz-Meta-Color").or_else(|| info.user_defined.get("x-amz-meta-color")).map(String::as_str), Some("green"), "{:?}", info.user_defined);

    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
    assert!(proxy.proxy && error.is_none());
    let mut body = Vec::new();
    reader.expect("a reader").reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"remote data");

    let range = HTTPRangeSpec { is_suffix_length: false, start: 2, end: 5 };
    let (reader, _, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, Some(&range), ::http::HeaderMap::new()).await;
    assert!(error.is_none());
    let mut reader = reader.expect("a reader of the range");
    assert_eq!(reader.obj_info.size, 11, "the size of a ranged read is the size of the whole object, as the Content-Range reports it");
    let mut body = Vec::new();
    reader.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"mote");

    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 500, end: 600 };
    let (_, proxy) = proxy_head_to_replication_target(&app.repl, &request, Some(&beyond)).await;
    assert!(!proxy.proxy && proxy.err.is_some(), "a range the target cannot satisfy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_nobody_has_is_not_proxied_and_a_proxied_request_is_not_proxied_again() {
    let replication = Replication::start("proxy-missing").await;
    let app = replication.server.app;
    let (ctx, options) = (Ctx::background(), ObjectOptions::default());
    let targets = targets_for(&replication, "nobody-has-it", &options).await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "nobody-has-it", options: &options, targets: &targets };
    let (info, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
    assert!(!proxy.proxy && proxy.err.is_some() && info.name.is_empty());
    let (reader, proxy, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
    assert!(reader.is_none() && !proxy.proxy && error.is_none());

    replication.remote.store("there", b"x", &[]);
    for proxied in [ObjectOptions { proxy_request: true, ..Default::default() }, ObjectOptions { proxy_header_set: true, ..Default::default() }] {
        assert!(targets_for(&replication, "there", &proxied).await.targets.is_empty(), "no targets for a request that was proxied");
        let targets = targets_for(&replication, "there", &options).await;
        let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &proxied, targets: &targets };
        let (_, proxy) = proxy_head_to_replication_target(&app.repl, &request, None).await;
        assert!(!proxy.proxy && proxy.err.is_none());
    }
    let suspended = ObjectOptions { version_suspended: true, ..Default::default() };
    assert!(targets_for(&replication, "there", &suspended).await.targets.is_empty());

    replication.server.make_bucket("plain").await;
    assert!(get_proxy_targets(app, &ctx, "plain", "there", &options).await.targets.is_empty(), "a bucket without replication has no targets to read from");
    assert!(get_proxy_targets(app, &ctx, "no-such-bucket", "there", &options).await.targets.is_empty());
}
