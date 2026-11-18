//! S3 client v7 Client.
//!
//! Signatures follow the Go API with `context.Context` kept as a leading, *generic* argument
//! (`ctx: &C`, any type, ignored) because call sites pass `&Context`, `&CancellationToken`,
//! `&context::Background()`, `&r.Context()`, ... interchangeably.
//!
//! The network layer is real: hand written Signature V4/V2 (`signer.rs`), request building,
//! retry and error decoding (`request.rs`), XML (de)serialisation (`xml.rs`) on top of reqwest.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;

use super::object::*;
use super::pkg::tags::Tags;
use super::request::*;
use super::signer;
use super::types::*;
use super::xml::{self, el, escape, XML_HEADER};

const S3_NAMESPACE: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

/// Client implements Amazon S3 compatible methods. Cheap to clone (shared state).
#[derive(Clone)]
pub struct Client {
    pub(super) inner: Arc<ClientInner>,
}

impl Default for Client {
    fn default() -> Self {
        Client { inner: Arc::new(ClientInner::new(URL::default(), ClientOptions::default()).expect("default client")) }
    }
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("endpoint", &self.inner.endpoint_url.string()).finish()
    }
}

/// New - instantiate s3.lite client Client, adds automatic verification of signature.
pub fn new<O: IntoOptions>(endpoint: &str, options: O) -> Result<Client> {
    let options = options.into_options();
    if endpoint.trim() == "" {
        return Err(anyhow::Error::new(ErrorResponse {
            status_code: 400,
            code: "InvalidEndpoint".to_string(),
            message: "Endpoint url cannot be empty".to_string(),
            ..Default::default()
        }));
    }
    // endpoint may carry a scheme; otherwise derive from opts.Secure.
    let (scheme, host) = match endpoint.split_once("://") {
        Some((s, h)) => (s.to_string(), h.trim_end_matches('/').to_string()),
        None => (if options.secure { "https".to_string() } else { "http".to_string() }, endpoint.trim_end_matches('/').to_string()),
    };
    if host.contains('/') {
        // endpoint with a path prefix is kept in Path
    }
    let (host, path) = match host.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{p}")),
        None => (host, String::new()),
    };
    let endpoint_url = URL { scheme: scheme, host: host, path: path, raw_query: String::new() };
    Ok(Client { inner: Arc::new(ClientInner::new(endpoint_url, options)?) })
}

/// DefaultTransport - this default transport is similar to http.DefaultTransport
/// but with additional param DisableCompression is set to true to avoid
/// decompressing content with 'gzip' encoding.
pub fn default_transport(secure: bool) -> Result<Arc<dyn std::any::Any + Send + Sync>> {
    Ok(Arc::new(new_http_client(secure, &TlsOptions::default())?))
}

/// Background health check: every `every` it probes an offline endpoint until `stop` is set.
async fn health_loop(inner: Arc<ClientInner>, stop: Arc<AtomicBool>, probe: String, every: Duration) {
    loop {
        tokio::time::sleep(every).await;
        if stop.load(Ordering::SeqCst) {
            return;
        }
        if inner.is_offline() {
            probe_back_online(&inner, &probe).await;
        }
    }
}

/// Flips an offline client back online when the endpoint answers (with anything but a network failure).
async fn probe_back_online(inner: &ClientInner, probe: &str) {
    let ok = match tokio::time::timeout(Duration::from_secs(3), inner.bucket_region_probe(probe)).await {
        Ok(Ok(_)) => true,
        Ok(Err(e)) => !is_network_or_host_down(&e, false),
        Err(_) => false,
    };
    if ok {
        let _ = inner.health_status.compare_exchange(HEALTH_OFFLINE, HEALTH_ONLINE, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// Query parameters accepted by the presign calls (Go: url.Values).
pub trait ReqParams {
    fn to_pairs(&self) -> Vec<(String, String)>;
}

/// Any map-like `url.Values` (e.g. the vendored `url::Values`, which derefs to a `HashMap`).
impl<T: std::ops::Deref<Target = HashMap<String, Vec<String>>> + ?Sized> ReqParams for T {
    fn to_pairs(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (k, vs) in self.iter() {
            for v in vs {
                out.push((k.clone(), v.clone()));
            }
        }
        out
    }
}

/// Bucket and key of an object.
#[derive(Debug, Clone, Copy)]
pub struct ObjectRef<'a> {
    pub bucket_name: &'a str,
    pub object_name: &'a str,
}

impl<'a> ObjectRef<'a> {
    pub fn new(bucket_name: &'a str, object_name: &'a str) -> ObjectRef<'a> {
        ObjectRef { bucket_name, object_name }
    }
}

/// A multipart upload: the object it builds and its upload id.
#[derive(Debug, Clone, Copy)]
pub struct UploadRef<'a> {
    pub dest: ObjectRef<'a>,
    pub upload_id: &'a str,
}

impl<'a> UploadRef<'a> {
    pub fn new(bucket_name: &'a str, object_name: &'a str, upload_id: &'a str) -> UploadRef<'a> {
        UploadRef { dest: ObjectRef::new(bucket_name, object_name), upload_id }
    }
}

/// An upload as the internals see it: destination, size, options and the optional digests of the caller.
pub(super) struct PutArgs<'a> {
    pub dest: ObjectRef<'a>,
    pub size: i64,
    pub opts: &'a PutObjectOptions,
    pub md5_base64: &'a str,
    pub sha256_hex: &'a str,
}

/// One part of a multipart upload that is read from a reader: which part and how many bytes.
struct PartSlice<'a> {
    up: UploadRef<'a>,
    part_number: i32,
    len: i64,
}

/// Default retention of an object lock configuration: mode, validity and unit (`DAYS` or `YEARS`) are optional.
#[derive(Default)]
pub struct DefaultRetention<'a> {
    pub mode: Option<RetentionMode>,
    pub validity: Option<u32>,
    pub unit: Option<&'a str>,
}

/// Retention of an object version: mode and until date are optional.
#[derive(Default)]
pub struct ObjectRetention<'a> {
    pub version_id: &'a str,
    pub mode: Option<RetentionMode>,
    pub retain_until: Option<Timestamp>,
    pub governance_bypass: bool,
}

/// Arguments of `Core.ListObjects` (V1 listing page).
#[derive(Debug, Clone, Copy, Default)]
pub struct ListArgs<'a> {
    pub prefix: &'a str,
    pub marker: &'a str,
    pub delimiter: &'a str,
    pub max_keys: i32,
}

/// Arguments of `Core.CopyObjectPart`: copies (a range of) `src` into part `partID` of the upload of `dest`.
pub struct CopyPartArgs<'a> {
    pub src: ObjectRef<'a>,
    pub dest: ObjectRef<'a>,
    pub upload_id: &'a str,
    pub part_id: i32,
    pub start_offset: i64,
    pub length: i64,
    pub metadata: HashMap<String, String>,
}

/// The outcome of a HEAD: the object, or the partial information and the error of a failed response.
async fn partial_stat(dest: ObjectRef<'_>, version_id: &str, resp: reqwest::Response) -> (ObjectInfo, Option<anyhow::Error>) {
    let status = resp.status().as_u16();
    let h = resp.headers().clone();
    if status == 200 || status == 206 {
        return match to_object_info(dest.bucket_name, dest.object_name, &h) {
            Ok(i) => (i, None),
            Err(e) => (ObjectInfo::default(), Some(e)),
        };
    }
    let delete_marker = header_str(&h, "x-amz-delete-marker") == "true";
    let partial = ObjectInfo { version_id: header_str(&h, "x-amz-version-id"), is_delete_marker: delete_marker, replication_ready: header_str(&h, "x-minio-replication-ready") == "true", ..Default::default() };
    let body = resp.bytes().await.unwrap_or_default();
    if status == 405 && version_id != "" && delete_marker {
        let er = ErrorResponse { status_code: 405, code: "MethodNotAllowed".into(), message: "The specified method is not allowed against this resource.".into(), bucket_name: dest.bucket_name.to_string(), key: dest.object_name.to_string(), ..Default::default() };
        return (partial, Some(anyhow::Error::new(er)));
    }
    (partial, Some(anyhow::Error::new(resp_to_error(status, &h, &body, dest.bucket_name, dest.object_name))))
}

/// The DELETE request of an object (version), with the replication headers of the internal options.
fn remove_meta(bucket_name: &str, object_name: &str, options: &RemoveObjectOptions) -> ReqMeta {
    let i = &options.internal;
    ReqMeta::new(bucket_name, object_name)
        .q_if(options.version_id != "", "versionId", &options.version_id)
        .h_if(options.governance_bypass, "X-Amz-Bypass-Governance-Retention", "true")
        .h_if(options.force_delete, "X-Minio-Force-Delete", "true")
        .h_if(i.replication_delete_marker, "X-Minio-Source-DeleteMarker", "true")
        .h_if(!i.replication_m_time.is_zero(), "X-Minio-Source-Mtime", &format_rfc3339_nano(&i.replication_m_time))
        .h_if(i.replication_status.0 != "", "X-Amz-Replication-Status", &i.replication_status.0)
        .h_if(i.replication_request, "X-Minio-Source-Replication-Request", "true")
        .h_if(i.replication_validity_check, "X-Minio-Source-Replication-Check", "true")
}

