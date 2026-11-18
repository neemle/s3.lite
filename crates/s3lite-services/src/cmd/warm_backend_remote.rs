//! PORT OF go-src/cmd/warm-backend-s3.lite.go (136 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::admin_types;
use crate::s3_client as s3c;
use crate::s3_client::pkg::credentials;

pub struct WarmBackendRemote {
    pub warm_backend_s3: WarmBackendS3,
}

// var _ WarmBackend = (*warmBackendRemote)(nil)

pub const MAX_MULTIPART_PUT_OBJECT_SIZE: i64 = 1024 * 1024 * 1024 * 1024 * 5;
pub const MAX_PARTS_COUNT: i64 = 10000;
pub const MAX_PART_SIZE: i64 = 1024 * 1024 * 1024 * 5;
pub const MIN_PART_SIZE: i64 = 1024 * 1024 * 128; // chosen by us to be optimal for HDDs

/// optimalPartInfo - calculate the optimal part info for a given
/// object size.
///
/// NOTE: Assumption here is that for any object to be uploaded to any S3 compatible
/// object storage it will have the following parameters as constants.
///
///    maxPartsCount - 10000
///    maxMultipartPutObjectSize - 5TiB
pub(crate) fn optimal_part_size(object_size: i64) -> Result<i64> {
    let mut object_size = object_size;
    // object size is '-1' set it to 5TiB.
    if object_size == -1 {
        object_size = MAX_MULTIPART_PUT_OBJECT_SIZE;
    }

    // object size is larger than supported maximum.
    if object_size > MAX_MULTIPART_PUT_OBJECT_SIZE {
        return Err(anyhow::anyhow!("entity too large"));
    }

    let configured_part_size = MIN_PART_SIZE;
    // Use floats for part size for all calculations to avoid
    // overflows during float64 to int64 conversions.
    let mut part_size_flt = (object_size / MAX_PARTS_COUNT) as f64;
    part_size_flt = (part_size_flt / (configured_part_size as f64)).ceil() * (configured_part_size as f64);

    // Part size.
    let part_size = part_size_flt as i64;
    if part_size == 0 {
        return Ok(MIN_PART_SIZE);
    }
    Ok(part_size)
}

impl WarmBackendRemote {
    // embedded warmBackendS3 delegation
    pub(crate) fn to_object_error(&self, err: Option<anyhow::Error>, parameters: &[&str]) -> Option<anyhow::Error> {
        self.warm_backend_s3.to_object_error(err, parameters)
    }

    pub(crate) fn get_dest(&self, object: &str) -> String {
        self.warm_backend_s3.get_dest(object)
    }
}

#[async_trait]
impl WarmBackend for WarmBackendRemote {
    async fn put_with_meta(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let part_size = optimal_part_size(length)?;
        let res = self.warm_backend_s3.client.put_object(&GLOBAL_CONTEXT, s3lite_s3client::ObjectUpload::new(&self.warm_backend_s3.bucket, &self.get_dest(object), reader, length), s3c::PutObjectOptions {
            storage_class: self.warm_backend_s3.storage_class.clone(),
            part_size: part_size as u64,
            disable_content_sha256: true,
            user_metadata: metadata,
            ..Default::default()
        }).await;
        match res {
            Ok(res) => Ok(RemoteVersionID(res.version_id)),
            Err(error) => Err(self.to_object_error(Some(error), &[object]).unwrap()),
        }
    }

    async fn put(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    // promoted from embedded warmBackendS3
    async fn get_value(&self, object: &str, rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        self.warm_backend_s3.get_value(object, rv, options).await
    }

    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()> {
        self.warm_backend_s3.remove_entries(object, rv).await
    }

    async fn in_use(&self) -> Result<bool> {
        self.warm_backend_s3.in_use().await
    }
}

pub(crate) fn new_warm_backend_srv(replication: &ReplState, conf: admin_types::TierSrv, tier: &str) -> Result<WarmBackendRemote> {
    // Validation of credentials
    if conf.access_key.is_empty() || conf.secret_key.is_empty() {
        return Err(anyhow::anyhow!("both access and secret keys are required"));
    }

    if conf.bucket.is_empty() {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    let endpoint = url::Url::parse(&conf.endpoint)?;

    let creds = credentials::new_static_v4(&conf.access_key, &conf.secret_key, "");
    let opts = s3c::Options {
        creds: creds,
        secure: endpoint.scheme() == "https",
        transport: replication.remote_target_transport.clone(),
        trailing_headers: true,
        max_retries: s3c::NO_RETRIES,
        ..Default::default()
    };
    let host = endpoint.host_str().unwrap_or("");
    let host = endpoint.port().map_or_else(|| host.to_string(), |port| format!("{host}:{port}"));
    let client = s3c::new(&host, opts)?;
    client.set_app_info(&format!("minio-tier-{tier}"), RELEASE_TAG);

    let core = s3c::Core { client: client.clone() };
    Ok(WarmBackendRemote {
        warm_backend_s3: WarmBackendS3 {
            client,
            core,
            bucket: conf.bucket.clone(),
            prefix: conf.prefix.trim_end_matches(SLASH_PATH_SEPARATOR).to_string(),
            storage_class: String::new(),
        },
    })
}
