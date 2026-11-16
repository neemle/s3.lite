//! PORT OF go-src/cmd/warm-backend-azure.go (249 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::madmin;
use crate::vendor::azblob::azcore;
use crate::vendor::azblob::azcore::to;
use crate::vendor::azblob::azidentity;
use crate::vendor::azblob;
use crate::vendor::azblob::blob;

pub struct warmBackendAzure {
    pub clnt: azblob::Client,
    pub Bucket: String,
    pub Prefix: String,
    pub StorageClass: String,
}

impl warmBackendAzure {
    pub fn tier(&self) -> Option<blob::AccessTier> {
        if self.StorageClass == "" {
            return None;
        }
        for t in blob::PossibleAccessTierValues() {
            if self.StorageClass.eq_ignore_ascii_case(&t.to_string()) {
                return Some(t);
            }
        }
        None
    }

    pub fn getDest(&self, object: &str) -> String {
        let mut destObj = object.to_string();
        if self.Prefix != "" {
            destObj = format!("{}/{}", self.Prefix, object);
        }
        destObj
    }
}

#[async_trait]
impl WarmBackend for warmBackendAzure {
    async fn PutWithMeta(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        let mut azMeta: HashMap<String, Option<String>> = HashMap::new();
        for (k, v) in meta.iter() {
            azMeta.insert(k.clone(), Some(to::Ptr(v.clone())));
        }
        // TODO(port): azblob UploadStream with io.LimitReader(r, length)
        let resp = match self.clnt.UploadStream(&self.Bucket, &self.getDest(object), tokio::io::AsyncReadExt::take(r, length as u64), azblob::UploadStreamOptions {
            Concurrency: 4,
            AccessTier: self.tier(), // set tier if specified
            Metadata: azMeta,
        }).await {
            Ok(resp) => resp,
            Err(err) => return Err(azureToObjectError(Some(err), &[&self.Bucket, &self.getDest(object)]).unwrap()),
        };
        let mut vid = String::new();
        if let Some(v) = &resp.VersionID {
            vid = v.clone();
        }
        Ok(remoteVersionID(vid))
    }

    async fn Put(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.PutWithMeta(object, r, length, HashMap::new()).await
    }

    async fn Get(&self, object: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        if opts.startOffset < 0 {
            return Err(anyhow::Error::new(InvalidRange::default()));
        }
        let resp = match self.clnt.DownloadStream(&self.Bucket, &self.getDest(object), azblob::DownloadStreamOptions {
            Range: blob::HTTPRange { Offset: opts.startOffset, Count: opts.length },
        }).await {
            Ok(resp) => resp,
            Err(err) => return Err(azureToObjectError(Some(err), &[&self.Bucket, &self.getDest(object)]).unwrap()),
        };

        Ok(resp.Body)
    }

    async fn Remove(&self, object: &str, rv: remoteVersionID) -> Result<()> {
        let res = self.clnt.DeleteBlob(&self.Bucket, &self.getDest(object), azblob::DeleteBlobOptions::default()).await;
        match azureToObjectError(res.err(), &[&self.Bucket, &self.getDest(object)]) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn InUse(&self) -> Result<bool> {
        let maxResults: i32 = 1;
        let mut pager = self.clnt.NewListBlobsFlatPager(&self.Bucket, azblob::ListBlobsFlatOptions {
            Prefix: Some(self.Prefix.clone()),
            MaxResults: Some(maxResults),
        });
        if !pager.More() {
            return Ok(false);
        }

        let resp = match pager.NextPage().await {
            Ok(resp) => resp,
            Err(err) => {
                if err.to_string().contains("no more pages") {
                    return Ok(false);
                }
                return Err(azureToObjectError(Some(err), &[&self.Bucket, &self.Prefix]).unwrap());
            }
        };

        Ok(resp.Segment.BlobItems.len() > 0)
    }
}

#[derive(Clone, Default)]
pub struct azureConf {
    pub TierAzure: madmin::TierAzure,
}

impl azureConf {
    pub fn Validate(&self) -> Result<()> {
        let conf = &self.TierAzure;
        if conf.AccountName == "" {
            return Err(anyhow::anyhow!("the account name is required"));
        } else if conf.AccountKey != "" && (conf.SPAuth.TenantID != "" || conf.SPAuth.ClientID != "" || conf.SPAuth.ClientSecret != "") {
            return Err(anyhow::anyhow!("multiple authentication mechanisms are provided"));
        } else if conf.AccountKey == "" && (conf.SPAuth.TenantID == "" || conf.SPAuth.ClientID == "" || conf.SPAuth.ClientSecret == "") {
            return Err(anyhow::anyhow!("no authentication mechanism was provided"));
        }

        if conf.Bucket == "" {
            return Err(anyhow::anyhow!("no bucket name was provided"));
        }

        Ok(())
    }