/// Task behind `RemoveObjects`: deletes the objects received on `objectsCh` in batches of 1000 and reports failures.
async fn remove_objects_task(inner: Arc<ClientInner>, bucket: String, mut objects_ch: mpsc::Receiver<ObjectInfo>, governance_bypass: bool, sender: mpsc::Sender<RemoveObjectError>) {
    if let Err(e) = check_bucket(&bucket) {
        let _ = sender.send(RemoveObjectError { err: Some(e), ..Default::default() }).await;
        return;
    }
    loop {
        let (batch, done) = next_batch(&mut objects_ch).await;
        if batch.is_empty() {
            break;
        }
        for e in inner.remove_multi_objects(&bucket, &batch, governance_bypass).await {
            if sender.send(e).await.is_err() {
                return;
            }
        }
        if done {
            break;
        }
    }
}

/// Up to 1000 objects from the channel; the flag tells that the channel is closed.
async fn next_batch(ch: &mut mpsc::Receiver<ObjectInfo>) -> (Vec<ObjectInfo>, bool) {
    let mut batch: Vec<ObjectInfo> = Vec::new();
    while batch.len() < 1000 {
        match ch.recv().await {
            Some(o) => batch.push(o),
            None => return (batch, true),
        }
    }
    (batch, false)
}

/// The `?tagging` request of an object (version); `proxyRequest` marks a replication proxy request.
fn tagging_meta(bucket_name: &str, object_name: &str, version_id: &str, proxy_request: &str) -> ReqMeta {
    ReqMeta::new(bucket_name, object_name)
        .q("tagging", "")
        .q_if(version_id != "", "versionId", version_id)
        .h_if(proxy_request != "", "X-Minio-Source-Proxy-Request", proxy_request)
}

/// The Retention document of an object version.
fn retention_body(retention: &ObjectRetention<'_>) -> String {
    let mut body = format!("{XML_HEADER}<Retention xmlns=\"{S3_NAMESPACE}\">");
    if let Some(m) = &retention.mode {
        body.push_str(&el("Mode", &m.0));
    }
    if let Some(t) = &retention.retain_until {
        body.push_str(&el("RetainUntilDate", &t.format("%Y-%m-%dT%H:%M:%SZ").to_string()));
    }
    body.push_str("</Retention>");
    body
}

impl Client {
    /// SetAppInfo - add application details to user agent.
    pub fn set_app_info(&self, app_name: &str, app_version: &str) {
        // if app name and version are not set, we do not set a new user agent.
        if app_name != "" && app_version != "" {
            *self.inner.app_name.lock() = app_name.to_string();
            *self.inner.app_version.lock() = app_version.to_string();
        }
    }

    /// EndpointURL returns the URL of the S3 endpoint.
    pub fn endpoint_url(&self) -> URL {
        self.inner.endpoint_url.clone()
    }

    /// IsOnline returns true if the client has not been marked offline.
    pub fn is_online(&self) -> bool {
        !self.is_offline()
    }

    /// IsOffline returns true if the client has been marked offline.
    pub fn is_offline(&self) -> bool {
        self.inner.is_offline()
    }

    /// HealthCheck starts a background health check; returns a stop function.
    /// While the endpoint is marked offline (a network error was observed) the check probes it
    /// periodically and flips the client back online once a valid response is received.
    pub fn health_check(&self, hc_duration: Duration) -> Result<Box<dyn Fn() + Send + Sync>> {
        if hc_duration < Duration::from_secs(1) {
            return Err(anyhow!("health check duration should be at least 1 second"));
        }
        // already running
        if self.inner.hc_stop.lock().is_some() {
            return Ok(Box::new(|| {}));
        }
        let stop = Arc::new(AtomicBool::new(false));
        *self.inner.hc_stop.lock() = Some(stop.clone());
        self.inner.health_status.store(HEALTH_ONLINE, Ordering::SeqCst);
        let probe = format!("probe-bucket-sign-{}", uuid::Uuid::new_v4().simple());
        tokio::spawn(health_loop(self.inner.clone(), stop.clone(), probe, hc_duration));
        let inner = self.inner.clone();
        Ok(Box::new(move || {
            stop.store(true, Ordering::SeqCst);
            *inner.hc_stop.lock() = None;
            inner.health_status.store(HEALTH_UNKNOWN, Ordering::SeqCst);
        }))
    }

    // ---- buckets -------------------------------------------------------------------------------

