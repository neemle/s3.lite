//! PORT OF go-src/cmd/warm-backend-gcs.go (229 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::madmin;
use crate::vendor::storage;
use crate::vendor::storage::googleapi;
use crate::vendor::storage::iterator;
use crate::vendor::storage::option;
use crate::internal::ioutil as xioutil;

pub struct warmBackendGCS {
    pub client: storage::Client,
    pub Bucket: String,
    pub Prefix: String,
    pub StorageClass: String,
}

impl warmBackendGCS {
    pub fn getDest(&self, object: &str) -> String {
        let mut destObj = object.to_string();
        if self.Prefix != "" {
            destObj = format!("{}/{}", self.Prefix, object);
        }
        destObj
    }
}

#[async_trait]
impl WarmBackend for warmBackendGCS {
    async fn PutWithMeta(&self, key: &str, data: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        let mut data = data;
        let object = self.client.Bucket(&self.Bucket).Object(&self.getDest(key));
        let mut w = object.NewWriter();
        if self.StorageClass != "" {
            w.StorageClass = self.StorageClass.clone();
        }
        w.Metadata = meta;
        if let Err(err) = tokio::io::copy(&mut data, &mut w).await {
            return Err(gcsToObjectError(Some(anyhow::Error::from(err)), &[&self.Bucket, key]).unwrap());
        }

        w.Close().await?;
        Ok(remoteVersionID(String::new()))
    }

    // FIXME: add support for remote version ID in GCS remote tier and remove this.
    // Currently it's a no-op.
    async fn Put(&self, key: &str, data: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.PutWithMeta(key, data, length, HashMap::new()).await
    }

    async fn Get(&self, key: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        // GCS storage decompresses a gzipped object by default and returns the data.
        // Refer to https://cloud.google.com/storage/docs/transcoding#decompressive_transcoding
        // Need to set `Accept-Encoding` header to `gzip` when issuing a GetObject call, to be able
        // to download the object in compressed state.
        // Calling ReadCompressed with true accomplishes that.
        let object = self.client.Bucket(&self.Bucket).Object(&self.getDest(key)).ReadCompressed(true);

        match object.NewRangeReader(opts.startOffset, opts.length).await {
            Ok(r) => Ok(Box::new(r)),
            Err(err) => Err(gcsToObjectError(Some(err), &[&self.Bucket, key]).unwrap()),
        }
    }

    async fn Remove(&self, key: &str, rv: remoteVersionID) -> Result<()> {
        let err = self.client.Bucket(&self.Bucket).Object(&self.getDest(key)).Delete().await.err();
        match gcsToObjectError(err, &[&self.Bucket, key]) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn InUse(&self) -> Result<bool> {
        let it = self.client.Bucket(&self.Bucket).Objects(storage::Query {
            Delimiter: "/".to_string(),
            Prefix: self.Prefix.clone(),
            Versions: false,
            ..Default::default()
        });
        let mut pager = iterator::NewPager(it, 1, "");
        let mut gcsObjects: Vec<storage::ObjectAttrs> = Vec::new();
        if let Err(err) = pager.NextPage(&mut gcsObjects).await {
            return Err(gcsToObjectError(Some(err), &[&self.Bucket, &self.Prefix]).unwrap());
        }
        if gcsObjects.len() > 0 {
            return Ok(true);
        }
        Ok(false)
    }
}

pub async fn newWarmBackendGCS(conf: madmin::TierGCS, tier: &str) -> Result<warmBackendGCS> {
    // Validation code
    if conf.Creds == "" {
        return Err(anyhow::anyhow!("empty credentials unsupported"));
    }

    if conf.Bucket == "" {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    let credsJSON = conf.GetCredentialJSON()?;

    let client = storage::NewClient(vec![
        option::WithCredentialsJSON(credsJSON),
        option::WithScopes(storage::ScopeReadWrite),
        option::WithUserAgent(format!("gcs-tier-{}", tier) + SlashSeparator + &ReleaseTag.to_string()),
    ]).await?;
    Ok(warmBackendGCS { client: client, Bucket: conf.Bucket.clone(), Prefix: conf.Prefix.clone(), StorageClass: conf.StorageClass.clone() })
}

/// Convert GCS errors to s3.lite object layer errors.
pub fn gcsToObjectError(err: Option<anyhow::Error>, params: &[&str]) -> Option<anyhow::Error> {
    let mut err = match err {
        None => return None,
        Some(e) => e,
    };

    let mut bucket = "";
    let mut object = "";
    let mut uploadID = "";
    if params.len() >= 1 {
        bucket = params[0];
    }
    if params.len() == 2 {
        object = params[1];
    }
    if params.len() == 3 {
        uploadID = params[2];
    }

    // in some cases just a plain error is being returned
    match err.to_string().as_str() {
        "storage: bucket doesn't exist" => {
            err = anyhow::Error::new(BucketNotFound {
                Bucket: bucket.to_string(),
                ..Default::default()
            });
            return Some(err);
        }
        "storage: object doesn't exist" => {
            if uploadID != "" {
                err = anyhow::Error::new(InvalidUploadID {
                    UploadID: uploadID.to_string(),
                    ..Default::default()
                });
            } else {
                err = anyhow::Error::new(ObjectNotFound {
                    Bucket: bucket.to_string(),
                    Object: object.to_string(),
                    ..Default::default()
                });
            }
            return Some(err);
        }
        _ => {}
    }

    let googleAPIErr = match s3lite_errkit::find::<_, googleapi::Error>(&err) {
        Some(e) => e,
        None => {
            // We don't interpret non s3.lite errors. As s3.lite errors will
            // have StatusCode to help to convert to object errors.
            return Some(err);
        }
    };

    if googleAPIErr.Errors.len() == 0 {
        return Some(err);
    }

    let reason = googleAPIErr.Errors[0].Reason.clone();
    let message = googleAPIErr.Errors[0].Message.clone();

    match reason.as_str() {
        // "required": Anonymous users does not have storage.xyz access to project 123.
        "required" | "keyInvalid" | "forbidden" => {
            err = anyhow::Error::new(PrefixAccessDenied {
                Bucket: bucket.to_string(),
                Object: object.to_string(),
                ..Default::default()
            });
        }
        "invalid" => {
            err = anyhow::Error::new(BucketNameInvalid {
                Bucket: bucket.to_string(),
                ..Default::default()
            });
        }
        "notFound" => {
            if object != "" {
                err = anyhow::Error::new(ObjectNotFound {
                    Bucket: bucket.to_string(),
                    Object: object.to_string(),
                    ..Default::default()
                });
            } else {
                err = anyhow::Error::new(BucketNotFound { Bucket: bucket.to_string(), ..Default::default() });
            }
        }
        "conflict" => {
            if message == "You already own this bucket. Please select another name." {
                err = anyhow::Error::new(BucketAlreadyOwnedByYou { Bucket: bucket.to_string(), ..Default::default() });
            } else if message == "Sorry, that name is not available. Please try a different one." {
                err = anyhow::Error::new(BucketAlreadyExists { Bucket: bucket.to_string(), ..Default::default() });
            } else {
                err = anyhow::Error::new(BucketNotEmpty { Bucket: bucket.to_string(), ..Default::default() });
            }
        }
        _ => {}
    }

    Some(err)
}
