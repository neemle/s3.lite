//! The record of one request through the front: its id and clock, the request as the legacy helpers see it (headers, query,
//! host; never the body) and what the access hook learned about it (the operation, the caller). The envelope layer creates
//! it before s3s sees the request and finishes it when the response body ended; the access hook (`IamAccess::check`) or an
//! operation that authenticates by itself (POST object) fills in the identity in between.
use crate::ctx::{conn_of, new_ctx, shim_request, Prepared, RequestId};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_kernel::domain::kernel::objnames::{path2BucketObject, sysReservedBucket};
use s3lite_services::cmd::{getResource, mustGetRequestID, AppState, ReqHead};
use s3lite_services::internal::http as xhttp;
use s3lite_services::vendor::net_http as nh;
use s3lite_time::Timestamp;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// The operation of a request as the request log, the audit log and the API statistics name it.
pub(crate) struct Tracked {
    pub api: String,
    /// The bucket of the request when it exists (the per-bucket statistics count it), empty otherwise.
    pub stat_bucket: String,
}

pub(crate) struct Call {
    pub id: String,
    pub started: Timestamp,
    pub clock: Instant,
    pub state: &'static AppState,
    pub shim: nh::Request,
    pub head: Arc<ReqHead>,
    prepared: OnceLock<Prepared>,
    tracked: OnceLock<Tracked>,
}

impl Call {
    pub(crate) fn begin(state: &'static AppState, req: &axum::extract::Request) -> Call {
        let mut shim = shim_request(req.method(), req.uri(), req.headers(), &conn_of(req.extensions()));
        xhttp::alias_request_headers(&mut shim.Header); // the neutral x-s3lite-* spelling reaches the helpers under the upstream name
        let head = Arc::new(ReqHead::from_shim(&shim));
        let started = UTCNow();
        Call {
            id: mustGetRequestID(started),
            started,
            clock: Instant::now(),
            state,
            shim,
            head,
            prepared: OnceLock::new(),
            tracked: OnceLock::new(),
        }
    }

    /// The access hook (or an operation that authenticates itself) names the operation and brings the context with the
    /// caller in its request info; the API statistics start counting it.
    pub(crate) fn identify(&self, prepared: &Prepared, api: &str, bucket: &str) {
        if self.prepared.set(prepared.clone()).is_err() {
            return;
        }
        let stat_bucket = if counts_for_bucket(self.state, bucket) { bucket.to_string() } else { String::new() };
        crate::stats::begin(self.state, api, &stat_bucket);
        let _ = self.tracked.set(Tracked { api: api.to_string(), stat_bucket });
    }

    pub(crate) fn tracked(&self) -> Option<&Tracked> {
        self.tracked.get()
    }

    /// The context of the request: the one of the access hook, or, for a request that was refused before it (a bad
    /// signature, a request the guard rejected), one built from the request alone.
    pub(crate) fn context(&self) -> Ctx {
        if let Some(p) = self.prepared.get() {
            return p.ctx.clone();
        }
        let path = self.shim.URL.Path.trim_start_matches('/');
        let (bucket, object) = path.split_once('/').unwrap_or((path, ""));
        new_ctx(self.state, "Unknown", (bucket, object), &self.shim, Some(self.id.clone()))
    }

    /// The operation name for the records of a request.
    pub(crate) fn api(&self) -> &str {
        self.tracked.get().map_or("Unknown", |t| t.api.as_str())
    }

    /// The bucket and the object the request names (path style, or virtual-host style under one of the configured domains).
    pub(crate) fn target(&self) -> (String, String) {
        let domains = self.state.rt.domain_names.read().clone();
        let path = &self.shim.URL.Path;
        let resource = getResource(path, &self.shim.Host, &domains).unwrap_or_else(|_| path.clone());
        path2BucketObject(&resource)
    }

    /// The bucket the request names.
    pub(crate) fn bucket(&self) -> String {
        self.target().0
    }

    /// The request id as the legacy extension of the request carries it.
    pub(crate) fn request_id(&self) -> RequestId {
        RequestId(self.id.clone())
    }
}

/// The per-bucket statistics count a request of an existing bucket (the check of `collectAPIStats`).
fn counts_for_bucket(state: &AppState, bucket: &str) -> bool {
    if bucket.is_empty() || bucket == sysReservedBucket {
        return false;
    }
    let sys = state.buckets.bucket_metadata_sys.read();
    let Some(sys) = sys.as_ref() else { return false };
    let (meta, err) = sys.Get(bucket);
    err.is_ok() && meta.Created.timestamp() > -62_135_596_800
}

/// What the layers of the front hand around: the call of the request.
pub(crate) type SharedCall = Arc<Call>;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use s3lite_http::internal::http::ConnMeta;

    fn begin(conn: Option<ConnMeta>) -> Call {
        let state: &'static AppState = Box::leak(Box::new(AppState::new()));
        let mut req = axum::extract::Request::builder().uri("/photos/cat.png").header("host", "localhost").body(Body::empty()).unwrap();
        if let Some(conn) = conn {
            req.extensions_mut().insert(conn);
        }
        Call::begin(state, &req)
    }

    /// `aws:SecureTransport` of a bucket policy reads the connection: true on TLS, false on plain HTTP and for a request
    /// that carries no connection facts.
    #[test]
    fn the_tls_state_of_the_connection_is_the_secure_transport_value() {
        let mut tls = ConnMeta::detached();
        tls.tls = Some(Default::default());
        let call = begin(Some(tls));
        assert!(call.head.secure && call.shim.TLS.is_some());
        let plain = begin(Some(ConnMeta::detached()));
        assert!(!plain.head.secure && plain.shim.TLS.is_none());
        assert!(!begin(None).head.secure);
    }

    #[test]
    fn the_peer_address_of_the_connection_reaches_the_request() {
        let mut conn = ConnMeta::detached();
        conn.remote = "10.1.2.3:5000".to_string();
        assert_eq!(begin(Some(conn)).head.remote_addr, "10.1.2.3:5000");
    }
}
