//! ServerApi implemented as signed HTTP requests to the server's own listener: the same path the Go console takes
//! through its madmin / minio-go clients, so the server authorizes and executes every console operation.
//! The composition root injects the listener address (this adapter reads no globals).
use crate::console::backend::{BackendError, BackendResult};
use crate::console::iam_port::Identity;
use crate::console::server_port::{Plane, PresignReq, ServerApi, ServerReq, ServerResp, ServerStream, Target};
use crate::minio_go::signer::{self, SignRequest};
use async_trait::async_trait;
use bytes::Bytes;
use md5::Md5;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

/// Listener describes where the server's own API listens.
#[derive(Debug, Clone, Default)]
pub struct Listener {
    /// host:port the console connects to.
    pub host_port: String,
    pub secure: bool,
    pub region: String,
}

/// ListenerFn reads the current listener (the address is known only after the server started).
pub type ListenerFn = Arc<dyn Fn() -> Listener + Send + Sync>;

/// Loopback is the `ServerApi` adapter.
pub struct Loopback {
    listener: ListenerFn,
    local: reqwest::Client,
    external: reqwest::Client,
}

/// Endpoint is a resolved request target: where to connect and with which credentials.
struct Endpoint {
    host_port: String,
    secure: bool,
    region: String,
    access_key: String,
    secret_key: String,
}

fn client(skip_verify: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .danger_accept_invalid_certs(skip_verify)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .no_proxy()
        .build()
        .unwrap_or_default()
}

fn transport(e: impl std::fmt::Display) -> BackendError {
    BackendError::new(500, format!("{}", e))
}

impl Loopback {
    pub fn new(listener: ListenerFn) -> Loopback {
        Loopback { listener, local: client(true), external: client(false) }
    }

    fn endpoint(&self, who: &Identity, target: &Option<Target>) -> Endpoint {
        match target {
            Some(t) => Endpoint {
                host_port: t.endpoint.clone(),
                secure: t.secure,
                region: if t.region.is_empty() { "us-east-1".into() } else { t.region.clone() },
                access_key: t.access_key.clone(),
                secret_key: t.secret_key.clone(),
            },
            None => {
                let l = (self.listener)();
                let region = if l.region.is_empty() { "us-east-1".to_string() } else { l.region };
                Endpoint {
                    host_port: l.host_port,
                    secure: l.secure,
                    region,
                    access_key: who.access_key.clone(),
                    secret_key: who.secret_key.clone(),
                }
            }
        }
    }

    fn http(&self, target: &Option<Target>) -> &reqwest::Client {
        if target.is_some() {
            &self.external
        } else {
            &self.local
        }
    }
}

fn wire_path(req: &ServerReq) -> String {
    match req.plane {
        Plane::Admin => format!("/minio/admin/v3{}", req.path),
        Plane::Kms => format!("/minio/kms/v1{}", req.path),
        _ => format!("/{}", signer::encodePath(req.path.trim_start_matches('/'))),
    }
}

fn host_header(host_port: &str, secure: bool) -> String {
    let default = if secure { ":443" } else { ":80" };
    host_port.strip_suffix(default).unwrap_or(host_port).to_string()
}

/// signed builds the request (URL + signed headers) for a plane `Admin` or `S3`.
fn signed(ep: &Endpoint, req: &ServerReq) -> (String, Vec<(String, String)>) {
    let path = wire_path(req);
    let mut sr = SignRequest {
        method: req.method.to_string(),
        host: host_header(&ep.host_port, ep.secure),
        path: path.clone(),
        query: req.query.clone(),
        headers: req.headers.clone(),
    };
    let payload = hex::encode(Sha256::digest(&req.body));
    sr.set_header("X-Amz-Content-Sha256", &payload);
    if req.plane == Plane::Admin && !req.body.is_empty() && sr.header("Content-Type").is_none() {
        sr.set_header("Content-Type", "application/octet-stream");
    }
    if req.plane == Plane::S3 && !req.body.is_empty() {
        use base64::Engine;
        let md5 = Md5::digest(&req.body);
        sr.set_header("Content-Md5", &base64::engine::general_purpose::STANDARD.encode(md5));
    }
    let now = crate::domain::kernel::gotime::Now();
    signer::SignV4(&mut sr, &ep.access_key, &ep.secret_key, "", &ep.region, &payload, now);
    let scheme = if ep.secure { "https" } else { "http" };
    let q = signer::canonicalQuery(&req.query);
    let url = if q.is_empty() {
        format!("{}://{}{}", scheme, ep.host_port, path)
    } else {
        format!("{}://{}{}?{}", scheme, ep.host_port, path, q)
    };
    (url, sr.headers)
}

