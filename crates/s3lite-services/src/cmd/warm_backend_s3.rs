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

        err.map(|error| error_resp_to_object_error(error, &[&self.bucket, &self.get_dest(object)]))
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
    async fn put_with_meta(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let res = self.client.put_object(&GLOBAL_CONTEXT, s3lite_s3client::ObjectUpload::new(&self.bucket, &self.get_dest(object), reader, length), s3_client::PutObjectOptions {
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

    async fn put(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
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
        let core = s3_client::Core { client: self.client.clone() };
        // Important to use core primitives here to pass range get options as is.
        match core.get_object(&GLOBAL_CONTEXT, &self.bucket, &self.get_dest(object), gopts).await {
            Ok((reader, _, _)) => Ok(Box::new(reader)),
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
        let result = match self.core.list_objects_v2(&self.bucket, s3lite_s3client::ListV2Args { prefix: &self.prefix, start_after: "", continuation_token: "", delimiter: SLASH_PATH_SEPARATOR, max_keys: 1 }).await {
            Ok(listing) => listing,
            Err(error) => return Err(self.to_object_error(Some(error), &[]).unwrap()),
        };
        Ok(!result.common_prefixes.is_empty() || !result.contents.is_empty())
    }
}

/// Checks that the credentials of an S3 tier are given consistently.
fn validate_s3_tier_credentials(conf: &admin_types::TierS3) -> Result<()> {
    let has_token_file = !conf.aws_role_web_identity_token_file.is_empty();
    let has_role_arn = !conf.aws_role_arn.is_empty();
    let has_access_key = !conf.access_key.is_empty();
    let has_secret_key = !conf.secret_key.is_empty();
    if has_token_file != has_role_arn {
        return Err(anyhow::anyhow!("both the token file and the role ARN are required"));
    } else if has_access_key != has_secret_key {
        return Err(anyhow::anyhow!("both the access and secret keys are required"));
    } else if conf.aws_role && (has_token_file || has_role_arn || has_access_key || has_secret_key) {
        return Err(anyhow::anyhow!("AWS Role cannot be activated with static credentials or the web identity token file"));
    } else if conf.bucket.is_empty() {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }
    Ok(())
}

/// The credentials of an S3 tier: the role of the host, the web identity of a token file, or the static keys.
fn s3_tier_credentials(conf: &admin_types::TierS3) -> Result<credentials::Credentials> {
    if conf.aws_role {
        return Ok(credentials::new(Box::new(credentials::IAM { client: (), ..Default::default() })));
    }
    if !conf.aws_role_web_identity_token_file.is_empty() && !conf.aws_role_arn.is_empty() {
        let mut session_name = conf.aws_role_session_name.clone();
        if session_name.is_empty() {
            // RoleSessionName has a limited set of characters (https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html)
            session_name = "minio-tier-".to_string() + &must_get_uuid();
        }
        let web_identity = credentials::IAM {
            client: (),
            eks_identity: credentials::EKSIdentity {
                token_file: conf.aws_role_web_identity_token_file.clone(),
                role_arn: conf.aws_role_arn.clone(),
                role_session_name: session_name,
            },
            ..Default::default()
        };
        return Ok(credentials::new(Box::new(web_identity)));
    }
    if !conf.access_key.is_empty() && !conf.secret_key.is_empty() {
        return Ok(credentials::new_static_v4(&conf.access_key, &conf.secret_key, ""));
    }
    Err(anyhow::anyhow!("insufficient parameters for S3 backend authentication"))
}

pub(crate) fn new_warm_backend_s3(replication: &ReplState, conf: admin_types::TierS3, tier: &str) -> Result<WarmBackendS3> {
    let endpoint = url::Url::parse(&conf.endpoint)?;

    // Validation code
    validate_s3_tier_credentials(&conf)?;

    // Credentials initialization
    let options = s3_client::Options {
        creds: s3_tier_credentials(&conf)?,
        secure: endpoint.scheme() == "https",
        transport: replication.remote_target_transport.clone(),
        region: conf.region.clone(),
        ..Default::default()
    };
    let host = endpoint.host_str().unwrap_or("");
    let host = endpoint.port().map_or_else(|| host.to_string(), |port| format!("{host}:{port}"));
    let client = s3_client::new(&host, options)?;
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
