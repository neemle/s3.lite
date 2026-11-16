//! PORT OF go-src/cmd/warm-backend-s3.lite.go (136 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::madmin;
use crate::s3_client as s3c;
use crate::s3_client::pkg::credentials;

pub struct warmBackendRemote {
    pub warmBackendS3: warmBackendS3,
}

// var _ WarmBackend = (*warmBackendRemote)(nil)

pub const maxMultipartPutObjectSize: i64 = 1024 * 1024 * 1024 * 1024 * 5;
pub const maxPartsCount: i64 = 10000;
pub const maxPartSize: i64 = 1024 * 1024 * 1024 * 5;
pub const minPartSize: i64 = 1024 * 1024 * 128; // chosen by us to be optimal for HDDs

/// optimalPartInfo - calculate the optimal part info for a given
/// object size.
///
/// NOTE: Assumption here is that for any object to be uploaded to any S3 compatible
/// object storage it will have the following parameters as constants.
///
///	maxPartsCount - 10000
///	maxMultipartPutObjectSize - 5TiB
pub fn optimalPartSize(objectSize: i64) -> Result<i64> {
    let mut objectSize = objectSize;
    // object size is '-1' set it to 5TiB.
    if objectSize == -1 {
        objectSize = maxMultipartPutObjectSize;
    }

    // object size is larger than supported maximum.
    if objectSize > maxMultipartPutObjectSize {
        return Err(anyhow::anyhow!("entity too large"));
    }

    let configuredPartSize = minPartSize;
    // Use floats for part size for all calculations to avoid
    // overflows during float64 to int64 conversions.
    let mut partSizeFlt = (objectSize / maxPartsCount) as f64;
    partSizeFlt = (partSizeFlt / (configuredPartSize as f64)).ceil() * (configuredPartSize as f64);

    // Part size.
    let partSize = partSizeFlt as i64;
    if partSize == 0 {
        return Ok(minPartSize);
    }
    Ok(partSize)
}

impl warmBackendRemote {
    // embedded warmBackendS3 delegation
    pub fn ToObjectError(&self, err: Option<anyhow::Error>, params: &[&str]) -> Option<anyhow::Error> {
        self.warmBackendS3.ToObjectError(err, params)
    }

    pub fn getDest(&self, object: &str) -> String {
        self.warmBackendS3.getDest(object)
    }
}

#[async_trait]
impl WarmBackend for warmBackendRemote {
    async fn PutWithMeta(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        let m = self;
        let partSize = optimalPartSize(length)?;
        let res = m.warmBackendS3.client.PutObject(&GlobalContext, &m.warmBackendS3.Bucket, &m.getDest(object), r, length, s3c::PutObjectOptions {
            StorageClass: m.warmBackendS3.StorageClass.clone(),
            PartSize: partSize as u64,
            DisableContentSha256: true,
            UserMetadata: meta,
            ..Default::default()
        }).await;
        match res {
            Ok(res) => Ok(remoteVersionID(res.VersionID)),
            Err(err) => Err(m.ToObjectError(Some(err), &[object]).unwrap()),
        }
    }

    async fn Put(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.PutWithMeta(object, r, length, HashMap::new()).await
    }

    // promoted from embedded warmBackendS3
    async fn Get(&self, object: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        self.warmBackendS3.Get(object, rv, opts).await
    }

    async fn Remove(&self, object: &str, rv: remoteVersionID) -> Result<()> {
        self.warmBackendS3.Remove(object, rv).await
    }

    async fn InUse(&self) -> Result<bool> {
        self.warmBackendS3.InUse().await
    }
}

pub fn newWarmBackendSrv(conf: madmin::TierSrv, tier: &str) -> Result<warmBackendRemote> {
    // Validation of credentials
    if conf.AccessKey == "" || conf.SecretKey == "" {
        return Err(anyhow::anyhow!("both access and secret keys are required"));
    }

    if conf.Bucket == "" {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    let u = url::Url::parse(&conf.Endpoint)?;

    let creds = credentials::NewStaticV4(&conf.AccessKey, &conf.SecretKey, "");
    let opts = s3c::Options {
        Creds: creds,
        Secure: u.scheme() == "https",
        Transport: app().repl.remote_target_transport.clone(),
        TrailingHeaders: true,
        MaxRetries: s3c::NoRetries,
        ..Default::default()
    };
    let host = match u.port() {
        Some(p) => format!("{}:{}", u.host_str().unwrap_or(""), p),
        None => u.host_str().unwrap_or("").to_string(),
    };
    let client = s3c::New(&host, opts)?;
    client.SetAppInfo(&format!("minio-tier-{}", tier), &ReleaseTag.to_string());

    let core = s3c::Core { Client: client.clone() };
    Ok(warmBackendRemote {
        warmBackendS3: warmBackendS3 {
            client: client,
            core: core,
            Bucket: conf.Bucket.clone(),
            Prefix: conf.Prefix.trim_end_matches(slashSeparator).to_string(),
            StorageClass: String::new(),
        },
    })
}