    /// MakeBucket creates a new bucket with bucketName with a context to control cancellations and timeouts.
    pub async fn make_bucket<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, options: MakeBucketOptions) -> Result<()> {
        // S3 client makeBucket: s3utils.CheckValidBucketNameStrict (a plain error, not an ErrorResponse)
        super::pkg::s3utils::check_valid_bucket_name_strict(bucket_name)?;
        let c = &*self.inner;
        let location = if options.region != "" {
            options.region.clone()
        } else if c.opts.region != "" {
            c.opts.region.clone()
        } else {
            c.bucket_region_cached("")
        };
        let mut metadata = ReqMeta::new(bucket_name, "");
        metadata.location = location.clone();
        if options.object_locking {
            metadata = metadata.h("X-Amz-Bucket-Object-Lock-Enabled", "true");
        }
        if options.force_create {
            metadata = metadata.h("X-Minio-Force-Create", "true");
        }
        if location != DEFAULT_REGION {
            let body = format!("{}<CreateBucketConfiguration xmlns=\"{}\"><LocationConstraint>{}</LocationConstraint></CreateBucketConfiguration>", XML_HEADER, S3_NAMESPACE, escape(&location));
            metadata = metadata.xml_body(body.into_bytes());
        }
        c.execute("PUT", metadata).await?;
        c.bucket_loc.lock().insert(bucket_name.to_string(), location);
        Ok(())
    }

    /// BucketExists verifies if bucket exists and you have permission to access it.
    pub async fn bucket_exists<C: ?Sized>(&self, _ctx: &C, bucket_name: &str) -> Result<bool> {
        check_bucket(bucket_name)?;
        match self.inner.execute("HEAD", ReqMeta::new(bucket_name, "")).await {
            Ok(_) => Ok(true),
            Err(e) => {
                if to_error_response(&e).code == "NoSuchBucket" {
                    return Ok(false);
                }
                Err(e)
            }
        }
    }

    /// ListBuckets list all buckets owned by this authenticated user.
    pub async fn list_buckets<C: ?Sized>(&self, _ctx: &C) -> Result<Vec<BucketInfo>> {
        let response = self.inner.execute("GET", ReqMeta::new("", "")).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let mut out = Vec::new();
        if let Some(buckets) = root.child("Buckets") {
            for b in buckets.all("Bucket") {
                out.push(BucketInfo { name: b.text_of("Name"), creation_date: parse_iso_time(&b.text_of("CreationDate")).unwrap_or_else(go_time0) });
            }
        }
        Ok(out)
    }

    /// GetBucketVersioning gets the versioning configuration set on a bucket.
    pub async fn get_bucket_versioning<C: ?Sized>(&self, _ctx: &C, bucket_name: &str) -> Result<BucketVersioningConfiguration> {
        check_bucket(bucket_name)?;
        let response = self.inner.execute("GET", ReqMeta::new(bucket_name, "").q("versioning", "")).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let mut config = BucketVersioningConfiguration::default();
        if body.is_empty() {
            return Ok(config);
        }
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        config.status = root.text_of("Status");
        config.mfa_delete = root.text_of("MfaDelete");
        if let Some(ex) = root.child("ExcludedPrefixes") {
            for p in ex.all("Prefix") {
                config.excluded_prefixes.push(p.text.clone());
            }
        }
        config.exclude_folders = root.text_of("ExcludeFolders") == "true";
        Ok(config)
    }

    /// GetObjectLockConfig gets object lock configuration of given bucket.
    /// Returns (objectLock, mode, validity, unit).
    pub async fn get_object_lock_config<C: ?Sized>(&self, _ctx: &C, bucket_name: &str) -> Result<(String, Option<RetentionMode>, Option<u32>, Option<String>)> {
        check_bucket(bucket_name)?;
        let response = self.inner.execute("GET", ReqMeta::new(bucket_name, "").q("object-lock", "")).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let object_lock = root.text_of("ObjectLockEnabled");
        let (mut mode, mut validity, mut unit) = (None, None, None);
        if let Some(dr) = root.child("Rule").and_then(|r| r.child("DefaultRetention")) {
            let m = dr.text_of("Mode");
            if m != "" {
                mode = Some(RetentionMode(m));
            }
            if dr.has("Days") {
                validity = dr.text_of("Days").trim().parse::<u32>().ok();
                unit = Some("DAYS".to_string());
            } else if dr.has("Years") {
                validity = dr.text_of("Years").trim().parse::<u32>().ok();
                unit = Some("YEARS".to_string());
            }
        }
        Ok((object_lock, mode, validity, unit))
    }

    // ---- generic bucket sub-resource configuration (lifecycle, replication, policy, ...) ---------

    /// GetBucketConfig fetches the raw document of a bucket sub-resource (`lifecycle`, `replication`,
    /// `tagging`, `policy`, `notification`, `encryption`, `cors`, ...).
    pub async fn get_bucket_config<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, subresource: &str) -> Result<Vec<u8>> {
        check_bucket(bucket_name)?;
        let response = self.inner.execute("GET", ReqMeta::new(bucket_name, "").q(subresource, "")).await?;
        Ok(response.bytes().await.map_err(anyhow::Error::new)?.to_vec())
    }

    /// GetBucketLifecycle returns the lifecycle configuration XML.
    pub async fn get_bucket_lifecycle<C: ?Sized>(&self, ctx: &C, bucket_name: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.get_bucket_config(ctx, bucket_name, "lifecycle").await?).to_string())
    }

    /// GetBucketReplication returns the replication configuration XML.
    pub async fn get_bucket_replication<C: ?Sized>(&self, ctx: &C, bucket_name: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.get_bucket_config(ctx, bucket_name, "replication").await?).to_string())
    }

    /// GetBucketPolicy returns the bucket policy JSON.
    pub async fn get_bucket_policy<C: ?Sized>(&self, ctx: &C, bucket_name: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.get_bucket_config(ctx, bucket_name, "policy").await?).to_string())
    }

    /// GetBucketTagging fetches the bucket tags.
    pub async fn get_bucket_tagging<C: ?Sized>(&self, ctx: &C, bucket_name: &str) -> Result<Tags> {
        let body = self.get_bucket_config(ctx, bucket_name, "tagging").await?;
        super::pkg::tags::parse_bucket_xml(&body[..])
    }

    // ---- objects -------------------------------------------------------------------------------

    /// StatObject verifies if object exists, you have permission to access it
    /// and returns information about the object.
    pub async fn stat_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: StatObjectOptions) -> Result<ObjectInfo> {
        self.inner.stat_object(bucket_name, object_name, &options).await
    }

    /// StatObjectPartial is StatObject returning, together with the error, the partial object
    /// information carried by the failed response (version id, delete marker, replication ready).
    pub async fn stat_object_partial<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: StatObjectOptions) -> (ObjectInfo, Option<anyhow::Error>) {
        if let Err(e) = check_bucket(bucket_name).and_then(|_| check_object(object_name)) {
            return (ObjectInfo::default(), Some(e));
        }
        let metadata = super::object::get_meta(bucket_name, object_name, &options);
        match self.inner.execute_raw("HEAD", metadata).await {
            Err(e) => (ObjectInfo::default(), Some(e)),
            Ok(response) => partial_stat(ObjectRef::new(bucket_name, object_name), &options.version_id, response).await,
        }
    }

    /// GetObject wrapper function that accepts a request context. The returned object is lazy:
    /// the first Read / Stat issues the request.
    pub async fn get_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: GetObjectOptions) -> Result<Object> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        Ok(Object::lazy(self.inner.clone(), bucket_name, object_name, options))
    }

    /// PutObject creates an object in a bucket.
    ///
    /// Sizes below the part size (16MiB by default) are uploaded with one PUT, larger ones with a
    /// multipart upload; `size == -1` streams the reader in `PartSize` (default 64MiB) buffers.
    pub async fn put_object<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, _ctx: &C, bucket_name: &str, object_name: &str, mut reader: R, size: i64, options: PutObjectOptions) -> Result<UploadInfo> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let c = &*self.inner;
        let dest = ObjectRef::new(bucket_name, object_name);
        if size < 0 && options.disable_multipart {
            return Err(err_invalid_argument("Object size -1 is not supported with DisableMultipart"));
        }
        let part_size = if options.part_size > 0 { options.part_size as i64 } else { MIN_PART_SIZE };
        let args = PutArgs { dest, size, opts: &options, md5_base64: "", sha256_hex: "" };
        if size >= 0 && (size < part_size || options.disable_multipart) {
            return c.put_object_single(&args, &mut reader).await;
        }
        if size < 0 {
            return c.put_object_unknown_size(dest, &mut reader, &options).await;
        }
        c.put_object_multipart(&args, &mut reader).await
    }

    /// RemoveObject removes an object from a bucket.
    pub async fn remove_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: RemoveObjectOptions) -> Result<()> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        self.inner.execute("DELETE", remove_meta(bucket_name, object_name, &options)).await?;
        Ok(())
    }

    /// RemoveObjects removes multiple objects from a bucket while it is possible to specify objects
    /// versions which are received from objectsCh. Remove failures are sent back via error channel.
    pub fn remove_objects<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, objects_ch: mpsc::Receiver<ObjectInfo>, options: RemoveObjectsOptions) -> mpsc::Receiver<RemoveObjectError> {
        let (sender, receiver) = mpsc::channel::<RemoveObjectError>(1);
        tokio::spawn(remove_objects_task(self.inner.clone(), bucket_name.to_string(), objects_ch, options.governance_bypass, sender));
        receiver
    }

    /// ListObjects returns objects list after evaluating the passed options.
    /// A listing error is delivered as an ObjectInfo with `Err` set.
    pub fn list_objects<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, options: ListObjectsOptions) -> mpsc::Receiver<ObjectInfo> {
        let (sender, receiver) = mpsc::channel::<ObjectInfo>(1);
        let inner = self.inner.clone();
        let bucket = bucket_name.to_string();
        tokio::spawn(async move {
            inner.list_task(&bucket, options, sender).await;
        });
        receiver
    }

    // ---- tagging / retention ------------------------------------------------------------------

    /// GetObjectTagging fetches object tag(s) with options to target a specific object version in a versioned bucket.
    pub async fn get_object_tagging<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: GetObjectTaggingOptions) -> Result<Tags> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let metadata = tagging_meta(bucket_name, object_name, &options.version_id, &options.internal.replication_proxy_request);
        let response = self.inner.execute("GET", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        super::pkg::tags::parse_object_xml(&body[..])
    }

    /// PutObjectTagging replaces or creates object tag(s) with options
    /// to specify a version ID
    pub async fn put_object_tagging<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, object_tags: &Tags, options: PutObjectTaggingOptions) -> Result<()> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let metadata = tagging_meta(bucket_name, object_name, &options.version_id, &options.internal.replication_proxy_request);
        let metadata = metadata.xml_body(object_tags.marshal_xml()?);
        self.inner.execute("PUT", metadata).await?;
        Ok(())
    }

    /// RemoveObjectTagging removes object tag(s) with options to control a specific object
    /// version in a versioned bucket
    pub async fn remove_object_tagging<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: RemoveObjectTaggingOptions) -> Result<()> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let metadata = tagging_meta(bucket_name, object_name, &options.version_id, &options.internal.replication_proxy_request);
        self.inner.execute("DELETE", metadata).await?;
        Ok(())
    }

    /// GetObjectRetention retrieves retention mode and until date of an object version.
    pub async fn get_object_retention<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, version_id: &str) -> Result<(Option<RetentionMode>, Option<Timestamp>)> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let mut metadata = ReqMeta::new(bucket_name, object_name).q("retention", "");
        if version_id != "" {
            metadata = metadata.q("versionId", version_id);
        }
        let response = self.inner.execute("GET", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let mode = root.text_of("Mode");
        let until = root.text_of("RetainUntilDate");
        Ok((if mode == "" { None } else { Some(RetentionMode(mode)) }, parse_iso_time(&until)))
    }

    /// PutObjectRetention sets retention mode and until date of an object version.
    pub async fn put_object_retention<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, retention: ObjectRetention<'_>) -> Result<()> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let body = retention_body(&retention);
        let metadata = ReqMeta::new(bucket_name, object_name)
            .q("retention", "")
            .q_if(retention.version_id != "", "versionId", retention.version_id)
            .h_if(retention.governance_bypass, "X-Amz-Bypass-Governance-Retention", "true");
        self.inner.execute("PUT", metadata.xml_body(body.into_bytes())).await?;
        Ok(())
    }

    /// GetObjectLegalHold gets legal-hold status of given object.
    pub async fn get_object_legal_hold<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, version_id: &str) -> Result<Option<LegalHoldStatus>> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let mut metadata = ReqMeta::new(bucket_name, object_name).q("legal-hold", "");
        if version_id != "" {
            metadata = metadata.q("versionId", version_id);
        }
        let response = self.inner.execute("GET", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let state = root.text_of("Status");
        Ok(if state == "" { None } else { Some(LegalHoldStatus(state)) })
    }

    /// PutObjectLegalHold sets the legal-hold status (`ON` / `OFF`) of an object version.
    pub async fn put_object_legal_hold<C: ?Sized>(&self, _ctx: &C, dest: ObjectRef<'_>, version_id: &str, status: &LegalHoldStatus) -> Result<()> {
        check_bucket(dest.bucket_name)?;
        check_object(dest.object_name)?;
        let body = format!("{}<LegalHold xmlns=\"{}\"><Status>{}</Status></LegalHold>", XML_HEADER, S3_NAMESPACE, escape(&status.0));
        let metadata = ReqMeta::new(dest.bucket_name, dest.object_name).q("legal-hold", "").q_if(version_id != "", "versionId", version_id);
        self.inner.execute("PUT", metadata.xml_body(body.into_bytes())).await?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Core -- low level API: no automatic multipart, raw responses.

/// Core - Inherits Client and adds new methods to expose the low level S3 APIs.
#[derive(Clone, Default, Debug)]
pub struct Core {
    pub client: Client,
}

impl std::ops::Deref for Core {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.client
    }
}

/// NewCore - Returns new initialized a Core client, this CoreClient should be
/// only used under special conditions such as need to access lower primitives
/// and being able to use them to write your own wrappers.
pub fn new_core<O: IntoOptions>(endpoint: &str, options: O) -> Result<Core> {
    let client = new(endpoint, options)?;
    Ok(Core { client: client })
}

