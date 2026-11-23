use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use reqwest::Method;
use tokio::sync::mpsc;
use crate::pkg::tags::Tags;
use crate::request::{
    ClientInner, ReqMeta, check_bucket, check_object, err_invalid_argument, go_time0, parse_iso_time,
};
use crate::xml;
use crate::types::{
    BucketInfo, BucketVersioningConfiguration, GetObjectTaggingOptions, ListObjectsOptions, MIN_PART_SIZE, ObjectInfo, PutObjectOptions, PutObjectTaggingOptions, RemoveObjectOptions,
    RemoveObjectTaggingOptions, RetentionMode, StatObjectOptions, URL, UploadInfo, to_error_response,
};
use crate::client::meta_part::{partial_stat, remove_meta, tagging_meta};
use crate::client::object_ref::ObjectRef;
use crate::client::object_upload::ObjectUpload;
use crate::client::put_args::PutArgs;

/// Client implements Amazon S3 compatible methods. Cheap to clone (shared state).
#[derive(Clone)]
pub struct Client {
    pub(super) inner: Arc<ClientInner>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("endpoint", &self.inner.endpoint_url.string()).finish()
    }
}

impl Client {
/// SetAppInfo - add application details to user agent.
    pub fn set_app_info(&self, app_name: &str, app_version: &str) {
        // if app name and version are not set, we do not set a new user agent.
        if app_name != "" && app_version != "" {
            *self.inner.app_info.lock() = Some((app_name.to_string(), app_version.to_string()));
        }
    }

/// EndpointURL returns the URL of the S3 endpoint.
    pub fn endpoint_url(&self) -> URL {
        self.inner.endpoint_url.clone()
    }

// ---- buckets -------------------------------------------------------------------------------

    /// BucketExists verifies if bucket exists and you have permission to access it.
    pub async fn bucket_exists<C: ?Sized>(&self, _ctx: &C, bucket_name: &str) -> Result<bool> {
        check_bucket(bucket_name)?;
        match self.inner.execute(&Method::HEAD, ReqMeta::new(bucket_name, "")).await {
            Ok(_) => Ok(true),
            Err(error) => {
                if to_error_response(&error).code == "NoSuchBucket" {
                    return Ok(false);
                }
                Err(error)
            }
        }
    }

/// ListBuckets list all buckets owned by this authenticated user.
    pub async fn list_buckets<C: ?Sized>(&self, _ctx: &C) -> Result<Vec<BucketInfo>> {
        let reply = self.inner.execute_buffered(&Method::GET, ReqMeta::new("", "")).await?;
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        let mut out = Vec::new();
        if let Some(buckets) = root.child("Buckets") {
            for bucket in buckets.all("Bucket") {
                out.push(BucketInfo { name: bucket.text_of("Name"), creation_date: parse_iso_time(&bucket.text_of("CreationDate")).unwrap_or_else(go_time0) });
            }
        }
        Ok(out)
    }

/// GetBucketVersioning gets the versioning configuration set on a bucket.
    pub async fn get_bucket_versioning<C: ?Sized>(&self, _ctx: &C, bucket_name: &str) -> Result<BucketVersioningConfiguration> {
        check_bucket(bucket_name)?;
        let reply = self.inner.execute_buffered(&Method::GET, ReqMeta::new(bucket_name, "").query("versioning", "")).await?;
        let mut config = BucketVersioningConfiguration::default();
        if reply.body.is_empty() {
            return Ok(config);
        }
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        config.status = root.text_of("Status");
        config.mfa_delete = root.text_of("MfaDelete");
        if let Some(ex) = root.child("ExcludedPrefixes") {
            for prefix in ex.all("Prefix") {
                config.excluded_prefixes.push(prefix.text.clone());
            }
        }
        config.exclude_folders = root.text_of("ExcludeFolders") == "true";
        Ok(config)
    }

/// GetObjectLockConfig gets object lock configuration of given bucket.
    /// Returns (objectLock, mode, validity, unit).
    pub async fn get_object_lock_config<C: ?Sized>(&self, _ctx: &C, bucket_name: &str) -> Result<(String, Option<RetentionMode>, Option<u32>, Option<String>)> {
        check_bucket(bucket_name)?;
        let reply = self.inner.execute_buffered(&Method::GET, ReqMeta::new(bucket_name, "").query("object-lock", "")).await?;
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        let object_lock = root.text_of("ObjectLockEnabled");
        let (mut mode, mut validity, mut unit) = (None, None, None);
        if let Some(dr) = root.child("Rule").and_then(|rule| rule.child("DefaultRetention")) {
            let mode_text = dr.text_of("Mode");
            if mode_text != "" {
                mode = Some(RetentionMode(mode_text));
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

    // ---- objects -------------------------------------------------------------------------------

    /// StatObject verifies if object exists, you have permission to access it
    /// and returns information about the object.
    pub async fn stat_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: StatObjectOptions) -> Result<ObjectInfo> {
        self.inner.stat_object(bucket_name, object_name, &options).await
    }

/// StatObjectPartial is StatObject returning, together with the error, the partial object
    /// information carried by the failed response (version id, delete marker, replication ready).
    pub async fn stat_object_partial<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: StatObjectOptions) -> (ObjectInfo, Option<anyhow::Error>) {
        if let Err(error) = check_bucket(bucket_name).and_then(|_| check_object(object_name)) {
            return (ObjectInfo::default(), Some(error));
        }
        let metadata = super::super::object::get_meta(bucket_name, object_name, &options);
        match self.inner.execute_raw(&Method::HEAD, metadata).await {
            Err(error) => (ObjectInfo::default(), Some(error)),
            Ok(response) => partial_stat(ObjectRef::new(bucket_name, object_name), &options.version_id, response).await,
        }
    }

/// PutObject creates an object in a bucket.
    ///
    /// Sizes below the part size (16MiB by default) are uploaded with one PUT, larger ones with a
    /// multipart upload; `size == -1` streams the reader in `PartSize` (default 64MiB) buffers.
    pub async fn put_object<C: ?Sized, R: tokio::io::AsyncRead + Unpin + Send>(&self, _ctx: &C, upload: ObjectUpload<'_, R>, options: PutObjectOptions) -> Result<UploadInfo> {
        let ObjectUpload { dest, mut reader, size } = upload;
        check_bucket(dest.bucket_name)?;
        check_object(dest.object_name)?;
        let inner = &*self.inner;
        if size < 0 && options.disable_multipart {
            return Err(err_invalid_argument("Object size -1 is not supported with DisableMultipart"));
        }
        let part_size = if options.part_size > 0 { options.part_size as i64 } else { MIN_PART_SIZE };
        let args = PutArgs { dest, size, opts: &options, md5_base64: "", sha256_hex: "" };
        if size >= 0 && (size < part_size || options.disable_multipart) {
            return inner.put_object_single(&args, &mut reader).await;
        }
        if size < 0 {
            return inner.put_object_unknown_size(dest, &mut reader, &options).await;
        }
        inner.put_object_multipart(&args, &mut reader).await
    }

/// RemoveObject removes an object from a bucket.
    pub async fn remove_object<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: RemoveObjectOptions) -> Result<()> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        self.inner.execute(&Method::DELETE, remove_meta(bucket_name, object_name, &options)).await?;
        Ok(())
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
        let reply = self.inner.execute_buffered(&Method::GET, metadata).await?;
        super::super::pkg::tags::parse_object_xml(&reply.body[..])
    }

