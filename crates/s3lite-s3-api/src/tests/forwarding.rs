//! Site replication: the parts, the listing, the completion and the abort of a multipart upload that another site started go to that
//! site, which holds the upload; the upload id carries the deployment id of the site that made it.
use s3lite_services::cmd::site_replication_system;
use super::remote::Remote;
use super::{run, Gateway, Req, Setup};
use axum::body::Body;
use base64::Engine as _;
use http::StatusCode;
use s3lite_http::internal::handlers::{new_forwarder, Forwarder};
use s3lite_services::admin_types::PeerInfo;
use std::sync::Arc;
use tower::ServiceExt;

const REMOTE_SITE: &str = "remote-site";

struct Sites {
    local: &'static Gateway,
    remote: Remote,
    bucket: String,
}

/// A local site that knows the remote one as a peer of its site replication, and a bucket of that name on the remote.
async fn sites() -> Sites {
    let remote = Remote::start(Setup::bare()).await;
    remote.gateway.state.cells.rt.deployment_id_ptr.store(Some(Arc::new(REMOTE_SITE.to_string())));
    let local: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup::bare()).await));
    local.state.cells.rt.deployment_id_ptr.store(Some(Arc::new("local-site".to_string())));
    let peers = site_replication_system(&local.state.repl);
    *peers.enabled.write() = true;
    peers.state.write().peers.insert(
        REMOTE_SITE.to_string(),
        PeerInfo { endpoint: format!("http://{}", remote.endpoint), name: "remote".to_string(), deployment_id: REMOTE_SITE.to_string(), ..Default::default() },
    );
    local.state.infra.forwarder.svc_set(Some(Arc::new(new_forwarder(Forwarder { pass_host: true, ..Default::default() }))));
    let bucket = local.bucket_name("forwarded");
    assert_eq!(Req::put(&bucket).send(remote.gateway).await.status, StatusCode::OK);
    Sites { local, remote, bucket }
}

async fn upload_on_remote(sites: &Sites, key: &str) -> String {
    let started = Req::post(&format!("{}/{key}", sites.bucket)).query("uploads", "").send(sites.remote.gateway).await;
    let id = started.element("UploadId").expect("an upload id");
    let named = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&id).expect("base64");
    assert!(String::from_utf8_lossy(&named).starts_with("remote-site."), "the upload id names the site that made it");
    id
}

#[test]
fn an_upload_of_another_site_is_served_by_that_site() {
    run(async {
        let sites = sites().await;
        let key = format!("{}/big", sites.bucket);
        let id = upload_on_remote(&sites, "big").await;
        let part = Req::put(&key).query("partNumber", "1").query("uploadId", &id).body("part held by the remote").send(sites.local).await;
        assert_eq!(part.status, StatusCode::OK, "{}", part.shown());
        let etag = part.header("etag").to_string();
        assert!(!etag.is_empty(), "the answer of the remote comes back with its headers");
        let listed = Req::get(&key).query("uploadId", &id).send(sites.local).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.shown());
        assert!(listed.text().contains("<PartNumber>1</PartNumber>"), "{}", listed.shown());
        let done = Req::post(&key)
            .query("uploadId", &id)
            .body(format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>"))
            .send(sites.local)
            .await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        let stored = Req::get(&key).send(sites.remote.gateway).await;
        assert_eq!(stored.body.as_ref(), b"part held by the remote");
        assert_eq!(Req::head(&key).send(sites.local).await.status, StatusCode::NOT_FOUND, "the local site holds nothing");
        let second = upload_on_remote(&sites, "aborted").await;
        let aborted = Req::delete(&format!("{}/aborted", sites.bucket)).query("uploadId", &second).send(sites.local).await;
        assert_eq!(aborted.status, StatusCode::NO_CONTENT, "{}", aborted.shown());
        let gone = Req::get(&format!("{}/aborted", sites.bucket)).query("uploadId", &second).send(sites.remote.gateway).await;
        assert_eq!(gone.error_code(), "NoSuchUpload", "{}", gone.shown());
    });
}

