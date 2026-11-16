//! S3 client v7 Client.
//!
//! Signatures follow the Go API with `context.Context` kept as a leading, *generic* argument
//! (`ctx: &C`, any type, ignored) because call sites pass `&Context`, `&CancellationToken`,
//! `&context::Background()`, `&r.Context()`, ... interchangeably.
//!
//! The network layer is real: hand written Signature V4/V2 (`signer.rs`), request building,
//! retry and error decoding (`request.rs`), XML (de)serialisation (`xml.rs`) on top of reqwest.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;

use super::object::*;
use super::pkg::credentials::Credentials;
use super::pkg::tags::Tags;
use super::request::*;
use super::signer;
use super::transport::IntoClientTransport;
use super::types::*;
use super::xml::{self, el, escape, XML_HEADER};

const s3Namespace: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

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
        f.debug_struct("Client").field("endpoint", &self.inner.endpointURL.String()).finish()
    }
}

/// New - instantiate s3.lite client Client, adds automatic verification of signature.
pub fn New<O: IntoOptions>(endpoint: &str, opts: O) -> Result<Client> {
    let opts = opts.into_options();
    if endpoint.trim() == "" {
        return Err(anyhow::Error::new(ErrorResponse {
            StatusCode: 400,
            Code: "InvalidEndpoint".to_string(),
            Message: "Endpoint url cannot be empty".to_string(),
            ..Default::default()
        }));
    }
    // endpoint may carry a scheme; otherwise derive from opts.Secure.
    let (scheme, host) = match endpoint.split_once("://") {
        Some((s, h)) => (s.to_string(), h.trim_end_matches('/').to_string()),
        None => (if opts.Secure { "https".to_string() } else { "http".to_string() }, endpoint.trim_end_matches('/').to_string()),
    };
    if host.contains('/') {
        // endpoint with a path prefix is kept in Path
    }
    let (host, path) = match host.split_once('/') {
        Some((h, p)) => (h.to_string(), format!("/{}", p)),
        None => (host, String::new()),
    };
    let endpointURL = URL { Scheme: scheme, Host: host, Path: path, RawQuery: String::new() };
    Ok(Client { inner: Arc::new(ClientInner::new(endpointURL, opts)?) })
}