/// own_url checks that an absolute URL points at the server's own listener (shared links never leave it).
fn own_url(l: &Listener, url: &str) -> bool {
    let scheme = if l.secure { "https" } else { "http" };
    let prefix = format!("{}://{}/", scheme, l.host_port);
    url.starts_with(&prefix)
}

impl Loopback {
    async fn execute(&self, who: &Identity, req: &ServerReq) -> BackendResult<reqwest::Response> {
        let method = reqwest::Method::from_bytes(req.method.as_bytes()).map_err(transport)?;
        let (url, headers) = if req.plane == Plane::Url {
            if !own_url(&(self.listener)(), &req.path) {
                return Err(BackendError::bad_request("the link does not point at this server"));
            }
            (req.path.clone(), Vec::new())
        } else {
            signed(&self.endpoint(who, &req.target), req)
        };
        let mut rb = self.http(&req.target).request(method, url);
        for (k, v) in headers {
            rb = rb.header(k, v);
        }
        if !req.body.is_empty() {
            rb = rb.body(req.body.clone());
        }
        rb.send().await.map_err(transport)
    }
}

fn header_pairs(resp: &reqwest::Response) -> Vec<(String, String)> {
    resp.headers()
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_string(), v.to_string())))
        .collect()
}

#[async_trait]
impl ServerApi for Loopback {
    async fn send(&self, who: &Identity, req: ServerReq) -> BackendResult<ServerResp> {
        let resp = self.execute(who, &req).await?;
        let (status, headers) = (resp.status().as_u16(), header_pairs(&resp));
        let body: Bytes = resp.bytes().await.map_err(transport)?;
        Ok(ServerResp { status, headers, body })
    }

    async fn stream(&self, who: &Identity, req: ServerReq) -> BackendResult<ServerStream> {
        use futures::StreamExt;
        let resp = self.execute(who, &req).await?;
        let (status, headers) = (resp.status().as_u16(), header_pairs(&resp));
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            let mut s = resp.bytes_stream();
            while let Some(item) = s.next().await {
                let item = item.map_err(std::io::Error::other);
                if tx.send(item).await.is_err() {
                    break;
                }
            }
        });
        Ok(ServerStream { status, headers, body: rx })
    }

    fn presign_get(&self, who: &Identity, req: &PresignReq<'_>) -> BackendResult<String> {
        let ep = self.endpoint(who, &None);
        let path = format!("/{}/{}", signer::encodePath(req.bucket), signer::encodePath(req.key));
        let query = if req.version.is_empty() { vec![] } else { vec![("versionId".to_string(), req.version.to_string())] };
        let sr = SignRequest {
            method: "GET".into(),
            host: host_header(&ep.host_port, ep.secure),
            path: path.clone(),
            query,
            headers: vec![],
        };
        let now = crate::domain::kernel::gotime::Now();
        let q = signer::PreSignV4(&sr, &ep.access_key, &ep.secret_key, "", &ep.region, req.expires_secs as i64, now);
        let scheme = if ep.secure { "https" } else { "http" };
        Ok(format!("{}://{}{}?{}", scheme, ep.host_port, path, signer::canonicalQuery(&q)))
    }

    fn seal(&self, who: &Identity, data: &[u8]) -> BackendResult<Vec<u8>> {
        crate::madmin::EncryptData(&who.secret_key, data).map_err(transport)
    }

    fn open(&self, who: &Identity, data: &[u8]) -> BackendResult<Vec<u8>> {
        crate::madmin::DecryptData(&who.secret_key, std::io::Cursor::new(data)).map_err(transport)
    }
}