impl Core {
    /// ListObjects - List all the objects at a prefix (V1 API).
    pub async fn list_objects(&self, bucket: &str, args: ListArgs<'_>) -> Result<ListBucketResult> {
        check_bucket(bucket)?;
        let metadata = ReqMeta::new(bucket, "")
            .q("prefix", args.prefix)
            .q("marker", args.marker)
            .q("delimiter", args.delimiter)
            .q("encoding-type", "url")
            .q_if(args.max_keys > 0, "max-keys", &args.max_keys.to_string());
        let response = self.inner.execute("GET", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        parse_list_result(&body, bucket, false)
    }

    /// ListObjectsV2 - Lists all the objects at a prefix, similar to ListObjects() but uses
    /// continuationToken instead of marker to support iteration over the results.
    pub async fn list_objects_v2(&self, bucket_name: &str, object_prefix: &str, start_after: &str, continuation_token: &str, delimiter: &str, maxkeys: i32) -> Result<ListBucketV2Result> {
        check_bucket(bucket_name)?;
        let metadata = ReqMeta::new(bucket_name, "")
            .q("list-type", "2")
            .q("prefix", object_prefix)
            .q("delimiter", delimiter)
            .q("encoding-type", "url")
            .q_if(continuation_token != "", "continuation-token", continuation_token)
            .q_if(start_after != "", "start-after", start_after)
            .q_if(maxkeys > 0, "max-keys", &maxkeys.to_string());
        let response = self.inner.execute("GET", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        parse_list_result(&body, bucket_name, true)
    }

    /// CopyObject - copies an object from source object to destination object on server side.
    pub async fn copy_object<C: ?Sized>(&self, _ctx: &C, source_bucket: &str, source_object: &str, dest_bucket: &str, dest_object: &str, metadata: HashMap<String, String>, src_opts: CopySrcOptions, dst_opts: PutObjectOptions) -> Result<ObjectInfo> {
        check_bucket(source_bucket)?;
        check_object(source_object)?;
        check_bucket(dest_bucket)?;
        check_object(dest_object)?;
        let meta = copy_object_meta(ObjectRef::new(dest_bucket, dest_object), &metadata, &dst_opts);
        let meta = copy_source_headers(meta, source_bucket, source_object, &src_opts);
        let response = self.inner.execute("PUT", meta).await?;
        let h = response.headers().clone();
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        if root.name == "Error" {
            return Err(error_document(&root, dest_bucket, dest_object));
        }
        Ok(ObjectInfo {
            key: dest_object.to_string(),
            e_tag: trim_etag(&root.text_of("ETag")),
            last_modified: parse_iso_time(&root.text_of("LastModified")).unwrap_or_else(go_time0),
            version_id: header_str(&h, "x-amz-version-id"),
            ..Default::default()
        })
    }

    /// CopyObjectPart - creates a part in a multipart upload by copying (a part of) an existing object.
    pub async fn copy_object_part<C: ?Sized>(&self, _ctx: &C, args: CopyPartArgs<'_>) -> Result<CompletePart> {
        args.validate()?;
        let metadata = args.request_meta()?;
        let response = self.inner.execute("PUT", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        if root.name == "Error" {
            return Err(error_document(&root, args.dest.bucket_name, args.dest.object_name));
        }
        Ok(complete_part_of_xml(&root, args.part_id))
    }

    /// PutObject - Upload object. Uploads using single PUT call.
    pub async fn put_object<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, _ctx: &C, bucket: &str, object: &str, mut data: R, size: i64, md5_base64: &str, sha256_hex: &str, options: PutObjectOptions) -> Result<UploadInfo> {
        check_bucket(bucket)?;
        check_object(object)?;
        let args = PutArgs { dest: ObjectRef::new(bucket, object), size, opts: &options, md5_base64, sha256_hex };
        self.inner.put_object_single(&args, &mut data).await
    }

    /// NewMultipartUpload - Initiates new multipart upload and returns the new uploadID.
    pub async fn new_multipart_upload<C: ?Sized>(&self, _ctx: &C, bucket: &str, object: &str, options: PutObjectOptions) -> Result<String> {
        check_bucket(bucket)?;
        check_object(object)?;
        self.inner.perform_new_multipart_upload(bucket, object, &options).await
    }

    /// PutObjectPart - Upload an object part.
    pub async fn put_object_part<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, _ctx: &C, bucket: &str, object: &str, upload_id: &str, part_id: i32, mut data: R, size: i64, options: PutObjectPartOptions) -> Result<ObjectPart> {
        check_bucket(bucket)?;
        check_object(object)?;
        check_part_args(upload_id, part_id)?;
        let metadata = part_request_meta(UploadRef::new(bucket, object, upload_id), part_id, &options);
        if size < 0 {
            // unknown size: buffer
            let mut buffer = Vec::new();
            read_to_end(&mut data, &mut buffer).await?;
            let sz = buffer.len() as i64;
            let response = self.inner.execute("PUT", ReqMeta { body: Bytes::from(buffer), ..metadata }).await?;
            return Ok(part_from_response(part_id, sz, response.headers()));
        }
        let response = self.inner.execute_stream(metadata, &mut data, size).await?;
        Ok(part_from_response(part_id, size, response.headers()))
    }

    /// ListObjectParts - List uploaded parts of an incomplete upload.x
    pub async fn list_object_parts<C: ?Sized>(&self, _ctx: &C, up: UploadRef<'_>, part_number_marker: i32, max_parts: i32) -> Result<Vec<ObjectPart>> {
        check_bucket(up.dest.bucket_name)?;
        check_object(up.dest.object_name)?;
        if up.upload_id == "" {
            return Err(err_invalid_argument("UploadID cannot be empty."));
        }
        let mut out = Vec::new();
        let mut marker = part_number_marker;
        loop {
            let metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name)
                .q("uploadId", up.upload_id)
                .q_if(marker > 0, "part-number-marker", &marker.to_string())
                .q_if(max_parts > 0, "max-parts", &max_parts.to_string());
            let root = self.inner.execute_xml("GET", metadata).await?;
            out.extend(root.all("Part").map(parse_object_part));
            let truncated = root.text_of("IsTruncated").trim() == "true";
            if !truncated || max_parts > 0 {
                break;
            }
            marker = root.text_of("NextPartNumberMarker").trim().parse().unwrap_or(0);
            if marker == 0 {
                break;
            }
        }
        Ok(out)
    }

    /// CompleteMultipartUpload - Concatenate uploaded parts and commit to an object.
    pub async fn complete_multipart_upload<C: ?Sized>(&self, _ctx: &C, bucket: &str, object: &str, upload_id: &str, parts: Vec<CompletePart>, options: PutObjectOptions) -> Result<UploadInfo> {
        check_bucket(bucket)?;
        check_object(object)?;
        self.inner.complete_multipart_upload(UploadRef::new(bucket, object, upload_id), &parts, &options).await
    }

    /// AbortMultipartUpload - Abort an incomplete upload.
    pub async fn abort_multipart_upload<C: ?Sized>(&self, _ctx: &C, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
        check_bucket(bucket)?;
        check_object(object)?;
        self.inner.perform_abort_multipart_upload(bucket, object, upload_id).await
    }

    /// GetObject is a lower level API implemented to support reading
    /// partial objects and also downloading objects with special conditions
    /// matching etag, modtime etc.
    /// Returns (body, object info, response headers).
    pub async fn get_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: GetObjectOptions) -> Result<(Object, ObjectInfo, Header)> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let c = &*self.inner;
        let metadata = super::object::get_meta(bucket_name, object_name, &options);
        let response = c.execute("GET", metadata).await?;
        let h = header_map_of(response.headers());
        let info = to_object_info(bucket_name, object_name, response.headers())?;
        let obj = Object::from_response(bucket_name, object_name, body_stream(response), info.clone());
        Ok((obj, info, h))
    }

    /// StatObject is a lower level API implemented to support special conditions matching etag, modtime on a request.
    pub async fn stat_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: StatObjectOptions) -> Result<ObjectInfo> {
        self.inner.stat_object(bucket_name, object_name, &options).await
    }
}

/// A part number is positive and the upload id is not empty.
fn check_part_args(upload_id: &str, part_id: i32) -> Result<()> {
    if part_id <= 0 {
        return Err(err_invalid_argument("Part number cannot be negative or equal to zero."));
    }
    if upload_id == "" {
        return Err(err_invalid_argument("UploadID cannot be empty."));
    }
    Ok(())
}

impl CopyPartArgs<'_> {
    /// Both objects are valid names, the part number is positive and the upload id is given.
    fn validate(&self) -> Result<()> {
        check_bucket(self.src.bucket_name)?;
        check_object(self.src.object_name)?;
        check_bucket(self.dest.bucket_name)?;
        check_object(self.dest.object_name)?;
        check_part_args(self.upload_id, self.part_id)
    }

    /// The UploadPartCopy request: source and optional byte range as headers.
    fn request_meta(&self) -> Result<ReqMeta> {
        let (source, dest) = (self.src, self.dest);
        let meta = ReqMeta::new(dest.bucket_name, dest.object_name).q("partNumber", &self.part_id.to_string()).q("uploadId", self.upload_id);
        let meta = sorted_headers(meta, &self.metadata).h("x-amz-copy-source", &signer::encode_path(&format!("{}/{}", source.bucket_name, source.object_name)));
        if self.start_offset < 0 {
            return Err(err_invalid_argument("startOffset must be non-negative"));
        }
        let range = format!("bytes={}-{}", self.start_offset, self.start_offset + self.length - 1);
        Ok(meta.h_if(self.length >= 0, "x-amz-copy-source-range", &range))
    }
}