/// PutObjectTagging replaces or creates object tag(s) with options
    /// to specify a version ID
    pub async fn put_object_tagging<C: ?Sized>(&self, _ctx: &C, dest: ObjectRef<'_>, object_tags: &Tags, options: PutObjectTaggingOptions) -> Result<()> {
        check_bucket(dest.bucket_name)?;
        check_object(dest.object_name)?;
        let metadata = tagging_meta(dest.bucket_name, dest.object_name, &options.version_id, &options.internal.replication_proxy_request);
        let metadata = metadata.xml_body(object_tags.marshal_xml());
        self.inner.execute(&Method::PUT, metadata).await?;
        Ok(())
    }

/// RemoveObjectTagging removes object tag(s) with options to control a specific object
    /// version in a versioned bucket
    pub async fn remove_object_tagging<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, options: RemoveObjectTaggingOptions) -> Result<()> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let metadata = tagging_meta(bucket_name, object_name, &options.version_id, &options.internal.replication_proxy_request);
        self.inner.execute(&Method::DELETE, metadata).await?;
        Ok(())
    }

/// GetObjectRetention retrieves retention mode and until date of an object version.
    pub async fn get_object_retention<C: ?Sized>(&self, _ctx: &C, bucket_name: &str, object_name: &str, version_id: &str) -> Result<(Option<RetentionMode>, Option<Timestamp>)> {
        check_bucket(bucket_name)?;
        check_object(object_name)?;
        let mut metadata = ReqMeta::new(bucket_name, object_name).query("retention", "");
        if version_id != "" {
            metadata = metadata.query("versionId", version_id);
        }
        let reply = self.inner.execute_buffered(&Method::GET, metadata).await?;
        let root = xml::parse(&reply.body).map_err(|error| anyhow!(error))?;
        let mode = root.text_of("Mode");
        let until = root.text_of("RetainUntilDate");
        Ok((if mode == "" { None } else { Some(RetentionMode(mode)) }, parse_iso_time(&until)))
    }
}