/// DefaultTransport - this default transport is similar to http.DefaultTransport
/// but with additional param DisableCompression is set to true to avoid
/// decompressing content with 'gzip' encoding.
pub fn DefaultTransport(secure: bool) -> Result<Arc<dyn std::any::Any + Send + Sync>> {
    Ok(Arc::new(newHTTPClient(secure, &TlsOptions::default())?))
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

impl Client {
    /// SetAppInfo - add application details to user agent.
    pub fn SetAppInfo(&self, appName: &str, appVersion: &str) {
        // if app name and version are not set, we do not set a new user agent.
        if appName != "" && appVersion != "" {
            *self.inner.appName.lock() = appName.to_string();
            *self.inner.appVersion.lock() = appVersion.to_string();
        }
    }

    /// SetCustomTransport - set new custom transport (a `RoundTripper`). Without one (`()` or `None`) the client goes
    /// back to its own HTTP stack, rebuilt with the TLS options of the client (`Options::TLS`).
    pub fn SetCustomTransport<T: IntoClientTransport>(&self, customHTTPTransport: T) {
        *self.inner.custom.lock() = customHTTPTransport.into_client_transport();
        if let Ok(c) = newHTTPClient(self.inner.secure(), &self.inner.opts.TLS) {
            *self.inner.http.lock() = c;
        }
    }

    /// EndpointURL returns the URL of the S3 endpoint.
    pub fn EndpointURL(&self) -> URL {
        self.inner.endpointURL.clone()
    }

    /// PresignHeader - generates a presigned URL for the given method, additionally signing extraHeaders.
    pub fn PresignHeader<C: ?Sized, V: ReqParams>(&self, ctx: &C, method: &str, bucketName: &str, objectName: &str, expires: Duration, reqParams: &V, extraHeaders: &Header) -> Result<URL> {
        self.presignPairs(method, bucketName, objectName, expires, reqParams.to_pairs(), extraHeaders)
    }

    fn presignPairs(&self, method: &str, bucketName: &str, objectName: &str, expires: Duration, reqParams: Vec<(String, String)>, extraHeaders: &Header) -> Result<URL> {
        let secs = expires.as_secs() as i64;
        if secs < 1 {
            return Err(errInvalidArgument("Expires cannot be lesser than 1 second."));
        }
        if secs > 604800 {
            return Err(errInvalidArgument("Expires cannot be greater than 7 days."));
        }
        checkBucket(bucketName)?;
        if objectName != "" {
            checkObject(objectName)?;
        }
        let mut meta = ReqMeta::new(bucketName, objectName);
        meta.query = reqParams;
        for (k, vs) in extraHeaders.iter() {
            for v in vs {
                meta.headers.push((k.clone(), v.clone()));
            }
        }
        let creds = self.inner.opts.Creds.Get()?;
        let region = self.inner.bucketRegionCached(bucketName);
        Ok(self.inner.presign(method, &meta, &region, &creds, secs))
    }

    /// Presign - generates a presigned URL for the given method.
    pub fn Presign<C: ?Sized, V: ReqParams>(&self, ctx: &C, method: &str, bucketName: &str, objectName: &str, expires: Duration, reqParams: &V) -> Result<URL> {
        self.presignPairs(method, bucketName, objectName, expires, reqParams.to_pairs(), &Header::default())
    }

    /// PresignedGetObject - Returns a presigned URL to access an object data without credentials.
    pub fn PresignedGetObject<C: ?Sized, V: ReqParams>(&self, ctx: &C, bucketName: &str, objectName: &str, expires: Duration, reqParams: &V) -> Result<URL> {
        self.Presign(ctx, "GET", bucketName, objectName, expires, reqParams)
    }

    /// PresignedHeadObject - Returns a presigned URL to access object metadata without credentials.
    pub fn PresignedHeadObject<C: ?Sized, V: ReqParams>(&self, ctx: &C, bucketName: &str, objectName: &str, expires: Duration, reqParams: &V) -> Result<URL> {
        self.Presign(ctx, "HEAD", bucketName, objectName, expires, reqParams)
    }

    /// PresignedPutObject - Returns a presigned URL to upload an object without credentials.
    pub fn PresignedPutObject<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, expires: Duration) -> Result<URL> {
        self.presignPairs("PUT", bucketName, objectName, expires, Vec::new(), &Header::default())
    }

    /// IsOnline returns true if the client has not been marked offline.
    pub fn IsOnline(&self) -> bool {
        !self.IsOffline()
    }

    /// IsOffline returns true if the client has been marked offline.
    pub fn IsOffline(&self) -> bool {
        self.inner.isOffline()
    }

    /// HealthCheck starts a background health check; returns a stop function.
    /// While the endpoint is marked offline (a network error was observed) the check probes it
    /// periodically and flips the client back online once a valid response is received.
    pub fn HealthCheck(&self, hcDuration: Duration) -> Result<Box<dyn Fn() + Send + Sync>> {
        if hcDuration < Duration::from_secs(1) {
            return Err(anyhow!("health check duration should be at least 1 second"));
        }
        // already running
        if self.inner.hcStop.lock().is_some() {
            return Ok(Box::new(|| {}));
        }
        let stop = Arc::new(AtomicBool::new(false));
        *self.inner.hcStop.lock() = Some(stop.clone());
        self.inner.healthStatus.store(healthOnline, Ordering::SeqCst);
        let probe = format!("probe-bucket-sign-{}", uuid::Uuid::new_v4().simple());
        let inner = self.inner.clone();
        let stop2 = stop.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(hcDuration).await;
                if stop2.load(Ordering::SeqCst) {
                    return;
                }
                if inner.isOffline() {
                    let r = tokio::time::timeout(Duration::from_secs(3), inner.bucketRegionProbe(&probe)).await;
                    let ok = match r {
                        Ok(Ok(_)) => true,
                        Ok(Err(e)) => !IsNetworkOrHostDown(&e, false),
                        Err(_) => false,
                    };
                    if ok {
                        let _ = inner.healthStatus.compare_exchange(healthOffline, healthOnline, Ordering::SeqCst, Ordering::SeqCst);
                    }
                }
            }
        });
        let inner = self.inner.clone();
        Ok(Box::new(move || {
            stop.store(true, Ordering::SeqCst);
            *inner.hcStop.lock() = None;
            inner.healthStatus.store(healthUnknown, Ordering::SeqCst);
        }))
    }

    // ---- buckets -------------------------------------------------------------------------------

    /// MakeBucket creates a new bucket with bucketName with a context to control cancellations and timeouts.
    pub async fn MakeBucket<C: ?Sized>(&self, ctx: &C, bucketName: &str, opts: MakeBucketOptions) -> Result<()> {
        // S3 client makeBucket: s3utils.CheckValidBucketNameStrict (a plain error, not an ErrorResponse)
        super::pkg::s3utils::CheckValidBucketNameStrict(bucketName)?;
        let c = &*self.inner;
        let location = if opts.Region != "" {
            opts.Region.clone()
        } else if c.opts.Region != "" {
            c.opts.Region.clone()
        } else {
            c.bucketRegionCached("")
        };
        let mut meta = ReqMeta::new(bucketName, "");
        meta.location = location.clone();
        if opts.ObjectLocking {
            meta = meta.h("X-Amz-Bucket-Object-Lock-Enabled", "true");
        }
        if opts.ForceCreate {
            meta = meta.h("X-Minio-Force-Create", "true");
        }
        if location != defaultRegion {
            let body = format!("{}<CreateBucketConfiguration xmlns=\"{}\"><LocationConstraint>{}</LocationConstraint></CreateBucketConfiguration>", XML_HEADER, s3Namespace, escape(&location));
            meta = meta.xmlBody(body.into_bytes());
        }
        c.execute("PUT", meta).await?;
        c.bucketLoc.lock().insert(bucketName.to_string(), location);
        Ok(())
    }

    /// BucketExists verifies if bucket exists and you have permission to access it.
    pub async fn BucketExists<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<bool> {
        checkBucket(bucketName)?;
        match self.inner.execute("HEAD", ReqMeta::new(bucketName, "")).await {
            Ok(_) => Ok(true),
            Err(e) => {
                if ToErrorResponse(&e).Code == "NoSuchBucket" {
                    return Ok(false);
                }
                Err(e)
            }
        }
    }

    /// RemoveBucket removes a bucket, bucket should be empty to be successfully removed.
    pub async fn RemoveBucket<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<()> {
        checkBucket(bucketName)?;
        self.inner.execute("DELETE", ReqMeta::new(bucketName, "")).await?;
        self.inner.bucketLoc.lock().remove(bucketName);
        Ok(())
    }

    /// ListBuckets list all buckets owned by this authenticated user.
    pub async fn ListBuckets<C: ?Sized>(&self, ctx: &C) -> Result<Vec<BucketInfo>> {
        let resp = self.inner.execute("GET", ReqMeta::new("", "")).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let mut out = Vec::new();
        if let Some(buckets) = root.child("Buckets") {
            for b in buckets.all("Bucket") {
                out.push(BucketInfo { Name: b.text_of("Name"), CreationDate: parseISOTime(&b.text_of("CreationDate")).unwrap_or_else(goTime0) });
            }
        }
        Ok(out)
    }

    /// GetBucketVersioning gets the versioning configuration set on a bucket.
    pub async fn GetBucketVersioning<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<BucketVersioningConfiguration> {
        checkBucket(bucketName)?;
        let resp = self.inner.execute("GET", ReqMeta::new(bucketName, "").q("versioning", "")).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let mut cfg = BucketVersioningConfiguration::default();
        if body.is_empty() {
            return Ok(cfg);
        }
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        cfg.Status = root.text_of("Status");
        cfg.MFADelete = root.text_of("MfaDelete");
        if let Some(ex) = root.child("ExcludedPrefixes") {
            for p in ex.all("Prefix") {
                cfg.ExcludedPrefixes.push(p.text.clone());
            }
        }
        cfg.ExcludeFolders = root.text_of("ExcludeFolders") == "true";
        Ok(cfg)
    }

    async fn setVersioning<C: ?Sized>(&self, ctx: &C, bucketName: &str, status: &str) -> Result<()> {
        checkBucket(bucketName)?;
        let body = format!("{}<VersioningConfiguration xmlns=\"{}\"><Status>{}</Status></VersioningConfiguration>", XML_HEADER, s3Namespace, status);
        self.inner.execute("PUT", ReqMeta::new(bucketName, "").q("versioning", "").xmlBody(body.into_bytes())).await?;
        Ok(())
    }

    /// EnableVersioning - enable object versioning in given bucket.
    pub async fn EnableVersioning<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<()> {
        self.setVersioning(ctx, bucketName, "Enabled").await
    }

    /// SuspendVersioning - suspend object versioning in given bucket.
    pub async fn SuspendVersioning<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<()> {
        self.setVersioning(ctx, bucketName, "Suspended").await
    }

    /// GetObjectLockConfig gets object lock configuration of given bucket.
    /// Returns (objectLock, mode, validity, unit).
    pub async fn GetObjectLockConfig<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<(String, Option<RetentionMode>, Option<u32>, Option<String>)> {
        checkBucket(bucketName)?;
        let resp = self.inner.execute("GET", ReqMeta::new(bucketName, "").q("object-lock", "")).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let objectLock = root.text_of("ObjectLockEnabled");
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
        Ok((objectLock, mode, validity, unit))
    }

    /// SetObjectLockConfig sets object lock configuration in given bucket (mode, validity and unit
    /// are optional; unit is "DAYS" or "YEARS").
    pub async fn SetObjectLockConfig<C: ?Sized>(&self, ctx: &C, bucketName: &str, mode: Option<RetentionMode>, validity: Option<u32>, unit: Option<&str>) -> Result<()> {
        checkBucket(bucketName)?;
        let mut body = format!("{}<ObjectLockConfiguration xmlns=\"{}\"><ObjectLockEnabled>Enabled</ObjectLockEnabled>", XML_HEADER, s3Namespace);
        if let (Some(m), Some(v), Some(u)) = (&mode, validity, unit) {
            let tag = if u.eq_ignore_ascii_case("YEARS") { "Years" } else { "Days" };
            body.push_str(&format!("<Rule><DefaultRetention><Mode>{}</Mode><{tag}>{}</{tag}></DefaultRetention></Rule>", escape(&m.0), v, tag = tag));
        }
        body.push_str("</ObjectLockConfiguration>");
        self.inner.execute("PUT", ReqMeta::new(bucketName, "").q("object-lock", "").xmlBody(body.into_bytes())).await?;
        Ok(())
    }

    // ---- generic bucket sub-resource configuration (lifecycle, replication, policy, ...) ---------

    /// GetBucketConfig fetches the raw document of a bucket sub-resource (`lifecycle`, `replication`,
    /// `tagging`, `policy`, `notification`, `encryption`, `cors`, ...).
    pub async fn GetBucketConfig<C: ?Sized>(&self, ctx: &C, bucketName: &str, subresource: &str) -> Result<Vec<u8>> {
        checkBucket(bucketName)?;
        let resp = self.inner.execute("GET", ReqMeta::new(bucketName, "").q(subresource, "")).await?;
        Ok(resp.bytes().await.map_err(anyhow::Error::new)?.to_vec())
    }

    /// SetBucketConfig uploads the raw document of a bucket sub-resource.
    pub async fn SetBucketConfig<C: ?Sized>(&self, ctx: &C, bucketName: &str, subresource: &str, document: Vec<u8>) -> Result<()> {
        checkBucket(bucketName)?;
        self.inner.execute("PUT", ReqMeta::new(bucketName, "").q(subresource, "").xmlBody(document)).await?;
        Ok(())
    }

    /// RemoveBucketConfig deletes a bucket sub-resource.
    pub async fn RemoveBucketConfig<C: ?Sized>(&self, ctx: &C, bucketName: &str, subresource: &str) -> Result<()> {
        checkBucket(bucketName)?;
        self.inner.execute("DELETE", ReqMeta::new(bucketName, "").q(subresource, "")).await?;
        Ok(())
    }

    /// GetBucketLifecycle returns the lifecycle configuration XML.
    pub async fn GetBucketLifecycle<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.GetBucketConfig(ctx, bucketName, "lifecycle").await?).to_string())
    }

    /// SetBucketLifecycle sets the lifecycle configuration XML.
    pub async fn SetBucketLifecycle<C: ?Sized>(&self, ctx: &C, bucketName: &str, configXML: &str) -> Result<()> {
        self.SetBucketConfig(ctx, bucketName, "lifecycle", configXML.as_bytes().to_vec()).await
    }

    /// GetBucketReplication returns the replication configuration XML.
    pub async fn GetBucketReplication<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.GetBucketConfig(ctx, bucketName, "replication").await?).to_string())
    }

    /// SetBucketReplication sets the replication configuration XML.
    pub async fn SetBucketReplication<C: ?Sized>(&self, ctx: &C, bucketName: &str, configXML: &str) -> Result<()> {
        self.SetBucketConfig(ctx, bucketName, "replication", configXML.as_bytes().to_vec()).await
    }

    /// GetBucketPolicy returns the bucket policy JSON.
    pub async fn GetBucketPolicy<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.GetBucketConfig(ctx, bucketName, "policy").await?).to_string())
    }

    /// SetBucketPolicy sets the bucket policy JSON (empty policy removes it).
    pub async fn SetBucketPolicy<C: ?Sized>(&self, ctx: &C, bucketName: &str, policy: &str) -> Result<()> {
        checkBucket(bucketName)?;
        if policy == "" {
            return self.RemoveBucketConfig(ctx, bucketName, "policy").await;
        }
        self.inner.execute("PUT", ReqMeta::new(bucketName, "").q("policy", "").xmlBody(policy.as_bytes().to_vec())).await?;
        Ok(())
    }

    /// GetBucketTagging fetches the bucket tags.
    pub async fn GetBucketTagging<C: ?Sized>(&self, ctx: &C, bucketName: &str) -> Result<Tags> {
        let body = self.GetBucketConfig(ctx, bucketName, "tagging").await?;
        super::pkg::tags::ParseBucketXML(&body[..])
    }

    /// SetBucketTagging sets the bucket tags.
    pub async fn SetBucketTagging<C: ?Sized>(&self, ctx: &C, bucketName: &str, tags: &Tags) -> Result<()> {
        let body = tags.MarshalXML()?;
        self.SetBucketConfig(ctx, bucketName, "tagging", body).await
    }

    // ---- objects -------------------------------------------------------------------------------

    /// StatObject verifies if object exists, you have permission to access it
    /// and returns information about the object.
    pub async fn StatObject<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: StatObjectOptions) -> Result<ObjectInfo> {
        self.inner.statObject(bucketName, objectName, &opts).await
    }

    /// StatObjectPartial is StatObject returning, together with the error, the partial object
    /// information carried by the failed response (version id, delete marker, replication ready).
    pub async fn StatObjectPartial<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: StatObjectOptions) -> (ObjectInfo, Option<anyhow::Error>) {
        let c = &*self.inner;
        if let Err(e) = checkBucket(bucketName).and_then(|_| checkObject(objectName)) {
            return (ObjectInfo::default(), Some(e));
        }
        let meta = super::object::getMeta(bucketName, objectName, &opts);
        match c.executeRaw("HEAD", meta).await {
            Err(e) => (ObjectInfo::default(), Some(e)),
            Ok(resp) => {
                let status = resp.status().as_u16();
                let h = resp.headers().clone();
                let hv = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                let deleteMarker = hv("x-amz-delete-marker") == "true";
                if status != 200 && status != 206 {
                    let partial = ObjectInfo { VersionID: hv("x-amz-version-id"), IsDeleteMarker: deleteMarker, ReplicationReady: hv("x-minio-replication-ready") == "true", ..Default::default() };
                    let body = resp.bytes().await.unwrap_or_default();
                    if status == 405 && opts.VersionID != "" && deleteMarker {
                        let er = ErrorResponse { StatusCode: 405, Code: "MethodNotAllowed".into(), Message: "The specified method is not allowed against this resource.".into(), BucketName: bucketName.to_string(), Key: objectName.to_string(), ..Default::default() };
                        return (partial, Some(anyhow::Error::new(er)));
                    }
                    return (partial, Some(anyhow::Error::new(c.respToError(status, &h, &body, bucketName, objectName))));
                }
                match toObjectInfo(bucketName, objectName, &h) {
                    Ok(i) => (i, None),
                    Err(e) => (ObjectInfo::default(), Some(e)),
                }
            }
        }
    }

    /// GetObject wrapper function that accepts a request context. The returned object is lazy:
    /// the first Read / Stat issues the request.
    pub async fn GetObject<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: GetObjectOptions) -> Result<Object> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        Ok(Object::lazy(self.inner.clone(), bucketName, objectName, opts))
    }

    /// PutObject creates an object in a bucket.
    ///
    /// Sizes below the part size (16MiB by default) are uploaded with one PUT, larger ones with a
    /// multipart upload; `objectSize == -1` streams the reader in `PartSize` (default 64MiB) buffers.
    pub async fn PutObject<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, ctx: &C, bucketName: &str, objectName: &str, mut reader: R, objectSize: i64, opts: PutObjectOptions) -> Result<UploadInfo> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let c = &*self.inner;
        if objectSize < 0 && opts.DisableMultipart {
            return Err(errInvalidArgument("Object size -1 is not supported with DisableMultipart"));
        }
        let partSize = if opts.PartSize > 0 { opts.PartSize as i64 } else { minPartSize };
        if objectSize >= 0 && (objectSize < partSize || opts.DisableMultipart) {
            return c.putObjectSingle(bucketName, objectName, &mut reader, objectSize, &opts, "", "").await;
        }
        if objectSize < 0 {
            return c.putObjectUnknownSize(bucketName, objectName, &mut reader, &opts).await;
        }
        c.putObjectMultipart(bucketName, objectName, &mut reader, objectSize, &opts).await
    }

    /// RemoveObject removes an object from a bucket.
    pub async fn RemoveObject<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: RemoveObjectOptions) -> Result<()> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut meta = ReqMeta::new(bucketName, objectName);
        if opts.VersionID != "" {
            meta = meta.q("versionId", &opts.VersionID);
        }
        if opts.GovernanceBypass {
            meta = meta.h("X-Amz-Bypass-Governance-Retention", "true");
        }
        if opts.ForceDelete {
            meta = meta.h("X-Minio-Force-Delete", "true");
        }
        let i = &opts.Internal;
        if i.ReplicationDeleteMarker {
            meta = meta.h("X-Minio-Source-DeleteMarker", "true");
        }
        if !i.ReplicationMTime.is_zero() {
            meta = meta.h("X-Minio-Source-Mtime", &formatRFC3339Nano(&i.ReplicationMTime));
        }
        if i.ReplicationStatus.0 != "" {
            meta = meta.h("X-Amz-Replication-Status", &i.ReplicationStatus.0);
        }
        if i.ReplicationRequest {
            meta = meta.h("X-Minio-Source-Replication-Request", "true");
        }
        if i.ReplicationValidityCheck {
            meta = meta.h("X-Minio-Source-Replication-Check", "true");
        }
        self.inner.execute("DELETE", meta).await?;
        Ok(())
    }

    /// RemoveObjects removes multiple objects from a bucket while it is possible to specify objects
    /// versions which are received from objectsCh. Remove failures are sent back via error channel.
    pub fn RemoveObjects<C: ?Sized>(&self, ctx: &C, bucketName: &str, mut objectsCh: mpsc::Receiver<ObjectInfo>, opts: RemoveObjectsOptions) -> mpsc::Receiver<RemoveObjectError> {
        let (tx, rx) = mpsc::channel::<RemoveObjectError>(1);
        let inner = self.inner.clone();
        let bucket = bucketName.to_string();
        tokio::spawn(async move {
            if let Err(e) = checkBucket(&bucket) {
                let _ = tx.send(RemoveObjectError { Err: Some(e), ..Default::default() }).await;
                return;
            }
            let mut done = false;
            while !done {
                let mut batch: Vec<ObjectInfo> = Vec::new();
                while batch.len() < 1000 {
                    match objectsCh.recv().await {
                        Some(o) => batch.push(o),
                        None => {
                            done = true;
                            break;
                        }
                    }
                }
                if batch.is_empty() {
                    break;
                }
                for e in inner.removeMultiObjects(&bucket, &batch, opts.GovernanceBypass).await {
                    if tx.send(e).await.is_err() {
                        return;
                    }
                }
            }
        });
        rx
    }

    /// ListObjects returns objects list after evaluating the passed options.
    /// A listing error is delivered as an ObjectInfo with `Err` set.
    pub fn ListObjects<C: ?Sized>(&self, ctx: &C, bucketName: &str, opts: ListObjectsOptions) -> mpsc::Receiver<ObjectInfo> {
        let (tx, rx) = mpsc::channel::<ObjectInfo>(1);
        let inner = self.inner.clone();
        let bucket = bucketName.to_string();
        tokio::spawn(async move {
            inner.listTask(&bucket, opts, tx).await;
        });
        rx
    }

    /// PutObjectsSnowball - put a stream of objects as a single tar archive (s3.lite extension).
    pub async fn PutObjectsSnowball<C: ?Sized>(&self, ctx: &C, bucketName: &str, opts: SnowballOptions, mut objs: mpsc::Receiver<SnowballObject>) -> Result<()> {
        super::snowball::putObjectsSnowball(self, bucketName, opts, objs).await
    }

    /// PutObjectFanOut - s3.lite extension fan-out PUT.
    pub async fn PutObjectFanOut<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, ctx: &C, bucketName: &str, fanOutData: R, fanOutReq: Vec<PutObjectFanOutEntry>) -> Result<Vec<PutObjectFanOutResponse>> {
        super::snowball::putObjectFanOut(self, bucketName, fanOutData, fanOutReq).await
    }

    // ---- tagging / retention ------------------------------------------------------------------

    /// GetObjectTagging fetches object tag(s) with options to target a specific object version in a versioned bucket.
    pub async fn GetObjectTagging<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: GetObjectTaggingOptions) -> Result<Tags> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut meta = ReqMeta::new(bucketName, objectName).q("tagging", "");
        if opts.VersionID != "" {
            meta = meta.q("versionId", &opts.VersionID);
        }
        if opts.Internal.ReplicationProxyRequest != "" {
            meta = meta.h("X-Minio-Source-Proxy-Request", &opts.Internal.ReplicationProxyRequest);
        }
        let resp = self.inner.execute("GET", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        super::pkg::tags::ParseObjectXML(&body[..])
    }

    /// PutObjectTagging replaces or creates object tag(s) with options
    /// to specify a version ID
    pub async fn PutObjectTagging<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, objectTags: &Tags, opts: PutObjectTaggingOptions) -> Result<()> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut meta = ReqMeta::new(bucketName, objectName).q("tagging", "");
        if opts.VersionID != "" {
            meta = meta.q("versionId", &opts.VersionID);
        }
        if opts.Internal.ReplicationProxyRequest != "" {
            meta = meta.h("X-Minio-Source-Proxy-Request", &opts.Internal.ReplicationProxyRequest);
        }
        let meta = meta.xmlBody(objectTags.MarshalXML()?);
        self.inner.execute("PUT", meta).await?;
        Ok(())
    }

    /// RemoveObjectTagging removes object tag(s) with options to control a specific object
    /// version in a versioned bucket
    pub async fn RemoveObjectTagging<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: RemoveObjectTaggingOptions) -> Result<()> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut meta = ReqMeta::new(bucketName, objectName).q("tagging", "");
        if opts.VersionID != "" {
            meta = meta.q("versionId", &opts.VersionID);
        }
        if opts.Internal.ReplicationProxyRequest != "" {
            meta = meta.h("X-Minio-Source-Proxy-Request", &opts.Internal.ReplicationProxyRequest);
        }
        self.inner.execute("DELETE", meta).await?;
        Ok(())
    }

    /// GetObjectRetention retrieves retention mode and until date of an object version.
    pub async fn GetObjectRetention<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, versionID: &str) -> Result<(Option<RetentionMode>, Option<Timestamp>)> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut meta = ReqMeta::new(bucketName, objectName).q("retention", "");
        if versionID != "" {
            meta = meta.q("versionId", versionID);
        }
        let resp = self.inner.execute("GET", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let mode = root.text_of("Mode");
        let until = root.text_of("RetainUntilDate");
        Ok((if mode == "" { None } else { Some(RetentionMode(mode)) }, parseISOTime(&until)))
    }

    /// PutObjectRetention sets retention mode and until date of an object version.
    pub async fn PutObjectRetention<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, versionID: &str, mode: Option<RetentionMode>, retainUntil: Option<Timestamp>, governanceBypass: bool) -> Result<()> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut body = format!("{}<Retention xmlns=\"{}\">", XML_HEADER, s3Namespace);
        if let Some(m) = &mode {
            body.push_str(&el("Mode", &m.0));
        }
        if let Some(t) = &retainUntil {
            body.push_str(&el("RetainUntilDate", &t.format("%Y-%m-%dT%H:%M:%SZ").to_string()));
        }
        body.push_str("</Retention>");
        let mut meta = ReqMeta::new(bucketName, objectName).q("retention", "");
        if versionID != "" {
            meta = meta.q("versionId", versionID);
        }
        if governanceBypass {
            meta = meta.h("X-Amz-Bypass-Governance-Retention", "true");
        }
        self.inner.execute("PUT", meta.xmlBody(body.into_bytes())).await?;
        Ok(())
    }

    /// GetObjectLegalHold gets legal-hold status of given object.
    pub async fn GetObjectLegalHold<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, versionID: &str) -> Result<Option<LegalHoldStatus>> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let mut meta = ReqMeta::new(bucketName, objectName).q("legal-hold", "");
        if versionID != "" {
            meta = meta.q("versionId", versionID);
        }
        let resp = self.inner.execute("GET", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let st = root.text_of("Status");
        Ok(if st == "" { None } else { Some(LegalHoldStatus(st)) })
    }

    /// PutObjectLegalHold sets the legal-hold status (`ON` / `OFF`) of an object version.
    pub async fn PutObjectLegalHold<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, versionID: &str, status: &LegalHoldStatus) -> Result<()> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let body = format!("{}<LegalHold xmlns=\"{}\"><Status>{}</Status></LegalHold>", XML_HEADER, s3Namespace, escape(&status.0));
        let mut meta = ReqMeta::new(bucketName, objectName).q("legal-hold", "");
        if versionID != "" {
            meta = meta.q("versionId", versionID);
        }
        self.inner.execute("PUT", meta.xmlBody(body.into_bytes())).await?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Core -- low level API: no automatic multipart, raw responses.