#[test]
fn an_upload_that_is_not_another_sites_is_served_here() {
    run(async {
        let sites = sites().await;
        let key = format!("{}/mine", sites.bucket);
        let peers = site_replication_system(&sites.local.state.repl);
        // without site replication every upload is local
        *peers.enabled.write() = false;
        assert_eq!(Req::put(&sites.bucket).send(sites.local).await.status, StatusCode::OK);
        let started = Req::post(&key).query("uploads", "").send(sites.local).await;
        let id = started.element("UploadId").expect("an upload id");
        let part = Req::put(&key).query("partNumber", "1").query("uploadId", &id).body("local part").send(sites.local).await;
        assert_eq!(part.status, StatusCode::OK, "{}", part.shown());
        let listed = Req::get(&sites.bucket).query("uploads", "").send(sites.local).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.shown());
        // with it, an upload of this site, of a site that is not in the group, or no upload id at all is not forwarded
        // (the signed calls of a site without the replicator account are refused by the authentication that follows)
        *peers.enabled.write() = true;
        peers.state.write().peers.insert(
            "local-site".to_string(),
            PeerInfo { endpoint: "http://127.0.0.1:1".to_string(), name: "local".to_string(), deployment_id: "local-site".to_string(), ..Default::default() },
        );
        let own = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("local-site.1234");
        let strange = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("some-other-site.1234");
        for upload in [own.as_str(), strange.as_str(), "plain", ""] {
            let served = Req::put(&key).query("partNumber", "1").query("uploadId", upload).body("x").send(sites.local).await;
            assert!(served.status.is_client_error(), "{upload}: {}", served.shown());
        }
        let bucket_level = Req::get(&sites.bucket).query("uploads", "").send(sites.local).await;
        assert!(bucket_level.status.is_client_error(), "{}", bucket_level.shown());
        let without_object = Req::put(&sites.bucket).query("partNumber", "1").query("uploadId", &id).send(sites.local).await;
        assert!(without_object.status.is_client_error(), "{}", without_object.shown());
    });
}

#[test]
fn a_peer_that_cannot_be_reached_is_a_bad_gateway() {
    run(async {
        let sites = sites().await;
        let id = upload_on_remote(&sites, "k").await;
        let target = format!("{}/k", sites.bucket);
        let peers = site_replication_system(&sites.local.state.repl);
        // no forwarder is installed
        sites.local.state.infra.forwarder.svc_set(None);
        let refused = Req::put(&target).query("partNumber", "1").query("uploadId", &id).body("x").send(sites.local).await;
        assert_eq!(refused.status, StatusCode::BAD_GATEWAY, "{}", refused.shown());
        sites.local.state.infra.forwarder.svc_set(Some(Arc::new(new_forwarder(Forwarder { pass_host: true, ..Default::default() }))));
        // the peer answers on a port nobody listens on
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let closed_port = closed.local_addr().expect("address").port();
        drop(closed);
        peers.state.write().peers.get_mut(REMOTE_SITE).expect("the peer").endpoint = format!("http://127.0.0.1:{closed_port}");
        let unreachable = Req::put(&target).query("partNumber", "1").query("uploadId", &id).body("x").send(sites.local).await;
        assert!(unreachable.status.is_server_error(), "{}", unreachable.shown());
        // a peer whose address is not a URL is not forwarded to
        peers.state.write().peers.get_mut(REMOTE_SITE).expect("the peer").endpoint = "not a url".to_string();
        let local = Req::put(&target).query("partNumber", "1").query("uploadId", &id).body("x").send(sites.local).await;
        assert!(local.status.is_client_error(), "{}", local.shown());
        // a peer address without a host cannot be addressed either
        peers.state.write().peers.get_mut(REMOTE_SITE).expect("the peer").endpoint = "file:///somewhere".to_string();
        let hostless = Req::put(&target).query("partNumber", "1").query("uploadId", &id).body("x").send(sites.local).await;
        assert!(hostless.status.is_client_error(), "{}", hostless.shown());
        // a peer without a port is addressed by its host (nothing listens on the default port here)
        peers.state.write().peers.get_mut(REMOTE_SITE).expect("the peer").endpoint = "http://127.0.0.1".to_string();
        let default_port = Req::put(&target).query("partNumber", "1").query("uploadId", &id).body("x").send(sites.local).await;
        assert!(default_port.status.is_server_error(), "{}", default_port.shown());
    });
}

#[test]
fn a_body_that_breaks_off_while_it_is_forwarded_is_a_bad_gateway() {
    run(async {
        let sites = sites().await;
        let id = upload_on_remote(&sites, "k").await;
        let uri = format!("/{}/k?partNumber=1&uploadId={id}", sites.bucket);
        let broken = Body::from_stream(futures::stream::once(async { Err::<bytes::Bytes, std::io::Error>(std::io::Error::other("the client went away")) }));
        let request = http::Request::builder().method("PUT").uri(uri).header("host", "localhost:9000").body(broken).expect("request");
        let response = sites.local.stack.clone().oneshot(request).await.expect("the stack never fails");
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    });
}