    pub fn NewClient(&self) -> Result<azblob::Client> {
        let conf = &self.TierAzure;
        self.Validate()?;

        let mut ep = conf.Endpoint.clone();
        if ep == "" {
            ep = format!("https://{}.blob.core.windows.net", conf.AccountName);
        }

        if conf.IsSPEnabled() {
            let credential = azidentity::NewClientSecretCredential(&conf.SPAuth.TenantID, &conf.SPAuth.ClientID, &conf.SPAuth.ClientSecret, azidentity::ClientSecretCredentialOptions::default())?;
            return azblob::NewClient(&ep, credential, azblob::ClientOptions::default());
        }
        let credential = azblob::NewSharedKeyCredential(&conf.AccountName, &conf.AccountKey)?;
        azblob::NewClientWithSharedKeyCredential(&ep, credential, azblob::ClientOptions::default())
    }
}

pub fn newWarmBackendAzure(conf: madmin::TierAzure, _: &str) -> Result<warmBackendAzure> {
    let clnt = azureConf { TierAzure: conf.clone() }.NewClient()?;

    Ok(warmBackendAzure {
        clnt: clnt,
        Bucket: conf.Bucket.clone(),
        Prefix: conf.Prefix.trim_end_matches(slashSeparator).to_string(),
        StorageClass: conf.StorageClass.clone(),
    })
}

/// Convert azure errors to s3.lite object layer errors.
pub fn azureToObjectError(err: Option<anyhow::Error>, params: &[&str]) -> Option<anyhow::Error> {
    let err = match err {
        None => return None,
        Some(e) => e,
    };

    let mut bucket = "";
    let mut object = "";
    if params.len() >= 1 {
        bucket = params[0];
    }
    if params.len() == 2 {
        object = params[1];
    }

    let azureErr = match s3lite_errkit::find::<_, azcore::ResponseError>(&err) {
        Some(e) => e,
        None => {
            // We don't interpret non Azure errors. As azure errors will
            // have StatusCode to help to convert to object errors.
            return Some(err);
        }
    };

    let serviceCode = azureErr.ErrorCode.clone();
    let statusCode = azureErr.StatusCode;

    Some(azureCodesToObjectError(err, &serviceCode, statusCode, bucket, object))
}

pub fn azureCodesToObjectError(err: anyhow::Error, serviceCode: &str, statusCode: i32, bucket: &str, object: &str) -> anyhow::Error {
    let mut err = err;
    match serviceCode {
        "ContainerNotFound" | "ContainerBeingDeleted" => {
            err = anyhow::Error::new(BucketNotFound { Bucket: bucket.to_string(), ..Default::default() });
        }
        "ContainerAlreadyExists" => {
            err = anyhow::Error::new(BucketExists { Bucket: bucket.to_string(), ..Default::default() });
        }
        "InvalidResourceName" => {
            err = anyhow::Error::new(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() });
        }
        "RequestBodyTooLarge" => {
            err = anyhow::Error::new(PartTooBig::default());
        }
        "InvalidMetadata" => {
            err = anyhow::Error::new(UnsupportedMetadata::default());
        }
        "BlobAccessTierNotSupportedForAccountType" => {
            err = anyhow::Error::new(NotImplemented::default());
        }
        "OutOfRangeInput" => {
            err = anyhow::Error::new(ObjectNameInvalid {
                Bucket: bucket.to_string(),
                Object: object.to_string(),
                ..Default::default()
            });
        }
        _ => {
            match statusCode {
                404 /* http.StatusNotFound */ => {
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
                400 /* http.StatusBadRequest */ => {
                    err = anyhow::Error::new(BucketNameInvalid { Bucket: bucket.to_string(), ..Default::default() });
                }
                _ => {}
            }
        }
    }
    err
}