/// Core - Inherits Client and adds new methods to expose the low level S3 APIs.
#[derive(Clone, Default, Debug)]
pub struct Core {
    pub Client: Client,
}

impl std::ops::Deref for Core {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.Client
    }
}

/// NewCore - Returns new initialized a Core client, this CoreClient should be
/// only used under special conditions such as need to access lower primitives
/// and being able to use them to write your own wrappers.
pub fn NewCore<O: IntoOptions>(endpoint: &str, opts: O) -> Result<Core> {
    let client = New(endpoint, opts)?;
    Ok(Core { Client: client })
}

impl Core {
    /// ListObjects - List all the objects at a prefix (V1 API).
    pub async fn ListObjects(&self, bucket: &str, prefix: &str, marker: &str, delimiter: &str, maxKeys: i32) -> Result<ListBucketResult> {
        checkBucket(bucket)?;
        let mut meta = ReqMeta::new(bucket, "").q("prefix", prefix).q("marker", marker).q("delimiter", delimiter).q("encoding-type", "url");
        if maxKeys > 0 {
            meta = meta.q("max-keys", &maxKeys.to_string());
        }
        let resp = self.inner.execute("GET", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        parseListResult(&body, bucket, false)
    }

    /// ListObjectsV2 - Lists all the objects at a prefix, similar to ListObjects() but uses
    /// continuationToken instead of marker to support iteration over the results.
    pub async fn ListObjectsV2(&self, bucketName: &str, objectPrefix: &str, startAfter: &str, continuationToken: &str, delimiter: &str, maxkeys: i32) -> Result<ListBucketV2Result> {
        checkBucket(bucketName)?;
        let mut meta = ReqMeta::new(bucketName, "").q("list-type", "2").q("prefix", objectPrefix).q("delimiter", delimiter).q("encoding-type", "url");
        if continuationToken != "" {
            meta = meta.q("continuation-token", continuationToken);
        }
        if startAfter != "" {
            meta = meta.q("start-after", startAfter);
        }
        if maxkeys > 0 {
            meta = meta.q("max-keys", &maxkeys.to_string());
        }
        let resp = self.inner.execute("GET", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        parseListResult(&body, bucketName, true)
    }

    /// CopyObject - copies an object from source object to destination object on server side.
    pub async fn CopyObject<C: ?Sized>(&self, ctx: &C, sourceBucket: &str, sourceObject: &str, destBucket: &str, destObject: &str, metadata: HashMap<String, String>, srcOpts: CopySrcOptions, dstOpts: PutObjectOptions) -> Result<ObjectInfo> {
        checkBucket(sourceBucket)?;
        checkObject(sourceObject)?;
        checkBucket(destBucket)?;
        checkObject(destObject)?;
        let mut meta = ReqMeta::new(destBucket, destObject);
        let mut keys: Vec<&String> = metadata.keys().collect();
        keys.sort();
        for k in keys {
            meta = meta.h(k, &metadata[k]);
        }
        let i = &dstOpts.Internal;
        if i.ReplicationStatus.0 != "" {
            meta = meta.h("X-Amz-Replication-Status", &i.ReplicationStatus.0);
        }
        if !i.SourceMTime.is_zero() {
            meta = meta.h("X-Minio-Source-Mtime", &formatRFC3339Nano(&i.SourceMTime));
        }
        if i.SourceETag != "" {
            meta = meta.h("X-Minio-Source-Etag", &i.SourceETag);
        }
        if i.ReplicationRequest {
            meta = meta.h("X-Minio-Source-Replication-Request", "true");
        }
        if i.ReplicationValidityCheck {
            meta = meta.h("X-Minio-Source-Replication-Check", "true");
        }
        if !i.LegalholdTimestamp.is_zero() {
            meta = meta.h("X-Minio-Source-Replication-LegalHold-Timestamp", &formatRFC3339Nano(&i.LegalholdTimestamp));
        }
        if !i.RetentionTimestamp.is_zero() {
            meta = meta.h("X-Minio-Source-Replication-Retention-Timestamp", &formatRFC3339Nano(&i.RetentionTimestamp));
        }
        if !i.TaggingTimestamp.is_zero() {
            meta = meta.h("X-Minio-Source-Replication-Tagging-Timestamp", &formatRFC3339Nano(&i.TaggingTimestamp));
        }
        if !dstOpts.UserTags.is_empty() {
            let mut pairs: Vec<(&String, &String)> = dstOpts.UserTags.iter().collect();
            pairs.sort();
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in pairs {
                ser.append_pair(k, v);
            }
            meta = meta.h("X-Amz-Tagging", &ser.finish());
        }
        if let Some(sse) = &dstOpts.ServerSideEncryption {
            sse.MarshalTo(|k, v| meta.headers.push((k.to_string(), v.to_string())));
        }
        if i.SourceVersionID != "" {
            meta = meta.q("versionId", &i.SourceVersionID);
        }
        meta = copySourceHeaders(meta, sourceBucket, sourceObject, &srcOpts);
        let resp = self.inner.execute("PUT", meta).await?;
        let h = resp.headers().clone();
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        if root.name == "Error" {
            return Err(anyhow::Error::new(ErrorResponse { Code: root.text_of("Code"), Message: root.text_of("Message"), BucketName: destBucket.to_string(), Key: destObject.to_string(), StatusCode: 200, ..Default::default() }));
        }
        let hv = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        Ok(ObjectInfo {
            Key: destObject.to_string(),
            ETag: trimEtag(&root.text_of("ETag")),
            LastModified: parseISOTime(&root.text_of("LastModified")).unwrap_or_else(goTime0),
            VersionID: hv("x-amz-version-id"),
            ..Default::default()
        })
    }

    /// CopyObjectPart - creates a part in a multipart upload by copying (a part of) an existing object.
    pub async fn CopyObjectPart<C: ?Sized>(&self, ctx: &C, srcBucket: &str, srcObject: &str, destBucket: &str, destObject: &str, uploadID: &str, partID: i32, startOffset: i64, length: i64, metadata: HashMap<String, String>) -> Result<CompletePart> {
        checkBucket(srcBucket)?;
        checkObject(srcObject)?;
        checkBucket(destBucket)?;
        checkObject(destObject)?;
        if partID <= 0 {
            return Err(errInvalidArgument("Part number cannot be negative or equal to zero."));
        }
        if uploadID == "" {
            return Err(errInvalidArgument("UploadID cannot be empty."));
        }
        let mut meta = ReqMeta::new(destBucket, destObject).q("partNumber", &partID.to_string()).q("uploadId", uploadID);
        let mut keys: Vec<&String> = metadata.keys().collect();
        keys.sort();
        for k in keys {
            meta = meta.h(k, &metadata[k]);
        }
        meta = meta.h("x-amz-copy-source", &signer::encodePath(&format!("{}/{}", srcBucket, srcObject)));
        if startOffset < 0 {
            return Err(errInvalidArgument("startOffset must be non-negative"));
        }
        if length >= 0 {
            meta = meta.h("x-amz-copy-source-range", &format!("bytes={}-{}", startOffset, startOffset + length - 1));
        }
        let resp = self.inner.execute("PUT", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        if root.name == "Error" {
            return Err(anyhow::Error::new(ErrorResponse { Code: root.text_of("Code"), Message: root.text_of("Message"), BucketName: destBucket.to_string(), Key: destObject.to_string(), StatusCode: 200, ..Default::default() }));
        }
        Ok(CompletePart {
            PartNumber: partID,
            ETag: trimEtag(&root.text_of("ETag")),
            ChecksumCRC32: root.text_of("ChecksumCRC32"),
            ChecksumCRC32C: root.text_of("ChecksumCRC32C"),
            ChecksumSHA1: root.text_of("ChecksumSHA1"),
            ChecksumSHA256: root.text_of("ChecksumSHA256"),
            ChecksumCRC64NVME: root.text_of("ChecksumCRC64NVME"),
        })
    }

    /// PutObject - Upload object. Uploads using single PUT call.
    pub async fn PutObject<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, ctx: &C, bucket: &str, object: &str, mut data: R, size: i64, md5Base64: &str, sha256Hex: &str, opts: PutObjectOptions) -> Result<UploadInfo> {
        checkBucket(bucket)?;
        checkObject(object)?;
        self.inner.putObjectSingle(bucket, object, &mut data, size, &opts, md5Base64, sha256Hex).await
    }

    /// NewMultipartUpload - Initiates new multipart upload and returns the new uploadID.
    pub async fn NewMultipartUpload<C: ?Sized>(&self, ctx: &C, bucket: &str, object: &str, opts: PutObjectOptions) -> Result<String> {
        checkBucket(bucket)?;
        checkObject(object)?;
        self.inner.newMultipartUpload(bucket, object, &opts).await
    }

    /// PutObjectPart - Upload an object part.
    pub async fn PutObjectPart<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, ctx: &C, bucket: &str, object: &str, uploadID: &str, partID: i32, mut data: R, size: i64, opts: PutObjectPartOptions) -> Result<ObjectPart> {
        checkBucket(bucket)?;
        checkObject(object)?;
        if partID <= 0 {
            return Err(errInvalidArgument("Part number cannot be negative or equal to zero."));
        }
        if uploadID == "" {
            return Err(errInvalidArgument("UploadID cannot be empty."));
        }
        let mut meta = ReqMeta::new(bucket, object).q("partNumber", &partID.to_string()).q("uploadId", uploadID);
        if let Some(sse) = &opts.SSE {
            sse.MarshalTo(|k, v| meta.headers.push((k.to_string(), v.to_string())));
        }
        for (k, vs) in opts.CustomHeader.iter() {
            for v in vs {
                meta.headers.push((k.clone(), v.clone()));
            }
        }
        meta.md5 = opts.Md5Base64.clone();
        meta.sha256 = opts.Sha256Hex.clone();
        meta.unsigned = opts.DisableContentSha256;
        if size < 0 {
            // unknown size: buffer
            let mut buf = Vec::new();
            readToEnd(&mut data, &mut buf).await?;
            meta.body = Bytes::from(buf);
            let sz = meta.body.len() as i64;
            let resp = self.inner.execute("PUT", meta).await?;
            return Ok(partFromResponse(partID, sz, resp.headers()));
        }
        let resp = self.inner.executeStream(meta, &mut data, size).await?;
        Ok(partFromResponse(partID, size, resp.headers()))
    }

    /// ListObjectParts - List uploaded parts of an incomplete upload.x
    pub async fn ListObjectParts<C: ?Sized>(&self, ctx: &C, bucket: &str, object: &str, uploadID: &str, partNumberMarker: i32, maxParts: i32) -> Result<Vec<ObjectPart>> {
        checkBucket(bucket)?;
        checkObject(object)?;
        if uploadID == "" {
            return Err(errInvalidArgument("UploadID cannot be empty."));
        }
        let mut out = Vec::new();
        let mut marker = partNumberMarker;
        loop {
            let mut meta = ReqMeta::new(bucket, object).q("uploadId", uploadID);
            if marker > 0 {
                meta = meta.q("part-number-marker", &marker.to_string());
            }
            if maxParts > 0 {
                meta = meta.q("max-parts", &maxParts.to_string());
            }
            let resp = self.inner.execute("GET", meta).await?;
            let body = resp.bytes().await.map_err(anyhow::Error::new)?;
            let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
            for p in root.all("Part") {
                out.push(ObjectPart {
                    PartNumber: p.text_of("PartNumber").trim().parse().unwrap_or(0),
                    LastModified: parseISOTime(&p.text_of("LastModified")).unwrap_or_else(goTime0),
                    ETag: trimEtag(&p.text_of("ETag")),
                    Size: p.text_of("Size").trim().parse().unwrap_or(0),
                    ChecksumCRC32: p.text_of("ChecksumCRC32"),
                    ChecksumCRC32C: p.text_of("ChecksumCRC32C"),
                    ChecksumSHA1: p.text_of("ChecksumSHA1"),
                    ChecksumSHA256: p.text_of("ChecksumSHA256"),
                    ChecksumCRC64NVME: p.text_of("ChecksumCRC64NVME"),
                });
            }
            let truncated = root.text_of("IsTruncated").trim() == "true";
            if !truncated || maxParts > 0 {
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
    pub async fn CompleteMultipartUpload<C: ?Sized>(&self, ctx: &C, bucket: &str, object: &str, uploadID: &str, parts: Vec<CompletePart>, opts: PutObjectOptions) -> Result<UploadInfo> {
        checkBucket(bucket)?;
        checkObject(object)?;
        self.inner.completeMultipartUpload(bucket, object, uploadID, &parts, &opts).await
    }

    /// AbortMultipartUpload - Abort an incomplete upload.
    pub async fn AbortMultipartUpload<C: ?Sized>(&self, ctx: &C, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
        checkBucket(bucket)?;
        checkObject(object)?;
        self.inner.abortMultipartUpload(bucket, object, uploadID).await
    }

    /// GetObject is a lower level API implemented to support reading
    /// partial objects and also downloading objects with special conditions
    /// matching etag, modtime etc.
    /// Returns (body, object info, response headers).
    pub async fn GetObject<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: GetObjectOptions) -> Result<(Object, ObjectInfo, Header)> {
        checkBucket(bucketName)?;
        checkObject(objectName)?;
        let c = &*self.inner;
        let meta = super::object::getMeta(bucketName, objectName, &opts);
        let resp = c.execute("GET", meta).await?;
        let h = headerMapOf(resp.headers());
        let info = toObjectInfo(bucketName, objectName, resp.headers())?;
        let obj = Object::fromResponse(bucketName, objectName, bodyStream(resp), info.clone());
        Ok((obj, info, h))
    }

    /// StatObject is a lower level API implemented to support special conditions matching etag, modtime on a request.
    pub async fn StatObject<C: ?Sized>(&self, ctx: &C, bucketName: &str, objectName: &str, opts: StatObjectOptions) -> Result<ObjectInfo> {
        self.inner.statObject(bucketName, objectName, &opts).await
    }
}

fn partFromResponse(partID: i32, size: i64, h: &reqwest::header::HeaderMap) -> ObjectPart {
    let hv = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    ObjectPart {
        PartNumber: partID,
        ETag: trimEtag(&hv("etag")),
        Size: size,
        ChecksumCRC32: hv("x-amz-checksum-crc32"),
        ChecksumCRC32C: hv("x-amz-checksum-crc32c"),
        ChecksumSHA1: hv("x-amz-checksum-sha1"),
        ChecksumSHA256: hv("x-amz-checksum-sha256"),
        ChecksumCRC64NVME: hv("x-amz-checksum-crc64nvme"),
        ..Default::default()
    }
}

fn copySourceHeaders(mut meta: ReqMeta, srcBucket: &str, srcObject: &str, s: &CopySrcOptions) -> ReqMeta {
    let mut src = signer::encodePath(&format!("{}/{}", srcBucket, srcObject));
    let versionID = if s.VersionID != "" { s.VersionID.clone() } else { String::new() };
    if versionID != "" {
        src.push_str(&format!("?versionId={}", versionID));
    }
    meta = meta.h("x-amz-copy-source", &src);
    if s.MatchETag != "" {
        meta = meta.h("x-amz-copy-source-if-match", &s.MatchETag);
    }
    if s.NoMatchETag != "" {
        meta = meta.h("x-amz-copy-source-if-none-match", &s.NoMatchETag);
    }
    if let Some(t) = &s.MatchModifiedSince {
        meta = meta.h("x-amz-copy-source-if-modified-since", &formatHTTPTime(t));
    }
    if let Some(t) = &s.MatchUnmodifiedSince {
        meta = meta.h("x-amz-copy-source-if-unmodified-since", &formatHTTPTime(t));
    }
    if s.MatchRange {
        meta = meta.h("x-amz-copy-source-range", &format!("bytes={}-{}", s.Start, s.End));
    }
    if let Some(sse) = &s.Encryption {
        sse.MarshalTo(|k, v| meta.headers.push((k.to_string(), v.to_string())));
    }
    meta
}

// ---------------------------------------------------------------------------------------------
// list parsing

fn urlUnescape(s: &str) -> String {
    let replaced = s.replace('+', " ");
    percent_decode(&replaced)
}

fn parseOwner(n: &xml::Node) -> Owner {
    match n.child("Owner") {
        Some(o) => Owner { DisplayName: o.text_of("DisplayName"), ID: o.text_of("ID") },
        None => Owner::default(),
    }
}

fn parseListEntry(n: &xml::Node, decode: bool) -> ObjectInfo {
    let key = n.text_of("Key");
    let mut oi = ObjectInfo {
        Key: if decode { urlUnescape(&key) } else { key },
        ETag: trimEtag(&n.text_of("ETag")),
        Size: n.text_of("Size").trim().parse().unwrap_or(0),
        LastModified: parseISOTime(&n.text_of("LastModified")).unwrap_or_else(goTime0),
        StorageClass: n.text_of("StorageClass"),
        Owner: parseOwner(n),
        VersionID: n.text_of("VersionId"),
        IsLatest: n.text_of("IsLatest").trim() == "true",
        ..Default::default()
    };
    if let Some(um) = n.child("UserMetadata") {
        for e in um.children.iter() {
            oi.UserMetadata.insert(e.name.clone(), e.text.clone());
        }
    }
    let tags = n.text_of("UserTags");
    if tags != "" {
        if let Ok(t) = super::pkg::tags::ParseObjectTags(&tags) {
            oi.UserTags = t.ToMap();
        }
    }
    oi.ChecksumCRC32 = n.text_of("ChecksumCRC32");
    oi.ChecksumCRC32C = n.text_of("ChecksumCRC32C");
    oi.ChecksumSHA1 = n.text_of("ChecksumSHA1");
    oi.ChecksumSHA256 = n.text_of("ChecksumSHA256");
    oi
}

pub(super) fn parseListResult(body: &[u8], bucket: &str, v2: bool) -> Result<ListBucketV2Result> {
    let root = xml::parse(body).map_err(|e| anyhow!(e))?;
    if root.name == "Error" {
        return Err(anyhow::Error::new(ErrorResponse { Code: root.text_of("Code"), Message: root.text_of("Message"), BucketName: bucket.to_string(), StatusCode: 200, ..Default::default() }));
    }
    let encoding = root.text_of("EncodingType");
    let decode = encoding == "url";
    let dec = |s: String| if decode { urlUnescape(&s) } else { s };
    let mut res = ListBucketV2Result {
        Name: root.text_of("Name"),
        Prefix: dec(root.text_of("Prefix")),
        Delimiter: dec(root.text_of("Delimiter")),
        EncodingType: encoding.clone(),
        IsTruncated: root.text_of("IsTruncated").trim() == "true",
        MaxKeys: root.text_of("MaxKeys").trim().parse().unwrap_or(0),
        ContinuationToken: root.text_of("ContinuationToken"),
        NextContinuationToken: root.text_of("NextContinuationToken"),
        StartAfter: dec(root.text_of("StartAfter")),
        FetchOwner: root.text_of("FetchOwner"),
        ..Default::default()
    };
    for c in root.all("Contents") {
        res.Contents.push(parseListEntry(c, decode));
    }
    for p in root.all("CommonPrefixes") {
        res.CommonPrefixes.push(CommonPrefix { Prefix: dec(p.text_of("Prefix")) });
    }
    if !v2 {
        // V1: NextMarker is only returned with a delimiter; otherwise it is the last key.
        let mut next = dec(root.text_of("NextMarker"));
        if next == "" && res.IsTruncated {
            let lastKey = res.Contents.last().map(|o| o.Key.clone()).unwrap_or_default();
            let lastPrefix = res.CommonPrefixes.last().map(|p| p.Prefix.clone()).unwrap_or_default();
            next = std::cmp::max(lastKey, lastPrefix);
        }
        res.NextContinuationToken = next;
    }
    Ok(res)
}

impl ClientInner {
    async fn executeRaw(&self, method: &str, meta: ReqMeta) -> Result<reqwest::Response> {
        // Like execute() but hands back non-2xx responses (not retried) for the caller to inspect.
        let region = if meta.location != "" { meta.location.clone() } else { self.bucketRegion(&meta.bucket).await? };
        let creds = self.opts.Creds.Get()?;
        let payloadHash = if meta.sha256 != "" { meta.sha256.clone() } else { hex::encode(signer::sum256(&meta.body)) };
        let (url, headers) = self.prepare(method, &meta, &region, &creds, &payloadHash);
        self.send(method, &url, &headers, meta.body.clone()).await
    }

    pub(super) async fn bucketRegionProbe(&self, bucket: &str) -> Result<String> {
        // Region lookup that bypasses the cache (used by the health check).
        self.bucketLoc.lock().remove(bucket);
        self.bucketRegion(bucket).await
    }

    // ---- put ----------------------------------------------------------------------------------

    fn putMeta(&self, bucket: &str, object: &str, opts: &PutObjectOptions) -> ReqMeta {
        let mut meta = ReqMeta::new(bucket, object).headerMap(&opts.Header());
        meta.unsigned = opts.DisableContentSha256;
        meta
    }

    fn uploadInfo(&self, bucket: &str, object: &str, size: i64, h: &reqwest::header::HeaderMap) -> UploadInfo {
        let hv = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let exp = hv("x-amz-expiration");
        let mut ui = UploadInfo {
            Bucket: bucket.to_string(),
            Key: object.to_string(),
            ETag: trimEtag(&hv("etag")),
            Size: size,
            VersionID: hv("x-amz-version-id"),
            ChecksumCRC32: hv("x-amz-checksum-crc32"),
            ChecksumCRC32C: hv("x-amz-checksum-crc32c"),
            ChecksumSHA1: hv("x-amz-checksum-sha1"),
            ChecksumSHA256: hv("x-amz-checksum-sha256"),
            ChecksumCRC64NVME: hv("x-amz-checksum-crc64nvme"),
            ChecksumMode: hv("x-amz-checksum-type"),
            ..Default::default()
        };
        if let Some(t) = parseHTTPTime(&hv("last-modified")) {
            ui.LastModified = t;
        }
        if exp != "" {
            let (t, rule) = amzExpiration(&exp);
            ui.Expiration = t;
            ui.ExpirationRuleID = rule;
        }
        ui
    }

    /// Single PUT of `size` bytes (`size < 0`: read to EOF into memory).
    pub(super) async fn putObjectSingle<R: tokio::io::AsyncRead + Unpin + Send>(&self, bucket: &str, object: &str, reader: &mut R, size: i64, opts: &PutObjectOptions, md5Base64: &str, sha256Hex: &str) -> Result<UploadInfo> {
        let mut meta = self.putMeta(bucket, object, opts);
        if opts.Internal.SourceVersionID != "" {
            meta = meta.q("versionId", &opts.Internal.SourceVersionID);
        }
        meta.md5 = md5Base64.to_string();
        meta.sha256 = sha256Hex.to_string();
        let needBuffer = size < 0 || opts.SendContentMd5 || opts.Checksum.IsSet();
        if !needBuffer {
            let resp = self.executeStream(meta, reader, size).await?;
            return Ok(self.uploadInfo(bucket, object, size, resp.headers()));
        }
        let data = readExact(reader, size, bucket, object).await?;
        let sz = data.len() as i64;
        if opts.SendContentMd5 && meta.md5 == "" {
            meta.md5 = super::pkg::s3utils::SumMD5Base64(&data);
        }
        if opts.Checksum.IsSet() {
            meta = meta.h(opts.Checksum.Key(), &checksumBase64(opts.Checksum, &data));
        }
        meta.body = Bytes::from(data);
        let resp = self.execute("PUT", meta).await?;
        Ok(self.uploadInfo(bucket, object, sz, resp.headers()))
    }

    // S3 client putObjectMultipartStreamNoLength: an upload of unknown size is always a multipart upload (even for an
    // empty or a one part object), in parts of optimalPartInfo(-1) = ceil(5TiB / 10000 / 16MiB) * 16MiB bytes.
    pub(super) async fn putObjectUnknownSize<R: tokio::io::AsyncRead + Unpin + Send>(&self, bucket: &str, object: &str, reader: &mut R, opts: &PutObjectOptions) -> Result<UploadInfo> {
        const UNKNOWN_SIZE_PART: usize = 33 * 16 * 1024 * 1024;
        let partSize = if opts.PartSize > 0 { opts.PartSize as usize } else { UNKNOWN_SIZE_PART };
        // the upload is initiated before the first byte is read (a failure shows at the first write, not at close)
        let uploadID = self.newMultipartUpload(bucket, object, opts).await?;
        let res: Result<UploadInfo> = async {
            let mut parts: Vec<CompletePart> = Vec::new();
            let mut total: i64 = 0;
            let (mut buf, _eof) = readUpTo(reader, partSize).await?;
            let mut partNumber = 1;
            loop {
                checkPartNumber(partNumber)?;
                let n = buf.len() as i64;
                total += n;
                let part = self.putPartBuffered(bucket, object, &uploadID, partNumber, Bytes::from(std::mem::take(&mut buf)), opts).await?;
                parts.push(part);
                partNumber += 1;
                let (next, eof) = readUpTo(reader, partSize).await?;
                if next.is_empty() {
                    break;
                }
                buf = next;
                if eof {
                    let n = buf.len() as i64;
                    total += n;
                    let part = self.putPartBuffered(bucket, object, &uploadID, partNumber, Bytes::from(std::mem::take(&mut buf)), opts).await?;
                    parts.push(part);
                    break;
                }
            }
            let mut ui = self.completeMultipartUpload(bucket, object, &uploadID, &parts, opts).await?;
            ui.Size = total;
            Ok(ui)
        }
        .await;
        if res.is_err() {
            let _ = self.abortMultipartUpload(bucket, object, &uploadID).await;
        }
        res
    }

    pub(super) async fn putObjectMultipart<R: tokio::io::AsyncRead + Unpin + Send>(&self, bucket: &str, object: &str, reader: &mut R, size: i64, opts: &PutObjectOptions) -> Result<UploadInfo> {
        let (totalParts, partSize, lastPartSize) = optimalPartInfo(size, opts.PartSize)?;
        let uploadID = self.newMultipartUpload(bucket, object, opts).await?;
        let res: Result<UploadInfo> = async {
            let mut parts: Vec<CompletePart> = Vec::with_capacity(totalParts as usize);
            for n in 1..=totalParts {
                let this = if n == totalParts { lastPartSize } else { partSize };
                if opts.Checksum.IsSet() || opts.SendContentMd5 {
                    let data = readExact(reader, this, bucket, object).await?;
                    parts.push(self.putPartBuffered(bucket, object, &uploadID, n, Bytes::from(data), opts).await?);
                    continue;
                }
                let mut meta = ReqMeta::new(bucket, object).q("partNumber", &n.to_string()).q("uploadId", &uploadID);
                meta.unsigned = opts.DisableContentSha256;
                if let Some(sse) = &opts.ServerSideEncryption {
                    sse.MarshalTo(|k, v| meta.headers.push((k.to_string(), v.to_string())));
                }
                let resp = self.executeStream(meta, &mut *reader, this).await?;
                let p = partFromResponse(n, this, resp.headers());
                parts.push(CompletePart { PartNumber: n, ETag: p.ETag, ChecksumCRC32: p.ChecksumCRC32, ChecksumCRC32C: p.ChecksumCRC32C, ChecksumSHA1: p.ChecksumSHA1, ChecksumSHA256: p.ChecksumSHA256, ChecksumCRC64NVME: p.ChecksumCRC64NVME });
            }
            let mut ui = self.completeMultipartUpload(bucket, object, &uploadID, &parts, opts).await?;
            ui.Size = size;
            Ok(ui)
        }
        .await;
        if res.is_err() {
            let _ = self.abortMultipartUpload(bucket, object, &uploadID).await;
        }
        res
    }

    async fn putPartBuffered(&self, bucket: &str, object: &str, uploadID: &str, partNumber: i32, data: Bytes, opts: &PutObjectOptions) -> Result<CompletePart> {
        let mut meta = ReqMeta::new(bucket, object).q("partNumber", &partNumber.to_string()).q("uploadId", uploadID);
        meta.unsigned = opts.DisableContentSha256;
        if let Some(sse) = &opts.ServerSideEncryption {
            sse.MarshalTo(|k, v| meta.headers.push((k.to_string(), v.to_string())));
        }
        if opts.SendContentMd5 {
            meta.md5 = super::pkg::s3utils::SumMD5Base64(&data);
        }
        if opts.Checksum.IsSet() {
            meta = meta.h(opts.Checksum.Key(), &checksumBase64(opts.Checksum, &data));
        }
        meta.body = data;
        let resp = self.execute("PUT", meta).await?;
        let p = partFromResponse(partNumber, 0, resp.headers());
        Ok(CompletePart { PartNumber: partNumber, ETag: p.ETag, ChecksumCRC32: p.ChecksumCRC32, ChecksumCRC32C: p.ChecksumCRC32C, ChecksumSHA1: p.ChecksumSHA1, ChecksumSHA256: p.ChecksumSHA256, ChecksumCRC64NVME: p.ChecksumCRC64NVME })
    }

    pub(super) async fn newMultipartUpload(&self, bucket: &str, object: &str, opts: &PutObjectOptions) -> Result<String> {
        let mut meta = self.putMeta(bucket, object, opts).q("uploads", "");
        // S3 client initiateMultipartUpload: a replicated multipart upload keeps the version id of the source
        if opts.Internal.SourceVersionID != "" {
            if opts.Internal.SourceVersionID != "null" && uuid::Uuid::parse_str(&opts.Internal.SourceVersionID).is_err() {
                return Err(errInvalidArgument(&format!("invalid versionId {:?}", opts.Internal.SourceVersionID)));
            }
            meta = meta.q("versionId", &opts.Internal.SourceVersionID);
        }
        if opts.Checksum.IsSet() {
            meta = meta.h("X-Amz-Checksum-Algorithm", opts.Checksum.String());
            if opts.Checksum.FullObjectRequested() {
                meta = meta.h("X-Amz-Checksum-Type", "FULL_OBJECT");
            }
        }
        let resp = self.execute("POST", meta).await?;
        let body = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&body).map_err(|e| anyhow!(e))?;
        let id = root.text_of("UploadId");
        if id == "" {
            return Err(anyhow::Error::new(ErrorResponse { StatusCode: 200, Code: "InternalError".into(), Message: "empty UploadId in InitiateMultipartUpload response".into(), BucketName: bucket.to_string(), Key: object.to_string(), ..Default::default() }));
        }
        Ok(id)
    }

    pub(super) async fn completeMultipartUpload(&self, bucket: &str, object: &str, uploadID: &str, parts: &[CompletePart], opts: &PutObjectOptions) -> Result<UploadInfo> {
        let mut sorted: Vec<&CompletePart> = parts.iter().collect();
        sorted.sort_by_key(|p| p.PartNumber);
        let mut body = format!("{}<CompleteMultipartUpload xmlns=\"{}\">", XML_HEADER, s3Namespace);
        for p in sorted {
            body.push_str("<Part>");
            body.push_str(&el("PartNumber", &p.PartNumber.to_string()));
            body.push_str(&el("ETag", &p.ETag));
            for (name, v) in [("ChecksumCRC32", &p.ChecksumCRC32), ("ChecksumCRC32C", &p.ChecksumCRC32C), ("ChecksumSHA1", &p.ChecksumSHA1), ("ChecksumSHA256", &p.ChecksumSHA256), ("ChecksumCRC64NVME", &p.ChecksumCRC64NVME)] {
                if v != "" {
                    body.push_str(&el(name, v));
                }
            }
            body.push_str("</Part>");
        }
        body.push_str("</CompleteMultipartUpload>");
        let mut hdrs = opts.Header();
        // Content-Type of the complete request is the XML; object metadata travels in the same headers
        // as S3 client (customHeader: opts.Header()) except the ones that would collide.
        hdrs.remove("Content-Type");
        let mut meta = ReqMeta::new(bucket, object).q("uploadId", uploadID).headerMap(&hdrs).xmlBody(body.into_bytes());
        dropKmsKeyForAmazon(&self.endpointURL.Host, &mut meta.headers);
        let resp = self.execute("POST", meta).await?;
        let h = resp.headers().clone();
        let rbody = resp.bytes().await.map_err(anyhow::Error::new)?;
        let root = xml::parse(&rbody).map_err(|e| anyhow!(e))?;
        if root.name == "Error" {
            return Err(anyhow::Error::new(ErrorResponse { StatusCode: 200, Code: root.text_of("Code"), Message: root.text_of("Message"), BucketName: bucket.to_string(), Key: object.to_string(), RequestID: root.text_of("RequestId"), HostID: root.text_of("HostId"), ..Default::default() }));
        }
        let mut ui = self.uploadInfo(bucket, object, 0, &h);
        ui.Location = root.text_of("Location");
        ui.ETag = trimEtag(&root.text_of("ETag"));
        ui.ChecksumCRC32 = root.text_of("ChecksumCRC32");
        ui.ChecksumCRC32C = root.text_of("ChecksumCRC32C");
        ui.ChecksumSHA1 = root.text_of("ChecksumSHA1");
        ui.ChecksumSHA256 = root.text_of("ChecksumSHA256");
        ui.ChecksumCRC64NVME = root.text_of("ChecksumCRC64NVME");
        Ok(ui)
    }

    pub(super) async fn abortMultipartUpload(&self, bucket: &str, object: &str, uploadID: &str) -> Result<()> {
        if uploadID == "" {
            return Err(errInvalidArgument("UploadID cannot be empty."));
        }
        self.execute("DELETE", ReqMeta::new(bucket, object).q("uploadId", uploadID)).await?;
        Ok(())
    }

    // ---- delete multiple ---------------------------------------------------------------------

    async fn removeMultiObjects(&self, bucket: &str, batch: &[ObjectInfo], governanceBypass: bool) -> Vec<RemoveObjectError> {
        let mut body = format!("{}<Delete><Quiet>true</Quiet>", XML_HEADER);
        for o in batch {
            body.push_str("<Object>");
            body.push_str(&el("Key", &o.Key));
            if o.VersionID != "" {
                body.push_str(&el("VersionId", &o.VersionID));
            }
            body.push_str("</Object>");
        }
        body.push_str("</Delete>");
        let mut meta = ReqMeta::new(bucket, "").q("delete", "").xmlBody(body.into_bytes());
        if governanceBypass {
            meta = meta.h("X-Amz-Bypass-Governance-Retention", "true");
        }
        let fail = |e: anyhow::Error| -> Vec<RemoveObjectError> {
            let msg = format!("{}", e);
            batch.iter().map(|o| RemoveObjectError { ObjectName: o.Key.clone(), VersionID: o.VersionID.clone(), Err: Some(anyhow!("{}", msg)) }).collect()
        };
        let resp = match self.execute("POST", meta).await {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let rbody = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => return fail(anyhow::Error::new(e)),
        };
        let root = match xml::parse(&rbody) {
            Ok(r) => r,
            Err(e) => return fail(anyhow!(e)),
        };
        let mut out = Vec::new();
        for e in root.all("Error") {
            out.push(RemoveObjectError {
                ObjectName: e.text_of("Key"),
                VersionID: e.text_of("VersionId"),
                Err: Some(anyhow::Error::new(ErrorResponse { StatusCode: 200, Code: e.text_of("Code"), Message: e.text_of("Message"), BucketName: bucket.to_string(), Key: e.text_of("Key"), ..Default::default() })),
            });
        }
        out
    }

    // ---- list --------------------------------------------------------------------------------

    async fn listTask(&self, bucket: &str, opts: ListObjectsOptions, tx: mpsc::Sender<ObjectInfo>) {
        let sendErr = |e: anyhow::Error| ObjectInfo { Err: Some(e), ..Default::default() };
        if let Err(e) = checkBucket(bucket).and_then(|_| super::pkg::s3utils::CheckValidObjectNamePrefix(&opts.Prefix).map_err(|e| errInvalidObjectName(&e.to_string()))) {
            let _ = tx.send(sendErr(e)).await;
            return;
        }
        let delimiter = if opts.Recursive { "" } else { "/" };
        let mut token = String::new(); // continuation token / marker
        let mut keyMarker = opts.StartAfter.clone();
        let mut versionMarker = String::new();
        let mut first = true;
        loop {
            let mut meta = ReqMeta::new(bucket, "");
            let res: Result<Vec<ObjectInfo>>;
            let mut truncated = false;
            let mut commonPrefixes: Vec<String> = Vec::new();
            if opts.WithVersions {
                meta = meta.q("versions", "").q("prefix", &opts.Prefix).q("delimiter", delimiter).q("encoding-type", "url");
                if keyMarker != "" {
                    meta = meta.q("key-marker", &keyMarker);
                }
                if versionMarker != "" {
                    meta = meta.q("version-id-marker", &versionMarker);
                }
                if opts.MaxKeys > 0 {
                    meta = meta.q("max-keys", &opts.MaxKeys.to_string());
                }
                if opts.WithMetadata {
                    meta = meta.q("metadata", "true");
                }
            } else if opts.UseV1 {
                meta = meta.q("prefix", &opts.Prefix).q("delimiter", delimiter).q("encoding-type", "url");
                if keyMarker != "" {
                    meta = meta.q("marker", &keyMarker);
                }
                if opts.MaxKeys > 0 {
                    meta = meta.q("max-keys", &opts.MaxKeys.to_string());
                }
            } else {
                meta = meta.q("list-type", "2").q("prefix", &opts.Prefix).q("delimiter", delimiter).q("encoding-type", "url").q("fetch-owner", "true");
                if token != "" {
                    meta = meta.q("continuation-token", &token);
                }
                if first && keyMarker != "" {
                    meta = meta.q("start-after", &keyMarker);
                }
                if opts.MaxKeys > 0 {
                    meta = meta.q("max-keys", &opts.MaxKeys.to_string());
                }
                if opts.WithMetadata {
                    meta = meta.q("metadata", "true");
                }
            }
            first = false;
            let resp = match self.execute("GET", meta).await {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(sendErr(e)).await;
                    return;
                }
            };
            let body = match resp.bytes().await {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(sendErr(anyhow::Error::new(e))).await;
                    return;
                }
            };
            let mut items: Vec<ObjectInfo> = Vec::new();
            if opts.WithVersions {
                let root = match xml::parse(&body) {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = tx.send(sendErr(anyhow!(e))).await;
                        return;
                    }
                };
                let decode = root.text_of("EncodingType") == "url";
                for n in root.children.iter() {
                    match n.name.as_str() {
                        "Version" => items.push(parseListEntry(n, decode)),
                        "DeleteMarker" => {
                            let mut o = parseListEntry(n, decode);
                            o.IsDeleteMarker = true;
                            items.push(o);
                        }
                        "CommonPrefixes" => {
                            let p = n.text_of("Prefix");
                            items.push(ObjectInfo { Key: if decode { urlUnescape(&p) } else { p }, ..Default::default() });
                        }
                        _ => {}
                    }
                }
                truncated = root.text_of("IsTruncated").trim() == "true";
                let nk = root.text_of("NextKeyMarker");
                keyMarker = if decode { urlUnescape(&nk) } else { nk };
                versionMarker = root.text_of("NextVersionIdMarker");
                if truncated && keyMarker == "" && versionMarker == "" {
                    truncated = false;
                }
            } else {
                let r = match parseListResult(&body, bucket, !opts.UseV1) {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = tx.send(sendErr(e)).await;
                        return;
                    }
                };
                items.extend(r.Contents.into_iter());
                for p in r.CommonPrefixes {
                    items.push(ObjectInfo { Key: p.Prefix, ..Default::default() });
                }
                truncated = r.IsTruncated;
                if opts.UseV1 {
                    keyMarker = r.NextContinuationToken;
                    if truncated && keyMarker == "" {
                        truncated = false;
                    }
                } else {
                    token = r.NextContinuationToken;
                    if truncated && token == "" {
                        truncated = false;
                    }
                }
            }
            for it in items {
                if tx.send(it).await.is_err() {
                    return;
                }
            }
            if !truncated {
                return;
            }
        }
    }
}