/// The metadata map as request headers, in key order.
fn sorted_headers(mut meta: ReqMeta, metadata: &HashMap<String, String>) -> ReqMeta {
    let mut keys: Vec<&String> = metadata.keys().collect();
    keys.sort();
    for k in keys {
        meta = meta.h(k, &metadata[k]);
    }
    meta
}

/// The error an S3 server reports inside a 200 response (`<Error>` document).
fn error_document(root: &xml::Node, bucket: &str, key: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { code: root.text_of("Code"), message: root.text_of("Message"), bucket_name: bucket.to_string(), key: key.to_string(), status_code: 200, ..Default::default() })
}

/// The PUT of a part: part number, upload id, encryption, custom headers and digests of the options.
fn part_request_meta(up: UploadRef<'_>, part_id: i32, options: &PutObjectPartOptions) -> ReqMeta {
    let mut metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name).q("partNumber", &part_id.to_string()).q("uploadId", up.upload_id).with_sse(&options.sse);
    for (k, vs) in options.custom_header.iter() {
        for v in vs {
            metadata.headers.push((k.clone(), v.clone()));
        }
    }
    metadata.md5 = options.md5_base64.clone();
    metadata.sha256 = options.sha256_hex.clone();
    metadata.unsigned = options.disable_content_sha256;
    metadata
}

/// The CopyObject request: user metadata, the replication headers, tags and encryption of the destination options.
fn copy_object_meta(dest: ObjectRef<'_>, metadata: &HashMap<String, String>, dst_opts: &PutObjectOptions) -> ReqMeta {
    let i = &dst_opts.internal;
    let meta = sorted_headers(ReqMeta::new(dest.bucket_name, dest.object_name), metadata)
        .h_if(i.replication_status.0 != "", "X-Amz-Replication-Status", &i.replication_status.0)
        .h_time("X-Minio-Source-Mtime", &i.source_m_time)
        .h_if(i.source_e_tag != "", "X-Minio-Source-Etag", &i.source_e_tag)
        .h_if(i.replication_request, "X-Minio-Source-Replication-Request", "true")
        .h_if(i.replication_validity_check, "X-Minio-Source-Replication-Check", "true")
        .h_time("X-Minio-Source-Replication-LegalHold-Timestamp", &i.legalhold_timestamp)
        .h_time("X-Minio-Source-Replication-Retention-Timestamp", &i.retention_timestamp)
        .h_time("X-Minio-Source-Replication-Tagging-Timestamp", &i.tagging_timestamp)
        .h_if(!dst_opts.user_tags.is_empty(), "X-Amz-Tagging", &encode_user_tags(&dst_opts.user_tags))
        .with_sse(&dst_opts.server_side_encryption);
    meta.q_if(i.source_version_id != "", "versionId", &i.source_version_id)
}

fn complete_part_of(p: ObjectPart) -> CompletePart {
    CompletePart { part_number: p.part_number, e_tag: p.e_tag, checksum_crc32: p.checksum_crc32, checksum_crc32_c: p.checksum_crc32_c, checksum_sha1: p.checksum_sha1, checksum_sha256: p.checksum_sha256, checksum_crc64_nvme: p.checksum_crc64_nvme }
}

/// The CompletePart of an UploadPartCopy result document.
fn complete_part_of_xml(root: &xml::Node, part_id: i32) -> CompletePart {
    CompletePart {
        part_number: part_id,
        e_tag: trim_etag(&root.text_of("ETag")),
        checksum_crc32: root.text_of("ChecksumCRC32"),
        checksum_crc32_c: root.text_of("ChecksumCRC32C"),
        checksum_sha1: root.text_of("ChecksumSHA1"),
        checksum_sha256: root.text_of("ChecksumSHA256"),
        checksum_crc64_nvme: root.text_of("ChecksumCRC64NVME"),
    }
}

/// A `Part` element of a ListParts result.
fn parse_object_part(p: &xml::Node) -> ObjectPart {
    ObjectPart {
        part_number: p.text_of("PartNumber").trim().parse().unwrap_or(0),
        last_modified: parse_iso_time(&p.text_of("LastModified")).unwrap_or_else(go_time0),
        e_tag: trim_etag(&p.text_of("ETag")),
        size: p.text_of("Size").trim().parse().unwrap_or(0),
        checksum_crc32: p.text_of("ChecksumCRC32"),
        checksum_crc32_c: p.text_of("ChecksumCRC32C"),
        checksum_sha1: p.text_of("ChecksumSHA1"),
        checksum_sha256: p.text_of("ChecksumSHA256"),
        checksum_crc64_nvme: p.text_of("ChecksumCRC64NVME"),
    }
}

fn part_from_response(part_id: i32, size: i64, headers: &reqwest::header::HeaderMap) -> ObjectPart {
    let hv = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    ObjectPart {
        part_number: part_id,
        e_tag: trim_etag(&hv("etag")),
        size: size,
        checksum_crc32: hv("x-amz-checksum-crc32"),
        checksum_crc32_c: hv("x-amz-checksum-crc32c"),
        checksum_sha1: hv("x-amz-checksum-sha1"),
        checksum_sha256: hv("x-amz-checksum-sha256"),
        checksum_crc64_nvme: hv("x-amz-checksum-crc64nvme"),
        ..Default::default()
    }
}

fn copy_source_headers(mut metadata: ReqMeta, src_bucket: &str, src_object: &str, s: &CopySrcOptions) -> ReqMeta {
    let mut source = signer::encode_path(&format!("{src_bucket}/{src_object}"));
    let version_id = if s.version_id != "" { s.version_id.clone() } else { String::new() };
    if version_id != "" {
        source.push_str(&format!("?versionId={version_id}"));
    }
    metadata = metadata.h("x-amz-copy-source", &source);
    if s.match_e_tag != "" {
        metadata = metadata.h("x-amz-copy-source-if-match", &s.match_e_tag);
    }
    if s.no_match_e_tag != "" {
        metadata = metadata.h("x-amz-copy-source-if-none-match", &s.no_match_e_tag);
    }
    if let Some(t) = &s.match_modified_since {
        metadata = metadata.h("x-amz-copy-source-if-modified-since", &format_http_time(t));
    }
    if let Some(t) = &s.match_unmodified_since {
        metadata = metadata.h("x-amz-copy-source-if-unmodified-since", &format_http_time(t));
    }
    if s.match_range {
        metadata = metadata.h("x-amz-copy-source-range", &format!("bytes={}-{}", s.start, s.end));
    }
    if let Some(sse) = &s.encryption {
        sse.marshal_to(|k, v| metadata.headers.push((k.to_string(), v.to_string())));
    }
    metadata
}

// ---------------------------------------------------------------------------------------------
// list parsing

fn url_unescape(text: &str) -> String {
    let replaced = text.replace('+', " ");
    percent_decode(&replaced)
}

fn parse_owner(n: &xml::Node) -> Owner {
    match n.child("Owner") {
        Some(o) => Owner { display_name: o.text_of("DisplayName"), id: o.text_of("ID") },
        None => Owner::default(),
    }
}

fn parse_list_entry(n: &xml::Node, decode: bool) -> ObjectInfo {
    let key = n.text_of("Key");
    let mut oi = ObjectInfo {
        key: if decode { url_unescape(&key) } else { key },
        e_tag: trim_etag(&n.text_of("ETag")),
        size: n.text_of("Size").trim().parse().unwrap_or(0),
        last_modified: parse_iso_time(&n.text_of("LastModified")).unwrap_or_else(go_time0),
        storage_class: n.text_of("StorageClass"),
        owner: parse_owner(n),
        version_id: n.text_of("VersionId"),
        is_latest: n.text_of("IsLatest").trim() == "true",
        ..Default::default()
    };
    if let Some(um) = n.child("UserMetadata") {
        for e in um.children.iter() {
            oi.user_metadata.insert(e.name.clone(), e.text.clone());
        }
    }
    let tags = n.text_of("UserTags");
    if tags != ""
        && let Ok(t) = super::pkg::tags::parse_object_tags(&tags) {
            oi.user_tags = t.to_map();
        }
    oi.checksum_crc32 = n.text_of("ChecksumCRC32");
    oi.checksum_crc32_c = n.text_of("ChecksumCRC32C");
    oi.checksum_sha1 = n.text_of("ChecksumSHA1");
    oi.checksum_sha256 = n.text_of("ChecksumSHA256");
    oi
}

/// Decodes a url-encoded listing value when the listing says it is encoded.
fn decode_if(decode: bool, text: String) -> String {
    if decode { url_unescape(&text) } else { text }
}

pub(super) fn parse_list_result(body: &[u8], bucket: &str, v2: bool) -> Result<ListBucketV2Result> {
    let root = xml::parse(body).map_err(|e| anyhow!(e))?;
    if root.name == "Error" {
        return Err(error_document(&root, bucket, ""));
    }
    let decode = root.text_of("EncodingType") == "url";
    let mut res = list_result_head(&root, decode);
    for c in root.all("Contents") {
        res.contents.push(parse_list_entry(c, decode));
    }
    for p in root.all("CommonPrefixes") {
        res.common_prefixes.push(CommonPrefix { prefix: decode_if(decode, p.text_of("Prefix")) });
    }
    if !v2 {
        res.next_continuation_token = v1_next_marker(&root, &res, decode);
    }
    Ok(res)
}

