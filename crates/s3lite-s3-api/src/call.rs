//! The record of one request through the front: its id and clock, the head of the request (headers, query,
//! host; never the body) and what the access hook learned about it (the operation, the caller). The envelope layer creates
//! it before s3s sees the request and finishes it when the response body ended; the access hook (`IamAccess::check`) or an
//! operation that authenticates by itself (POST object) fills in the identity in between.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::BucketsState;
use crate::ctx::{conn_of, head_of, new_ctx, Prepared, RequestId};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::objnames::path2_bucket_object;
use s3lite_services::cmd::{get_resource_of, must_get_request_id, AppState, ReqHead};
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
    /// The ports of the node facts and the configuration snapshots (DOS-106).
    pub host: HostPorts<'static>,
    pub head: Arc<ReqHead>,
    identified: OnceLock<(Prepared, Tracked)>,
}

impl Call {
    pub(crate) fn begin(state: &'static AppState, req: &axum::extract::Request) -> Call {
        let head = Arc::new(head_of(req.method(), req.uri(), req.headers(), &conn_of(req.extensions())));
        let started = utc_now();
        Call {
            id: must_get_request_id(started),
            started,
            clock: Instant::now(),
            state,
            host: state.host_ports(),
            head,
            identified: OnceLock::new(),
        }
    }

    /// The access hook (or an operation that authenticates itself) names the operation and brings the context with the
    /// caller in its request info; the API statistics start counting it.
    pub(crate) fn identify(&self, prepared: &Prepared, api: &str, bucket: &str) {
        self.identified.get_or_init(|| {
            let stat_bucket = if counts_for_bucket(&self.state.buckets, &self.host.node.sys_dirs(), bucket) { bucket.to_string() } else { String::new() };
            crate::stats::begin(self.state, api, &stat_bucket);
            (prepared.clone(), Tracked { api: api.to_string(), stat_bucket })
        });
    }

    pub(crate) fn tracked(&self) -> Option<&Tracked> {
        self.identified.get().map(|(_, tracked)| tracked)
    }

    /// The context of the request: the one of the access hook, or, for a request that was refused before it (a bad
    /// signature, a request the guard rejected), one built from the request alone.
    pub(crate) fn context(&self) -> Ctx {
        if let Some((prepared, _)) = self.identified.get() {
            return prepared.ctx.clone();
        }
        let path = self.head.url.path.trim_start_matches('/');
        let (bucket, object) = path.split_once('/').unwrap_or((path, ""));
        new_ctx(self.state.host_ports(), self.state.host_ports(), "Unknown", (bucket, object), &self.head, Some(self.id.clone()))
    }

    /// The operation name for the records of a request.
    pub(crate) fn api(&self) -> &str {
        self.tracked().map_or("Unknown", |tracked| tracked.api.as_str())
    }

    /// The bucket and the object the request names (path style, or virtual-host style under one of the configured domains).
    pub(crate) fn target(&self) -> (String, String) {
        let domains = self.host.node.domain_names();
        let path = &self.head.url.path;
        let resource = get_resource_of(path, &self.head.host, &domains, self.host.node.sys_dirs().reserved_bucket()).unwrap_or_else(|_| path.clone());
        path2_bucket_object(&resource)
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
fn counts_for_bucket(buckets: &BucketsState, sys: &SysDirs, bucket: &str) -> bool {
    if bucket.is_empty() || sys.reserves(bucket) {
        return false;
    }
    let sys = buckets.bucket_metadata_sys.read();
    let Some(sys) = sys.as_ref() else { return false };
    let (metadata, error) = sys.get_value(bucket);
    error.is_ok() && metadata.created.timestamp() > -62_135_596_800
}

/// What the layers of the front hand around: the call of the request.
pub(crate) type SharedCall = Arc<Call>;

impl Call {
    /// The call the envelope parked in the extensions of the request; a request that did not pass the envelope is answered
    /// as a service that is not installed yet (see `stack::panicked`).
    pub(crate) fn of(extensions: &http::Extensions) -> SharedCall {
        extensions.get::<SharedCall>().cloned().unwrap_or_else(|| std::panic::panic_any(s3lite_services::cmd::NotInitialized::of::<Call>()))
    }
}

#[cfg(test)]
mod tests;