fn amzExpiration(s: &str) -> (Timestamp, String) {
    let mut date = goTime0();
    let mut rule = String::new();
    if let Some(i) = s.find("expiry-date=\"") {
        let rest = &s[i + "expiry-date=\"".len()..];
        if let Some(j) = rest.find('"') {
            if let Some(t) = parseHTTPTime(&rest[..j]) {
                date = t;
            }
        }
    }
    if let Some(i) = s.find("rule-id=\"") {
        let rest = &s[i + "rule-id=\"".len()..];
        if let Some(j) = rest.find('"') {
            rule = rest[..j].to_string();
        }
    }
    (date, rule)
}

/// Amazon S3 rejects the KMS key id header on CompleteMultipartUpload (it is only valid on initiate).
pub(crate) fn dropKmsKeyForAmazon(host: &str, headers: &mut Vec<(String, String)>) {
    if super::pkg::s3utils::IsAmazonEndpoint(host) {
        headers.retain(|(k, _)| !k.eq_ignore_ascii_case(super::pkg::encrypt::SseKmsKeyID));
    }
}

/// A multipart upload has at most `maxPartsCount` parts.
pub(crate) fn checkPartNumber(partNumber: i32) -> Result<()> {
    if partNumber > maxPartsCount as i32 {
        return Err(errInvalidArgument("Too many parts for the multipart upload"));
    }
    Ok(())
}