/// The page level fields of a listing result (entries are added by the caller).
fn list_result_head(root: &xml::Node, decode: bool) -> ListBucketV2Result {
    ListBucketV2Result {
        name: root.text_of("Name"),
        prefix: decode_if(decode, root.text_of("Prefix")),
        delimiter: decode_if(decode, root.text_of("Delimiter")),
        encoding_type: root.text_of("EncodingType"),
        is_truncated: root.text_of("IsTruncated").trim() == "true",
        max_keys: root.text_of("MaxKeys").trim().parse().unwrap_or(0),
        continuation_token: root.text_of("ContinuationToken"),
        next_continuation_token: root.text_of("NextContinuationToken"),
        start_after: decode_if(decode, root.text_of("StartAfter")),
        fetch_owner: root.text_of("FetchOwner"),
        ..Default::default()
    }
}

/// V1: NextMarker is only returned with a delimiter; otherwise it is the last key.
fn v1_next_marker(root: &xml::Node, res: &ListBucketV2Result, decode: bool) -> String {
    let next = decode_if(decode, root.text_of("NextMarker"));
    if next != "" || !res.is_truncated {
        return next;
    }
    let last_key = res.contents.last().map(|o| o.key.clone()).unwrap_or_default();
    let last_prefix = res.common_prefixes.last().map(|p| p.prefix.clone()).unwrap_or_default();
    std::cmp::max(last_key, last_prefix)
}

impl ClientInner {
    async fn execute_raw(&self, method: &str, metadata: ReqMeta) -> Result<reqwest::Response> {
        // Like execute() but hands back non-2xx responses (not retried) for the caller to inspect.
        let region = if metadata.location != "" { metadata.location.clone() } else { self.bucket_region(&metadata.bucket).await? };
        let creds = self.opts.creds.get_value()?;
        let payload_hash = if metadata.sha256 != "" { metadata.sha256.clone() } else { hex::encode(signer::sum256(&metadata.body)) };
        let (url, headers) = self.prepare(method, &metadata, &Signing::new(&region, &creds), &payload_hash);
        self.send(method, &url, &headers, metadata.body.clone()).await
    }

    /// Executes a request and parses the XML document of the answer.
    pub(super) async fn execute_xml(&self, method: &str, metadata: ReqMeta) -> Result<xml::Node> {
        let response = self.execute(method, metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        xml::parse(&body).map_err(|e| anyhow!(e))
    }

    pub(super) async fn bucket_region_probe(&self, bucket: &str) -> Result<String> {
        // Region lookup that bypasses the cache (used by the health check).
        self.bucket_loc.lock().remove(bucket);
        self.bucket_region(bucket).await
    }

    // ---- put ----------------------------------------------------------------------------------

    fn put_meta(&self, bucket: &str, object: &str, options: &PutObjectOptions) -> ReqMeta {
        let mut metadata = ReqMeta::new(bucket, object).header_map(&options.header());
        metadata.unsigned = options.disable_content_sha256;
        metadata
    }

    fn upload_info(&self, bucket: &str, object: &str, size: i64, headers: &reqwest::header::HeaderMap) -> UploadInfo {
        let hv = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let exp = hv("x-amz-expiration");
        let mut ui = UploadInfo {
            bucket: bucket.to_string(),
            key: object.to_string(),
            e_tag: trim_etag(&hv("etag")),
            size: size,
            version_id: hv("x-amz-version-id"),
            checksum_crc32: hv("x-amz-checksum-crc32"),
            checksum_crc32_c: hv("x-amz-checksum-crc32c"),
            checksum_sha1: hv("x-amz-checksum-sha1"),
            checksum_sha256: hv("x-amz-checksum-sha256"),
            checksum_crc64_nvme: hv("x-amz-checksum-crc64nvme"),
            checksum_mode: hv("x-amz-checksum-type"),
            ..Default::default()
        };
        if let Some(t) = parse_http_time(&hv("last-modified")) {
            ui.last_modified = t;
        }
        if exp != "" {
            let (t, rule) = amz_expiration(&exp);
            ui.expiration = t;
            ui.expiration_rule_id = rule;
        }
        ui
    }

    /// Single PUT of `size` bytes (`size < 0`: read to EOF into memory).
    pub(super) async fn put_object_single<R: tokio::io::AsyncRead + Unpin + Send>(&self, args: &PutArgs<'_>, reader: &mut R) -> Result<UploadInfo> {
        let (ObjectRef { bucket_name: bucket, object_name: object }, size, options) = (args.dest, args.size, args.opts);
        let mut metadata = self.put_meta(bucket, object, options);
        if options.internal.source_version_id != "" {
            metadata = metadata.q("versionId", &options.internal.source_version_id);
        }
        metadata.md5 = args.md5_base64.to_string();
        metadata.sha256 = args.sha256_hex.to_string();
        let need_buffer = size < 0 || options.send_content_md5 || options.checksum.is_set();
        if !need_buffer {
            let response = self.execute_stream(metadata, reader, size).await?;
            return Ok(self.upload_info(bucket, object, size, response.headers()));
        }
        let data = read_exact(reader, size, bucket, object).await?;
        let sz = data.len() as i64;
        if options.send_content_md5 && metadata.md5 == "" {
            metadata.md5 = super::pkg::s3utils::sum_md5_base64(&data);
        }
        if options.checksum.is_set() {
            metadata = metadata.h(options.checksum.key(), &checksum_base64(options.checksum, &data));
        }
        metadata.body = Bytes::from(data);
        let response = self.execute("PUT", metadata).await?;
        Ok(self.upload_info(bucket, object, sz, response.headers()))
    }

    // S3 client putObjectMultipartStreamNoLength: an upload of unknown size is always a multipart upload (even for an
    // empty or a one part object), in parts of optimalPartInfo(-1) = ceil(5TiB / 10000 / 16MiB) * 16MiB bytes.
    pub(super) async fn put_object_unknown_size<R: tokio::io::AsyncRead + Unpin + Send>(&self, dest: ObjectRef<'_>, reader: &mut R, options: &PutObjectOptions) -> Result<UploadInfo> {
        const UNKNOWN_SIZE_PART: usize = 33 * 16 * 1024 * 1024;
        let part_size = if options.part_size > 0 { options.part_size as usize } else { UNKNOWN_SIZE_PART };
        // the upload is initiated before the first byte is read (a failure shows at the first write, not at close)
        let upload_id = self.perform_new_multipart_upload(dest.bucket_name, dest.object_name, options).await?;
        let up = UploadRef { dest, upload_id: &upload_id };
        let res = self.upload_unknown_size(up, reader, part_size, options).await;
        self.abort_if_failed(up, res).await
    }

    /// Uploads the parts of a reader of unknown size and completes the upload.
    async fn upload_unknown_size<R: tokio::io::AsyncRead + Unpin + Send>(&self, up: UploadRef<'_>, reader: &mut R, part_size: usize, options: &PutObjectOptions) -> Result<UploadInfo> {
        let mut parts: Vec<CompletePart> = Vec::new();
        let mut total: i64 = 0;
        let (mut buffer, _eof) = read_up_to(reader, part_size).await?;
        let mut part_number = 1;
        loop {
            check_part_number(part_number)?;
            total += buffer.len() as i64;
            parts.push(self.put_part_buffered(up, part_number, Bytes::from(buffer), options).await?);
            part_number += 1;
            let (next, eof) = read_up_to(reader, part_size).await?;
            if next.is_empty() {
                break;
            }
            if eof {
                total += next.len() as i64;
                parts.push(self.put_part_buffered(up, part_number, Bytes::from(next), options).await?);
                break;
            }
            buffer = next;
        }
        let mut ui = self.complete_multipart_upload(up, &parts, options).await?;
        ui.size = total;
        Ok(ui)
    }

    /// Aborts the multipart upload when `res` is a failure; hands `res` back unchanged.
    async fn abort_if_failed<T>(&self, up: UploadRef<'_>, res: Result<T>) -> Result<T> {
        if res.is_err() {
            let _ = self.perform_abort_multipart_upload(up.dest.bucket_name, up.dest.object_name, up.upload_id).await;
        }
        res
    }

    pub(super) async fn put_object_multipart<R: tokio::io::AsyncRead + Unpin + Send>(&self, args: &PutArgs<'_>, reader: &mut R) -> Result<UploadInfo> {
        let (total_parts, part_size, last_part_size) = optimal_part_info(args.size, args.opts.part_size)?;
        let upload_id = self.perform_new_multipart_upload(args.dest.bucket_name, args.dest.object_name, args.opts).await?;
        let up = UploadRef { dest: args.dest, upload_id: &upload_id };
        let res = self.upload_known_size(up, reader, (total_parts, part_size, last_part_size), args).await;
        self.abort_if_failed(up, res).await
    }

    /// Uploads a reader of known size in `(total parts, part size, last part size)` parts and completes the upload.
    async fn upload_known_size<R: tokio::io::AsyncRead + Unpin + Send>(&self, up: UploadRef<'_>, reader: &mut R, split: (i32, i64, i64), args: &PutArgs<'_>) -> Result<UploadInfo> {
        let (total_parts, part_size, last_part_size) = split;
        let mut parts: Vec<CompletePart> = Vec::with_capacity(total_parts as usize);
        for n in 1..=total_parts {
            let len = if n == total_parts { last_part_size } else { part_size };
            parts.push(self.put_streamed_part(&PartSlice { up, part_number: n, len }, reader, args.opts).await?);
        }
        let mut ui = self.complete_multipart_upload(up, &parts, args.opts).await?;
        ui.size = args.size;
        Ok(ui)
    }

    /// Uploads one part of `part.len` bytes read from the reader (buffered when digests are needed, else streamed).
    async fn put_streamed_part<R: tokio::io::AsyncRead + Unpin + Send>(&self, part: &PartSlice<'_>, reader: &mut R, options: &PutObjectOptions) -> Result<CompletePart> {
        let (up, n) = (part.up, part.part_number);
        if options.checksum.is_set() || options.send_content_md5 {
            let data = read_exact(reader, part.len, up.dest.bucket_name, up.dest.object_name).await?;
            return self.put_part_buffered(up, n, Bytes::from(data), options).await;
        }
        let mut metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name).q("partNumber", &n.to_string()).q("uploadId", up.upload_id).with_sse(&options.server_side_encryption);
        metadata.unsigned = options.disable_content_sha256;
        let response = self.execute_stream(metadata, reader, part.len).await?;
        Ok(complete_part_of(part_from_response(n, part.len, response.headers())))
    }

