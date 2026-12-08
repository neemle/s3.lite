use s3lite_types::reloc::reserved::SYS_RESERVED_BUCKET;
use s3lite_ports::cmd::*;
use s3lite_services::cmd::{AppState, BucketsState, InfraState};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tower::Service;
use crate::site_pair::Faults;
use crate::site_pair::body::Body;
use crate::site_pair::scratch::Scratch;
use crate::site_pair::SiteNode;

fn answer(status: u16, body: String) -> http::Response<Body> {
    http::Response::builder().status(status).header("content-type", "application/xml").body(Body::new(Full::new(Bytes::from(body)))).unwrap()
}

/// Whether `path` (without its slashes at the ends) is the liveness or the readiness probe below the reserved root `reserved`.
fn is_health_probe(reserved: &str, path: &str) -> bool {
    let probe = path.strip_prefix(reserved).and_then(|rest| rest.strip_prefix("/health/"));
    matches!(probe, Some("live" | "ready"))
}

/// The S3 calls of site replication on a peer, answered from the object layer of the site.
async fn s3_front(app: &'static AppState, scratch: Scratch, faults: Arc<Faults>, request: http::Request<hyper::body::Incoming>) -> http::Response<Body> {
    if faults.s3_failing.load(std::sync::atomic::Ordering::SeqCst) {
        return answer(503, "<Error><Code>ServiceUnavailable</Code><Message>failing on purpose</Message></Error>".to_string());
    }
    let path = request.uri().path().trim_matches('/').to_string();
    let query = request.uri().query().unwrap_or_default().to_string();
    let method = request.method().as_str().to_string();
    let reserved = SYS_RESERVED_BUCKET.get();
    if path.contains('/') && !path.starts_with(&format!("{reserved}/")) && query.is_empty() {
        return scratch_object(&scratch, &method, &path, request).await;
    }
    match (method.as_str(), path.as_str(), query.as_str()) {
        ("GET", "", _) => list_buckets_answer(&app.infra).await,
        ("GET" | "HEAD", probe, _) if is_health_probe(reserved, probe) => answer(200, String::new()),
        ("HEAD", bucket, "") => bucket_head_answer(&app.infra, bucket).await,
        ("GET", bucket, "versioning=" | "versioning") => versioning_answer(&app.buckets, bucket).await,
        ("GET", bucket, "object-lock=" | "object-lock") => object_lock_answer(&app.buckets, bucket).await,
        _ => answer(501, "<Error><Code>NotImplemented</Code><Message>not served by the site fake</Message></Error>".to_string()),
    }
}

/// The bucket listing (`GET /`) of the site.
async fn list_buckets_answer(infra: &'static InfraState) -> http::Response<Body> {
    let ctx = Ctx::background();
    let server_objects = infra.object_layer().expect("object layer");
    let buckets = server_objects.list_buckets(&ctx, BucketOptions::default()).await.unwrap_or_default();
    let listed: String = buckets.iter().map(|bucket| format!("<Bucket><Name>{}</Name><CreationDate>{}</CreationDate></Bucket>", bucket.name, bucket.created.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))).collect();
    answer(200, format!("<ListAllMyBucketsResult><Owner><ID>site</ID></Owner><Buckets>{listed}</Buckets></ListAllMyBucketsResult>"))
}

/// `HEAD /bucket`: 200 when the site has the bucket, else 404.
async fn bucket_head_answer(infra: &'static InfraState, bucket: &str) -> http::Response<Body> {
    let ctx = Ctx::background();
    let server_objects = infra.object_layer().expect("object layer");
    let found = server_objects.get_bucket_info(&ctx, bucket, BucketOptions::default()).await.is_ok();
    answer(if found { 200 } else { 404 }, String::new())
}

/// `GET /bucket?versioning`.
async fn versioning_answer(buckets: &'static BucketsState, bucket: &str) -> http::Response<Body> {
    let status = if buckets.bucket_versioning_sys.enabled(bucket).await { "<Status>Enabled</Status>" } else { "" };
    answer(200, format!("<VersioningConfiguration>{status}</VersioningConfiguration>"))
}

/// `GET /bucket?object-lock`.
async fn object_lock_answer(buckets: &'static BucketsState, bucket: &str) -> http::Response<Body> {
    match buckets.bucket_object_lock_sys.get_value(bucket).await {
        Ok(config) if config.lock_enabled => answer(200, "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>".to_string()),
        _ => answer(404, "<Error><Code>ObjectLockConfigurationNotFoundError</Code><Message>no lock</Message></Error>".to_string()),
    }
}

async fn scratch_object(scratch: &Scratch, method: &str, path: &str, request: http::Request<hyper::body::Incoming>) -> http::Response<Body> {
    match method {
        "PUT" => {
            let content = request.into_body().collect().await.map(http_body_util::Collected::to_bytes).unwrap_or_default();
            scratch.lock().unwrap().insert(path.to_string(), content);
            http::Response::builder().status(200).header("etag", "\"0123456789abcdef\"").body(Body::empty()).unwrap()
        }
        "GET" => match scratch.lock().unwrap().get(path).cloned() {
            Some(content) => http::Response::builder()
                .status(200)
                .header("etag", "\"0123456789abcdef\"")
                .header("last-modified", "Wed, 21 Oct 2015 07:28:00 GMT")
                .header("content-type", "application/octet-stream")
                .body(Body::new(Full::new(content)))
                .unwrap(),
            None => answer(404, "<Error><Code>NoSuchKey</Code><Message>no such key</Message></Error>".to_string()),
        },
        _ => answer(501, "<Error><Code>NotImplemented</Code><Message>not served by the site fake</Message></Error>".to_string()),
    }
}

/// A call of a peer: the RPC to the routes of the site, anything else to the S3 front.
async fn answer_call(mut routes: tonic::service::Routes, app: &'static AppState, front: (Scratch, Arc<Faults>), request: http::Request<hyper::body::Incoming>) -> Result<http::Response<Body>, std::convert::Infallible> {
    let is_rpc = request.headers().get("content-type").and_then(|value| value.to_str().ok()).is_some_and(|value| value.starts_with("application/grpc"));
    if !is_rpc {
        return Ok(s3_front(app, front.0, front.1, request).await);
    }
    routes.call(request).await.map(|response| response.map(Body::new))
}

/// The accept loop of a site: every connection of a peer is served by the RPC routes and the S3 front.
pub(super) async fn accept_peers(listener: TcpListener, routes: tonic::service::Routes, app: &'static AppState, front: (Scratch, Arc<Faults>)) {
    let mut connections = JoinSet::new();
    loop {
        listener.accept().await.into_iter().for_each(|(stream, _)| {
            let (routes, front) = (routes.clone(), front.clone());
            let service = hyper::service::service_fn(move |request: http::Request<hyper::body::Incoming>| answer_call(routes.clone(), app, front.clone(), request));
            connections.spawn(async move {
                let builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
                let _ = builder.serve_connection(TokioIo::new(stream), service).await;
            });
        });
    }
}

/// Two sites that do not know each other yet.
pub async fn two_sites(tag: &str) -> (SiteNode, SiteNode) {
    (SiteNode::start(&format!("{tag}-a")).await, SiteNode::start(&format!("{tag}-b")).await)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_probes_below_the_reserved_root_are_health_probes() {
        assert!(super::is_health_probe("acme", "acme/health/live"));
        assert!(super::is_health_probe("acme", "acme/health/ready"));
        assert!(!super::is_health_probe("acme", "acme/health/cluster"));
        assert!(!super::is_health_probe("acme", "acme/other"));
        assert!(!super::is_health_probe("acme", "bucket/health/live"));
    }
}
