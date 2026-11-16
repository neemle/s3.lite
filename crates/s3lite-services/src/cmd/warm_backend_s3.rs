//! PORT OF go-src/cmd/warm-backend-s3.go (182 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::madmin;
use crate::s3_client;
use crate::s3_client::pkg::credentials;
use crate::vendor::net_http as nethttp;

pub struct warmBackendS3 {
    pub client: s3_client::Client,
    pub core: s3_client::Core,
    pub Bucket: String,
    pub Prefix: String,
    pub StorageClass: String,
}

impl warmBackendS3 {
    pub fn ToObjectError(&self, err: Option<anyhow::Error>, params: &[&str]) -> Option<anyhow::Error> {
        let mut object = "";
        if params.len() >= 1 {
            object = params[0];
        }

        err.map(|e| ErrorRespToObjectError(e, &[&self.Bucket, &self.getDest(object)]))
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
impl WarmBackend for warmBackendS3 {
    async fn PutWithMeta(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        let res = self.client.PutObject(&GlobalContext, &self.Bucket, &self.getDest(object), r, length, s3_client::PutObjectOptions {
            SendContentMd5: true,
            StorageClass: self.StorageClass.clone(),
            UserMetadata: meta,
            ..Default::default()
        }).await;
        match res {
            Ok(res) => Ok(remoteVersionID(res.VersionID)),
            Err(err) => Err(self.ToObjectError(Some(err), &[object]).unwrap()),
        }
    }

    async fn Put(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.PutWithMeta(object, r, length, HashMap::new()).await
    }

    async fn Get(&self, object: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        let mut gopts = s3_client::GetObjectOptions::default();

        if rv.0 != "" {
            gopts.VersionID = rv.0.clone();
        }
        if opts.startOffset >= 0 && opts.length > 0 {
            if let Err(err) = gopts.SetRange(opts.startOffset, opts.startOffset + opts.length - 1) {
                return Err(self.ToObjectError(Some(err), &[object]).unwrap());
            }
        }
        let c = s3_client::Core { Client: self.client.clone() };
        // Important to use core primitives here to pass range get options as is.
        match c.GetObject(&GlobalContext, &self.Bucket, &self.getDest(object), gopts).await {
            Ok((r, _, _)) => Ok(Box::new(r)),
            Err(err) => Err(self.ToObjectError(Some(err), &[object]).unwrap()),
        }
    }

    async fn Remove(&self, object: &str, rv: remoteVersionID) -> Result<()> {
        let mut ropts = s3_client::RemoveObjectOptions::default();
        if rv.0 != "" {
            ropts.VersionID = rv.0.clone();
        }
        let err = self.client.RemoveObject(&GlobalContext, &self.Bucket, &self.getDest(object), ropts).await.err();
        match self.ToObjectError(err, &[object]) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn InUse(&self) -> Result<bool> {
        let result = match self.core.ListObjectsV2(&self.Bucket, &self.Prefix, "", "", slashSeparator, 1).await {
            Ok(r) => r,
            Err(err) => return Err(self.ToObjectError(Some(err), &[]).unwrap()),
        };
        Ok(result.CommonPrefixes.len() > 0 || result.Contents.len() > 0)
    }
}

pub fn newWarmBackendS3(conf: madmin::TierS3, tier: &str) -> Result<warmBackendS3> {
    let u = url::Url::parse(&conf.Endpoint)?;

    // Validation code
    if conf.AWSRoleWebIdentityTokenFile == "" && conf.AWSRoleARN != "" || conf.AWSRoleWebIdentityTokenFile != "" && conf.AWSRoleARN == "" {
        return Err(anyhow::anyhow!("both the token file and the role ARN are required"));
    } else if conf.AccessKey == "" && conf.SecretKey != "" || conf.AccessKey != "" && conf.SecretKey == "" {
        return Err(anyhow::anyhow!("both the access and secret keys are required"));
    } else if conf.AWSRole && (conf.AWSRoleWebIdentityTokenFile != "" || conf.AWSRoleARN != "" || conf.AccessKey != "" || conf.SecretKey != "") {
        return Err(anyhow::anyhow!("AWS Role cannot be activated with static credentials or the web identity token file"));
    } else if conf.Bucket == "" {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    // Credentials initialization
    let creds: credentials::Credentials;
    if conf.AWSRole {
        creds = credentials::New(Box::new(credentials::IAM {
            Client: nethttp::Client {
                // TODO(port): Go uses NewHTTPTransport() (custom DNS/TLS); xhttp::Transport is not a net_http::RoundTripper yet.
                Transport: Some(nethttp::DefaultTransport.clone() as Arc<dyn nethttp::RoundTripper>), ..Default::default()
            },
            ..Default::default()
        }));
    } else if conf.AWSRoleWebIdentityTokenFile != "" && conf.AWSRoleARN != "" {
        let mut sessionName = conf.AWSRoleSessionName.clone();
        if sessionName == "" {
            // RoleSessionName has a limited set of characters (https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html)
            sessionName = "minio-tier-".to_string() + &mustGetUUID();
        }
        let s3WebIdentityIAM = credentials::IAM {
            Client: nethttp::Client {
                // TODO(port): Go uses NewHTTPTransport() (custom DNS/TLS); xhttp::Transport is not a net_http::RoundTripper yet.
                Transport: Some(nethttp::DefaultTransport.clone() as Arc<dyn nethttp::RoundTripper>), ..Default::default()
            },
            EKSIdentity: credentials::EKSIdentity {
                TokenFile: conf.AWSRoleWebIdentityTokenFile.clone(),
                RoleARN: conf.AWSRoleARN.clone(),
                RoleSessionName: sessionName,
            },
            ..Default::default()
        };
        creds = credentials::New(Box::new(s3WebIdentityIAM));
    } else if conf.AccessKey != "" && conf.SecretKey != "" {
        creds = credentials::NewStaticV4(&conf.AccessKey, &conf.SecretKey, "");
    } else {
        return Err(anyhow::anyhow!("insufficient parameters for S3 backend authentication"));
    }
    let opts = s3_client::Options {
        Creds: creds,
        Secure: u.scheme() == "https",
        Transport: app().repl.remote_target_transport.clone(),
        Region: conf.Region.clone(),
        ..Default::default()
    };
    let host = match u.port() {
        Some(p) => format!("{}:{}", u.host_str().unwrap_or(""), p),
        None => u.host_str().unwrap_or("").to_string(),
    };
    let client = s3_client::New(&host, opts)?;
    client.SetAppInfo(&format!("s3-tier-{}", tier), &ReleaseTag.to_string());

    let core = s3_client::Core { Client: client.clone() };
    Ok(warmBackendS3 {
        client: client,
        core: core,
        Bucket: conf.Bucket.clone(),
        Prefix: conf.Prefix.trim_end_matches(slashSeparator).to_string(),
        StorageClass: conf.StorageClass.clone(),
    })
}