    async fn put_part_buffered(&self, up: UploadRef<'_>, part_number: i32, data: Bytes, options: &PutObjectOptions) -> Result<CompletePart> {
        let mut metadata = ReqMeta::new(up.dest.bucket_name, up.dest.object_name).q("partNumber", &part_number.to_string()).q("uploadId", up.upload_id);
        metadata.unsigned = options.disable_content_sha256;
        metadata = metadata.with_sse(&options.server_side_encryption);
        if options.send_content_md5 {
            metadata.md5 = super::pkg::s3utils::sum_md5_base64(&data);
        }
        if options.checksum.is_set() {
            metadata = metadata.h(options.checksum.key(), &checksum_base64(options.checksum, &data));
        }
        metadata.body = data;
        let response = self.execute("PUT", metadata).await?;
        Ok(complete_part_of(part_from_response(part_number, 0, response.headers())))
    }

    pub(super) async fn perform_new_multipart_upload(&self, bucket: &str, object: &str, options: &PutObjectOptions) -> Result<String> {
        let mut metadata = self.put_meta(bucket, object, options).q("uploads", "");
        // S3 client initiateMultipartUpload: a replicated multipart upload keeps the version id of the source
        if options.internal.source_version_id != "" {
            if options.internal.source_version_id != "null" && uuid::Uuid::parse_str(&options.internal.source_version_id).is_err() {
                return Err(err_invalid_argument(&format!("invalid versionId {:?}", options.internal.source_version_id)));
            }
            metadata = metadata.q("versionId", &options.internal.source_version_id);
        }
        if options.checksum.is_set() {
            metadata = metadata.h("X-Amz-Checksum-Algorithm", options.checksum.string());
            if options.checksum.full_object_requested() {
                metadata = metadata.h("X-Amz-Checksum-Type", "FULL_OBJECT");
            }
        }
        let response = self.execute("POST", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let id = root.text_of("UploadId");
        if id == "" {
            return Err(anyhow::Error::new(ErrorResponse { status_code: 200, code: "InternalError".into(), message: "empty UploadId in InitiateMultipartUpload response".into(), bucket_name: bucket.to_string(), key: object.to_string(), ..Default::default() }));
        }
        Ok(id)
    }

    pub(super) async fn complete_multipart_upload(&self, up: UploadRef<'_>, parts: &[CompletePart], options: &PutObjectOptions) -> Result<UploadInfo> {
        let ObjectRef { bucket_name: bucket, object_name: object } = up.dest;
        let mut hdrs = options.header();
        // Content-Type of the complete request is the XML; object metadata travels in the same headers
        // as S3 client (customHeader: opts.Header()) except the ones that would collide.
        hdrs.remove("Content-Type");
        let body = complete_upload_body(parts).into_bytes();
        let mut metadata = ReqMeta::new(bucket, object).q("uploadId", up.upload_id).header_map(&hdrs).xml_body(body);
        drop_kms_key_for_amazon(&self.endpoint_url.host, &mut metadata.headers);
        let response = self.execute("POST", metadata).await?;
        let h = response.headers().clone();
        let rbody = response.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&rbody).map_err(|e| anyhow!(e))?;
        if root.name == "Error" {
            return Err(anyhow::Error::new(ErrorResponse { status_code: 200, code: root.text_of("Code"), message: root.text_of("Message"), bucket_name: bucket.to_string(), key: object.to_string(), request_id: root.text_of("RequestId"), host_id: root.text_of("HostId"), ..Default::default() }));
        }
        let mut ui = self.upload_info(bucket, object, 0, &h);
        ui.location = root.text_of("Location");
        ui.e_tag = trim_etag(&root.text_of("ETag"));
        ui.checksum_crc32 = root.text_of("ChecksumCRC32");
        ui.checksum_crc32_c = root.text_of("ChecksumCRC32C");
        ui.checksum_sha1 = root.text_of("ChecksumSHA1");
        ui.checksum_sha256 = root.text_of("ChecksumSHA256");
        ui.checksum_crc64_nvme = root.text_of("ChecksumCRC64NVME");
        Ok(ui)
    }

    pub(super) async fn perform_abort_multipart_upload(&self, bucket: &str, object: &str, upload_id: &str) -> Result<()> {
        if upload_id == "" {
            return Err(err_invalid_argument("UploadID cannot be empty."));
        }
        self.execute("DELETE", ReqMeta::new(bucket, object).q("uploadId", upload_id)).await?;
        Ok(())
    }

    // ---- delete multiple ---------------------------------------------------------------------

    async fn remove_multi_objects(&self, bucket: &str, batch: &[ObjectInfo], governance_bypass: bool) -> Vec<RemoveObjectError> {
        let metadata = ReqMeta::new(bucket, "")
            .q("delete", "")
            .xml_body(delete_batch_body(batch).into_bytes())
            .h_if(governance_bypass, "X-Amz-Bypass-Governance-Retention", "true");
        match self.execute_xml("POST", metadata).await {
            Ok(root) => delete_errors(&root, bucket),
            Err(e) => {
                let message = format!("{e}");
                batch.iter().map(|o| RemoveObjectError { object_name: o.key.clone(), version_id: o.version_id.clone(), err: Some(anyhow!("{message}")) }).collect()
            }
        }
    }

    // ---- list --------------------------------------------------------------------------------

    async fn list_task(&self, bucket: &str, options: ListObjectsOptions, sender: mpsc::Sender<ObjectInfo>) {
        let send_err = |e: anyhow::Error| ObjectInfo { err: Some(e), ..Default::default() };
        if let Err(e) = check_bucket(bucket).and_then(|_| super::pkg::s3utils::check_valid_object_name_prefix(&options.prefix).map_err(|e| err_invalid_object_name(&e.to_string()))) {
            let _ = sender.send(send_err(e)).await;
            return;
        }
        let mut cursor = ListCursor { token: String::new(), key_marker: options.start_after.clone(), version_marker: String::new(), first: true, more: false };
        loop {
            let items = match self.list_page(bucket, &options, &mut cursor).await {
                Ok(items) => items,
                Err(e) => {
                    let _ = sender.send(send_err(e)).await;
                    return;
                }
            };
            if !send_all(&sender, items).await || !cursor.more {
                return;
            }
        }
    }

    /// Fetches the next listing page and advances the cursor.
    async fn list_page(&self, bucket: &str, options: &ListObjectsOptions, cursor: &mut ListCursor) -> Result<Vec<ObjectInfo>> {
        let metadata = list_request(bucket, options, cursor);
        cursor.first = false;
        let response = self.execute("GET", metadata).await?;
        let body = response.bytes().await.map_err(anyhow::Error::new)?;
        if options.with_versions {
            cursor.take_versions_page(&body)
        } else {
            cursor.take_result_page(&body, bucket, options.use_v1)
        }
    }
}

/// Sends the entries to the listing channel; false when the receiver is gone.
async fn send_all(sender: &mpsc::Sender<ObjectInfo>, items: Vec<ObjectInfo>) -> bool {
    for it in items {
        if sender.send(it).await.is_err() {
            return false;
        }
    }
    true
}

/// Where a listing is: the markers of the next request and whether the last page said there is more.
struct ListCursor {
    /// continuation token (V2)
    token: String,
    /// key marker / marker (versions, V1) or start-after (first V2 page)
    key_marker: String,
    version_marker: String,
    first: bool,
    more: bool,
}

impl ListCursor {
    /// A page of the versions listing (`Version`, `DeleteMarker` and `CommonPrefixes` entries).
    fn take_versions_page(&mut self, body: &[u8]) -> Result<Vec<ObjectInfo>> {
        let root = xml::parse(body).map_err(|e| anyhow!(e))?;
        let decode = root.text_of("EncodingType") == "url";
        let items = root.children.iter().filter_map(|n| version_entry(n, decode)).collect();
        self.more = root.text_of("IsTruncated").trim() == "true";
        self.key_marker = decode_if(decode, root.text_of("NextKeyMarker"));
        self.version_marker = root.text_of("NextVersionIdMarker");
        if self.more && self.key_marker == "" && self.version_marker == "" {
            self.more = false;
        }
        Ok(items)
    }

    /// A page of the V1 / V2 listing: objects, then the common prefixes.
    fn take_result_page(&mut self, body: &[u8], bucket: &str, use_v1: bool) -> Result<Vec<ObjectInfo>> {
        let r = parse_list_result(body, bucket, !use_v1)?;
        let mut items = r.contents;
        items.extend(r.common_prefixes.into_iter().map(|p| ObjectInfo { key: p.prefix, ..Default::default() }));
        self.more = r.is_truncated;
        let marker = if use_v1 { &mut self.key_marker } else { &mut self.token };
        *marker = r.next_continuation_token;
        if marker.is_empty() {
            self.more = false;
        }
        Ok(items)
    }
}

