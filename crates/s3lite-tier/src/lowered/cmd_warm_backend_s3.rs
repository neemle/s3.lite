//! Items lowered out of `cmd/warm_backend_s3` so that the crates form a DAG (services split, phase A).

use crate::tier::TIER_CLIENT_PREFIX;
use crate::cmd::{RELEASE_TAG, ReplState, error_resp_to_object_error};
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3_client;
use s3lite_s3client::pkg::credentials;

pub struct WarmBackendS3 {
    pub client: s3_client::Client,
    pub core: s3_client::Core,
    pub bucket: String,
    pub prefix: String,
    pub storage_class: String,
}

impl WarmBackendS3 {
    /// The error of a call on `object` as an object layer error (the destination of the object names the bucket and key).
    pub fn object_error(&self, error: anyhow::Error, object: &str) -> anyhow::Error {
        error_resp_to_object_error(error, &[&self.bucket, &self.get_dest(object)])
    }

    pub fn get_dest(&self, object: &str) -> String {
        let mut dest_obj = object.to_string();
        if !self.prefix.is_empty() {
            dest_obj = format!("{}/{}", self.prefix, object);
        }
        dest_obj
    }
}

/// Checks that the credentials of an S3 tier are given consistently.
pub fn validate_s3_tier_credentials(conf: &admin_types::TierS3) -> Result<()> {
    let has_token_file = !conf.aws_role_web_identity_token_file.is_empty();
    let has_role_arn = !conf.aws_role_arn.is_empty();
    let has_access_key = !conf.access_key.is_empty();
    let has_secret_key = !conf.secret_key.is_empty();
    if has_token_file != has_role_arn {
        return Err(anyhow::anyhow!("both the token file and the role ARN are required"));
    } else if has_access_key != has_secret_key {
        return Err(anyhow::anyhow!("both the access and secret keys are required"));
    } else if conf.aws_role && (has_token_file || has_access_key) {
        // (a token file comes with its role ARN and an access key with its secret key: both pairs were checked above)
        return Err(anyhow::anyhow!("AWS Role cannot be activated with static credentials or the web identity token file"));
    } else if conf.bucket.is_empty() {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }
    Ok(())
}

/// The credentials of an S3 tier: the role of the host, the web identity of a token file, or the static keys.
pub fn s3_tier_credentials(conf: &admin_types::TierS3) -> Result<credentials::Credentials> {
    if conf.aws_role {
        return Ok(credentials::new(Box::new(credentials::IAM::default())));
    }
    if !conf.aws_role_web_identity_token_file.is_empty() && !conf.aws_role_arn.is_empty() {
        let mut session_name = conf.aws_role_session_name.clone();
        if session_name.is_empty() {
            // RoleSessionName has a limited set of characters (https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html)
            session_name = TIER_CLIENT_PREFIX.get().to_string() + &must_get_uuid();
        }
        let web_identity = credentials::IAM::web_identity(credentials::EKSIdentity {
            token_file: conf.aws_role_web_identity_token_file.clone(),
            role_arn: conf.aws_role_arn.clone(),
            role_session_name: session_name,
        });
        return Ok(credentials::new(Box::new(web_identity)));
    }
    if !conf.access_key.is_empty() && !conf.secret_key.is_empty() {
        return Ok(credentials::new_static_v4(&conf.access_key, &conf.secret_key, ""));
    }
    Err(anyhow::anyhow!("insufficient parameters for S3 backend authentication"))
}

pub fn new_warm_backend_s3(replication: &ReplState, conf: admin_types::TierS3, tier: &str) -> Result<WarmBackendS3> {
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
