//! PORT OF go-src/cmd/warm-backend-s3.go (182 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::admin_types;
use crate::s3_client;
use crate::s3_client::pkg::credentials;

pub struct WarmBackendS3 {
    pub client: s3_client::Client,
    pub core: s3_client::Core,
    pub bucket: String,
    pub prefix: String,
    pub storage_class: String,
}

impl WarmBackendS3 {
    pub(crate) fn to_object_error(&self, err: Option<anyhow::Error>, parameters: &[&str]) -> Option<anyhow::Error> {
        let mut object = "";
        if !parameters.is_empty() {
            object = parameters[0];
        }

        err.map(|e| error_resp_to_object_error(e, &[&self.bucket, &self.get_dest(object)]))
    }

    pub(crate) fn get_dest(&self, object: &str) -> String {
        let mut dest_obj = object.to_string();
        if !self.prefix.is_empty() {
            dest_obj = format!("{}/{}", self.prefix, object);
        }
        dest_obj
    }
}

#[async_trait]
impl WarmBackend for WarmBackendS3 {
    async fn put_with_meta(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let res = self.client.put_object(&GLOBAL_CONTEXT, &self.bucket, &self.get_dest(object), r, length, s3_client::PutObjectOptions {
            send_content_md5: true,
            storage_class: self.storage_class.clone(),
            user_metadata: metadata,
            ..Default::default()
        }).await;
        match res {
            Ok(res) => Ok(RemoteVersionID(res.version_id)),
            Err(error) => Err(self.to_object_error(Some(error), &[object]).unwrap()),
        }
    }

    async fn put(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, r, length, HashMap::new()).await
    }

    async fn get_value(&self, object: &str, rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        let mut gopts = s3_client::GetObjectOptions::default();

        if !rv.0.is_empty() {
            gopts.version_id = rv.0.clone();
        }
        if options.start_offset >= 0 && options.length > 0
            && let Err(error) = gopts.set_range(options.start_offset, options.start_offset + options.length - 1) {
                return Err(self.to_object_error(Some(error), &[object]).unwrap());
            }
        let c = s3_client::Core { client: self.client.clone() };
        // Important to use core primitives here to pass range get options as is.
        match c.get_object(&GLOBAL_CONTEXT, &self.bucket, &self.get_dest(object), gopts).await {
            Ok((r, _, _)) => Ok(Box::new(r)),
            Err(error) => Err(self.to_object_error(Some(error), &[object]).unwrap()),
        }
    }

    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()> {
        let mut ropts = s3_client::RemoveObjectOptions::default();
        if !rv.0.is_empty() {
            ropts.version_id = rv.0.clone();
        }
        let error = self.client.remove_object(&GLOBAL_CONTEXT, &self.bucket, &self.get_dest(object), ropts).await.err();
        self.to_object_error(error, &[object]).map_or(Ok(()), Err)
    }

    async fn in_use(&self) -> Result<bool> {
        let result = match self.core.list_objects_v2(&self.bucket, &self.prefix, "", "", SLASH_PATH_SEPARATOR, 1).await {
            Ok(r) => r,
            Err(error) => return Err(self.to_object_error(Some(error), &[]).unwrap()),
        };
        Ok(!result.common_prefixes.is_empty() || !result.contents.is_empty())
    }
}

pub(crate) fn new_warm_backend_s3(replication: &ReplState, conf: admin_types::TierS3, tier: &str) -> Result<WarmBackendS3> {
    let u = url::Url::parse(&conf.endpoint)?;

    // Validation code
    if conf.aws_role_web_identity_token_file.is_empty() && !conf.aws_role_arn.is_empty() || !conf.aws_role_web_identity_token_file.is_empty() && conf.aws_role_arn.is_empty() {
        return Err(anyhow::anyhow!("both the token file and the role ARN are required"));
    } else if conf.access_key.is_empty() && !conf.secret_key.is_empty() || !conf.access_key.is_empty() && conf.secret_key.is_empty() {
        return Err(anyhow::anyhow!("both the access and secret keys are required"));
    } else if conf.aws_role && (!conf.aws_role_web_identity_token_file.is_empty() || !conf.aws_role_arn.is_empty() || !conf.access_key.is_empty() || !conf.secret_key.is_empty()) {
        return Err(anyhow::anyhow!("AWS Role cannot be activated with static credentials or the web identity token file"));
    } else if conf.bucket.is_empty() {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    // Credentials initialization
    let creds: credentials::Credentials = if conf.aws_role {
        credentials::new(Box::new(credentials::IAM {
            client: (),
            ..Default::default()
        }))
    } else if !conf.aws_role_web_identity_token_file.is_empty() && !conf.aws_role_arn.is_empty() {
        let mut session_name = conf.aws_role_session_name.clone();
        if session_name.is_empty() {
            // RoleSessionName has a limited set of characters (https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html)
            session_name = "minio-tier-".to_string() + &must_get_uuid();
        }
        let s3_web_identity_iam = credentials::IAM {
            client: (),
            eks_identity: credentials::EKSIdentity {
                token_file: conf.aws_role_web_identity_token_file.clone(),
                role_arn: conf.aws_role_arn.clone(),
                role_session_name: session_name,
            },
            ..Default::default()
        };
        credentials::new(Box::new(s3_web_identity_iam))
    } else if !conf.access_key.is_empty() && !conf.secret_key.is_empty() {
        credentials::new_static_v4(&conf.access_key, &conf.secret_key, "")
    } else {
        return Err(anyhow::anyhow!("insufficient parameters for S3 backend authentication"));
    };
    let opts = s3_client::Options {
        creds: creds,
        secure: u.scheme() == "https",
        transport: replication.remote_target_transport.clone(),
        region: conf.region.clone(),
        ..Default::default()
    };
    let host = u.host_str().unwrap_or("");
    let host = u.port().map_or_else(|| host.to_string(), |p| format!("{host}:{p}"));
    let client = s3_client::new(&host, opts)?;
    client.set_app_info(&format!("s3-tier-{tier}"), RELEASE_TAG);

    let core = s3_client::Core { client: client.clone() };
    Ok(WarmBackendS3 {
        client,
        core,
        bucket: conf.bucket.clone(),
        prefix: conf.prefix.trim_end_matches(SLASH_PATH_SEPARATOR).to_string(),
        storage_class: conf.storage_class.clone(),
    })
}