/// An entry of a versions listing; other elements are not entries.
fn version_entry(n: &xml::Node, decode: bool) -> Option<ObjectInfo> {
    match n.name.as_str() {
        "Version" => Some(parse_list_entry(n, decode)),
        "DeleteMarker" => Some(ObjectInfo { is_delete_marker: true, ..parse_list_entry(n, decode) }),
        "CommonPrefixes" => Some(ObjectInfo { key: decode_if(decode, n.text_of("Prefix")), ..Default::default() }),
        _ => None,
    }
}

/// The GET of the next listing page: versions, V1 or V2 query, depending on the options.
fn list_request(bucket: &str, options: &ListObjectsOptions, cursor: &ListCursor) -> ReqMeta {
    let delimiter = if options.recursive { "" } else { "/" };
    let metadata = ReqMeta::new(bucket, "");
    let metadata = if options.with_versions {
        metadata.q("versions", "")
            .q("prefix", &options.prefix)
            .q("delimiter", delimiter)
            .q("encoding-type", "url")
            .q_if(cursor.key_marker != "", "key-marker", &cursor.key_marker)
            .q_if(cursor.version_marker != "", "version-id-marker", &cursor.version_marker)
    } else if options.use_v1 {
        metadata.q("prefix", &options.prefix).q("delimiter", delimiter).q("encoding-type", "url").q_if(cursor.key_marker != "", "marker", &cursor.key_marker)
    } else {
        metadata.q("list-type", "2")
            .q("prefix", &options.prefix)
            .q("delimiter", delimiter)
            .q("encoding-type", "url")
            .q("fetch-owner", "true")
            .q_if(cursor.token != "", "continuation-token", &cursor.token)
            .q_if(cursor.first && cursor.key_marker != "", "start-after", &cursor.key_marker)
    };
    metadata.q_if(options.max_keys > 0, "max-keys", &options.max_keys.to_string())
}

/// The Delete document of a multi-object delete (quiet mode).
fn delete_batch_body(batch: &[ObjectInfo]) -> String {
    let mut body = format!("{XML_HEADER}<Delete><Quiet>true</Quiet>");
    for o in batch {
        body.push_str("<Object>");
        body.push_str(&el("Key", &o.key));
        if o.version_id != "" {
            body.push_str(&el("VersionId", &o.version_id));
        }
        body.push_str("</Object>");
    }
    body.push_str("</Delete>");
    body
}

/// The per-object failures reported in the answer of a multi-object delete.
fn delete_errors(root: &xml::Node, bucket: &str) -> Vec<RemoveObjectError> {
    root.all("Error")
        .map(|e| RemoveObjectError {
            object_name: e.text_of("Key"),
            version_id: e.text_of("VersionId"),
            err: Some(anyhow::Error::new(ErrorResponse { status_code: 200, code: e.text_of("Code"), message: e.text_of("Message"), bucket_name: bucket.to_string(), key: e.text_of("Key"), ..Default::default() })),
        })
        .collect()
}

/// The CompleteMultipartUpload document: the parts in part number order with their checksums.
fn complete_upload_body(parts: &[CompletePart]) -> String {
    let mut sorted: Vec<&CompletePart> = parts.iter().collect();
    sorted.sort_by_key(|p| p.part_number);
    let mut body = format!("{XML_HEADER}<CompleteMultipartUpload xmlns=\"{S3_NAMESPACE}\">");
    for p in sorted {
        body.push_str(&complete_part_xml(p));
    }
    body.push_str("</CompleteMultipartUpload>");
    body
}

fn complete_part_xml(p: &CompletePart) -> String {
    let mut x = format!("<Part>{}{}", el("PartNumber", &p.part_number.to_string()), el("ETag", &p.e_tag));
    for (name, v) in [("ChecksumCRC32", &p.checksum_crc32), ("ChecksumCRC32C", &p.checksum_crc32_c), ("ChecksumSHA1", &p.checksum_sha1), ("ChecksumSHA256", &p.checksum_sha256), ("ChecksumCRC64NVME", &p.checksum_crc64_nvme)] {
        if v != "" {
            x.push_str(&el(name, v));
        }
    }
    x.push_str("</Part>");
    x
}

fn amz_expiration(text: &str) -> (Timestamp, String) {
    let mut date = go_time0();
    let mut rule = String::new();
    if let Some(i) = text.find("expiry-date=\"") {
        let rest = &text[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"')
            && let Some(t) = parse_http_time(&rest[..j]) {
                date = t;
            }
    }
    if let Some(i) = text.find("rule-id=\"") {
        let rest = &text[i + "rule-id=\"".len()..];
        if let Some(j) = rest.find('"') {
            rule = rest[..j].to_string();
        }
    }
    (date, rule)
}

/// Amazon S3 rejects the KMS key id header on CompleteMultipartUpload (it is only valid on initiate).
pub(crate) fn drop_kms_key_for_amazon(host: &str, headers: &mut Vec<(String, String)>) {
    if super::pkg::s3utils::is_amazon_endpoint(host) {
        headers.retain(|(k, _)| !k.eq_ignore_ascii_case(super::pkg::encrypt::SSE_KMS_KEY_ID));
    }
}

/// A multipart upload has at most `maxPartsCount` parts.
pub(crate) fn check_part_number(part_number: i32) -> Result<()> {
    if part_number > MAX_PARTS_COUNT as i32 {
        return Err(err_invalid_argument("Too many parts for the multipart upload"));
    }
    Ok(())
}

/// optimalPartInfo: (total parts, part size, last part size) for a known object size.
pub(crate) fn optimal_part_info(object_size: i64, configured_part_size: u64) -> Result<(i32, i64, i64)> {
    if object_size > MAX_MULTIPART_PUT_OBJECT_SIZE {
        return Err(anyhow::Error::new(ErrorResponse {
            status_code: 400,
            code: "EntityTooLarge".into(),
            message: format!("Your proposed upload size {object_size} exceeds the maximum allowed object size {MAX_MULTIPART_PUT_OBJECT_SIZE} for single PUT operation."),
            ..Default::default()
        }));
    }
    let part_size: i64;
    if configured_part_size > 0 {
        let ps = configured_part_size as i64;
        if ps > object_size {
            // single part
            return Ok((1, object_size, object_size));
        }
        if object_size > ps * MAX_PARTS_COUNT {
            return Err(err_invalid_argument(&format!("Part size {ps} is too small for object size {object_size} (max {MAX_PARTS_COUNT} parts)")));
        }
        part_size = ps;
    } else {
        let p = (object_size as f64 / MAX_PARTS_COUNT as f64).ceil();
        part_size = ((p / MIN_PART_SIZE as f64).ceil() * MIN_PART_SIZE as f64) as i64;
    }
    let part_size = std::cmp::max(part_size, ABS_MIN_PART_SIZE);
    let total = ((object_size as f64) / (part_size as f64)).ceil() as i64;
    let last = object_size - (total - 1) * part_size;
    Ok((total as i32, part_size, last))
}

/// Reads to EOF.
pub(super) async fn read_to_end<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, out: &mut Vec<u8>) -> Result<()> {
    let mut chunk = vec![0u8; 256 * 1024];
    loop {
        let n = read_some(&mut *reader, &mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

/// Reads exactly `size` bytes (or to EOF when `size < 0`).
async fn read_exact<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, size: i64, bucket: &str, object: &str) -> Result<Vec<u8>> {
    if size < 0 {
        let mut buffer = Vec::new();
        read_to_end(reader, &mut buffer).await?;
        return Ok(buffer);
    }
    let (buffer, _eof) = read_up_to(reader, size as usize).await?;
    if (buffer.len() as i64) != size {
        return Err(anyhow::Error::new(err_unexpected_eof(buffer.len() as i64, size, bucket, object)));
    }
    Ok(buffer)
}

/// Reads up to `max` bytes; the flag tells whether EOF was reached.
async fn read_up_to<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, max: usize) -> Result<(Vec<u8>, bool)> {
    let mut buffer = Vec::new();
    let mut chunk = vec![0u8; std::cmp::min(max, 1 << 20).max(1)];
    while buffer.len() < max {
        let want = std::cmp::min(chunk.len(), max - buffer.len());
        let n = read_some(&mut *reader, &mut chunk[..want]).await?;
        if n == 0 {
            return Ok((buffer, true));
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
    Ok((buffer, false))
}

pub(crate) fn checksum_base64(t: ChecksumType, data: &[u8]) -> String {
    use base64::Engine as _;
    use sha2::Digest;
    let raw: Vec<u8> = match t.base().0 {
        CHECKSUM_CRC32_FLAG => crc32fast::hash(data).to_be_bytes().to_vec(),
        CHECKSUM_CRC32C_FLAG => crc32c::crc32c(data).to_be_bytes().to_vec(),
        CHECKSUM_SHA1_FLAG => sha1::Sha1::digest(data).to_vec(),
        CHECKSUM_SHA256_FLAG => sha2::Sha256::digest(data).to_vec(),
        CHECKSUM_CRC64NVME_FLAG => {
            let mut d = crc64fast_nvme::Digest::new();
            d.write(data);
            d.sum64().to_be_bytes().to_vec()
        }
        _ => Vec::new(),
    };
    base64::engine::general_purpose::STANDARD.encode(raw)
}
