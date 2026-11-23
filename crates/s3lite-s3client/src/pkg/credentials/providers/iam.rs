use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;
use crate::pkg::credentials::providers::constants::{DEFAULT_EXPIRY_WINDOW, STS_VERSION};
use crate::pkg::credentials::providers::expiry::Expiry;
use crate::pkg::credentials::providers::helper_sts::{blocking_http, json_credentials, sts_error, sts_token_request};
use crate::pkg::credentials::providers::eks_identity::EKSIdentity;
use crate::pkg::credentials::providers::iam_environment::IamEnvironment;

/// A IAM retrieves credentials from the EC2 service, and keeps track if
/// those credentials are expired.
#[derive(Default)]
pub struct IAM {
    /// Custom endpoint of the instance metadata and token services (empty: the endpoints of AWS).
    pub(crate) endpoint: String,
    /// Support for EKS web identity
    pub(crate) eks_identity: EKSIdentity,
    pub(crate) expiry: Expiry,
}

impl IAM {
/// Credentials of the web identity token of `identity` (a file the platform rotates), exchanged at STS.
    pub fn web_identity(identity: EKSIdentity) -> IAM {
        IAM { eks_identity: identity, ..Default::default() }
    }

pub(crate) fn sts_endpoint(&self, environment: &IamEnvironment) -> String {
        if self.endpoint != "" {
            return self.endpoint.trim_end_matches('/').to_string();
        }
        let region = &environment.region;
        if region.starts_with("cn-") {
            format!("https://sts.{region}.amazonaws.com.cn")
        } else if region != "" {
            format!("https://sts.{region}.amazonaws.com")
        } else {
            "https://sts.amazonaws.com".to_string()
        }
    }

fn retrieve_eks(&self, environment: &IamEnvironment, (token_file, role_arn, session_name): (&str, &str, &str)) -> Result<(Value, Timestamp)> {
        let token = std::fs::read_to_string(token_file)?;
        let name = if session_name != "" { session_name.to_string() } else { format!("{}", Timestamp::now().timestamp_nanos_opt().unwrap_or(0)) };
        let pairs: Vec<(&str, String)> = vec![
            ("Action", "AssumeRoleWithWebIdentity".into()),
            ("Version", STS_VERSION.into()),
            ("WebIdentityToken", token.trim().to_string()),
            ("RoleArn", role_arn.to_string()),
            ("RoleSessionName", name),
        ];
        sts_token_request(&self.sts_endpoint(environment), pairs)
    }

/// The container credentials endpoint: the relative URI (served at the fixed address of the container
    /// host) or the full URI.
    pub(crate) fn container_url(&self, environment: &IamEnvironment) -> String {
        match (&environment.container_relative_uri, &environment.container_full_uri) {
            (Some(relative), _) if relative != "" => format!("http://169.254.170.2{relative}"),
            (_, Some(full)) => full.clone(),
            _ => String::new(),
        }
    }

fn retrieve_container(&self, environment: &IamEnvironment) -> Result<(Value, Timestamp)> {
        let url = self.container_url(environment);
        let mut headers = Vec::new();
        let mut token = environment.container_token.clone();
        if token == "" && environment.container_token_file != "" {
            token = std::fs::read_to_string(&environment.container_token_file)?.trim().to_string();
        }
        if token != "" {
            headers.push(("Authorization".to_string(), token));
        }
        let response = blocking_http(reqwest::Method::GET, &url, headers, Duration::from_secs(10))?;
        if response.status != 200 {
            return Err(sts_error(response.status, &response.body));
        }
        json_credentials(&response.body)
    }

/// The instance metadata service: the custom endpoint or the link-local address of AWS.
    pub(crate) fn metadata_endpoint(&self) -> String {
        if self.endpoint != "" { self.endpoint.trim_end_matches('/').to_string() } else { "http://169.254.169.254".to_string() }
    }

fn retrieve_ec2(&self) -> Result<(Value, Timestamp)> {
        let endpoint = self.metadata_endpoint();
        // IMDSv2 token; fall back to IMDSv1 when unavailable.
        let mut hdrs: Vec<(String, String)> = Vec::new();
        if let Ok(token_response) = blocking_http(reqwest::Method::PUT, &format!("{endpoint}/latest/api/token"), vec![("X-aws-ec2-metadata-token-ttl-seconds".to_string(), "21600".to_string())], Duration::from_secs(5))
            && token_response.status == 200 {
                hdrs.push(("X-aws-ec2-metadata-token".to_string(), String::from_utf8_lossy(&token_response.body).trim().to_string()));
            }
        let list = blocking_http(reqwest::Method::GET, &format!("{endpoint}/latest/meta-data/iam/security-credentials/"), hdrs.clone(), Duration::from_secs(10))?;
        if list.status != 200 {
            return Err(sts_error(list.status, &list.body));
        }
        let role = String::from_utf8_lossy(&list.body).lines().next().unwrap_or("").trim().to_string();
        if role == "" {
            return Err(anyhow!("No IAM roles attached to this EC2 service"));
        }
        let response = blocking_http(reqwest::Method::GET, &format!("{endpoint}/latest/meta-data/iam/security-credentials/{role}"), hdrs, Duration::from_secs(10))?;
        if response.status != 200 {
            return Err(sts_error(response.status, &response.body));
        }
        json_credentials(&response.body)
    }
}

impl IAM {
/// Retrieves the credentials the way the environment says: the web identity (of the provider or of the
    /// environment), the container credentials endpoint, else the instance metadata service.
    pub(crate) fn retrieve_in(&self, environment: &IamEnvironment) -> Result<Value> {
        let identity = &self.eks_identity;
        let pick = |own: &str, inherited: &str| if own != "" { own.to_string() } else { inherited.to_string() };
        let token_file = pick(&identity.token_file, &environment.web_identity_token_file);
        let role_arn = pick(&identity.role_arn, &environment.role_arn);
        let session_name = pick(&identity.role_session_name, &environment.role_session_name);
        let (credentials, exp) = if token_file != "" && role_arn != "" {
            self.retrieve_eks(environment, (&token_file, &role_arn, &session_name))?
        } else if environment.has_container_endpoint() {
            self.retrieve_container(environment)?
        } else {
            self.retrieve_ec2()?
        };
        self.expiry.set_expiration(exp, DEFAULT_EXPIRY_WINDOW);
        Ok(credentials)
    }
}

impl Provider for IAM {
    fn retrieve(&self) -> Result<Value> {
        self.retrieve_in(&IamEnvironment::from_process())
    }

    fn is_expired(&self) -> bool {
        self.expiry.is_expired()
    }
}