/// optimalPartInfo: (total parts, part size, last part size) for a known object size.
pub(crate) fn optimalPartInfo(objectSize: i64, configuredPartSize: u64) -> Result<(i32, i64, i64)> {
    if objectSize > maxMultipartPutObjectSize {
        return Err(anyhow::Error::new(ErrorResponse {
            StatusCode: 400,
            Code: "EntityTooLarge".into(),
            Message: format!("Your proposed upload size {} exceeds the maximum allowed object size {} for single PUT operation.", objectSize, maxMultipartPutObjectSize),
            ..Default::default()
        }));
    }
    let partSize: i64;
    if configuredPartSize > 0 {
        let ps = configuredPartSize as i64;
        if ps > objectSize {
            // single part
            return Ok((1, objectSize, objectSize));
        }
        if objectSize > ps * maxPartsCount {
            return Err(errInvalidArgument(&format!("Part size {} is too small for object size {} (max {} parts)", ps, objectSize, maxPartsCount)));
        }
        partSize = ps;
    } else {
        let p = (objectSize as f64 / maxPartsCount as f64).ceil();
        partSize = ((p / minPartSize as f64).ceil() * minPartSize as f64) as i64;
    }
    let partSize = std::cmp::max(partSize, absMinPartSize);
    let total = ((objectSize as f64) / (partSize as f64)).ceil() as i64;
    let last = objectSize - (total - 1) * partSize;
    Ok((total as i32, partSize, last))
}

/// Reads to EOF.
pub(super) async fn readToEnd<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, out: &mut Vec<u8>) -> Result<()> {
    let mut chunk = vec![0u8; 256 * 1024];
    loop {
        let n = readSome(&mut *reader, &mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

/// Reads exactly `size` bytes (or to EOF when `size < 0`).
async fn readExact<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, size: i64, bucket: &str, object: &str) -> Result<Vec<u8>> {
    if size < 0 {
        let mut buf = Vec::new();
        readToEnd(reader, &mut buf).await?;
        return Ok(buf);
    }
    let (buf, eof) = readUpTo(reader, size as usize).await?;
    if (buf.len() as i64) != size {
        return Err(anyhow::Error::new(ErrUnexpectedEOF(buf.len() as i64, size, bucket, object)));
    }
    Ok(buf)
}

/// Reads up to `max` bytes; the flag tells whether EOF was reached.
async fn readUpTo<R: tokio::io::AsyncRead + Unpin + Send>(reader: &mut R, max: usize) -> Result<(Vec<u8>, bool)> {
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; std::cmp::min(max, 1 << 20).max(1)];
    while buf.len() < max {
        let want = std::cmp::min(chunk.len(), max - buf.len());
        let n = readSome(&mut *reader, &mut chunk[..want]).await?;
        if n == 0 {
            return Ok((buf, true));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok((buf, false))
}

pub(crate) fn checksumBase64(t: ChecksumType, data: &[u8]) -> String {
    use base64::Engine as _;
    use sha2::Digest;
    let raw: Vec<u8> = match t.Base().0 {
        checksumCRC32 => crc32fast::hash(data).to_be_bytes().to_vec(),
        checksumCRC32C => crc32c::crc32c(data).to_be_bytes().to_vec(),
        checksumSHA1 => sha1::Sha1::digest(data).to_vec(),
        checksumSHA256 => sha2::Sha256::digest(data).to_vec(),
        checksumCRC64NVME => {
            let mut d = crc64fast_nvme::Digest::new();
            d.write(data);
            d.sum64().to_be_bytes().to_vec()
        }
        _ => Vec::new(),
    };
    base64::engine::general_purpose::STANDARD.encode(raw)
}
