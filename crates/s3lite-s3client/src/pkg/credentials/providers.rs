//! Network credential provider of the S3 client: IAM (EC2 instance role, ECS / container credentials and the
//! EKS web identity token exchanged at STS).
//!
//! `Provider::Retrieve` is synchronous, so HTTP is executed on a short lived helper thread with
//! its own runtime (safe to call from inside a tokio worker).
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;

use crate::pkg::credentials::credentials;
use crate::pkg::credentials::credentials::{Provider, Value};
use base64::Engine as _;
use crate::types::ErrorResponse;
use crate::xml;

/// Fraction of the credential lifetime after which they are considered expired (Go: defaultExpiryWindow).
const DEFAULT_EXPIRY_WINDOW: f64 = 0.8;
const STS_VERSION: &str = "2011-06-15";

// ---------------------------------------------------------------------------------------------
// helpers

/// Expiry (Go: credentials.Expiry) -- when the cached credentials expire.
#[derive(Debug, Default)]
pub(crate) struct Expiry(Mutex<Option<Timestamp>>);

impl Clone for Expiry {
    fn clone(&self) -> Self {
        Expiry(Mutex::new(*self.0.lock()))
    }
}

impl Expiry {
    /// SetExpiration sets the expiration IsExpired will check. Window is used to compute the
    /// expiry (a fraction of the remaining lifetime).
    pub(crate) fn set_expiration(&self, expiration: Timestamp, window: f64) {
        let now = Timestamp::now();
        let life = expiration.signed_duration_since(*now);
        let adj = chrono::Duration::milliseconds((life.num_milliseconds() as f64 * window) as i64);
        *self.0.lock() = Some(now + adj);
    }

    /// IsExpired returns if the credentials are expired.
    pub(crate) fn is_expired(&self) -> bool {
        self.0.lock().is_none_or(|expiry| Timestamp::now() >= expiry)
    }
}

#[derive(Debug)]
pub(crate) struct HttpResp {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Runs `job` on a short lived named thread and waits for it; a panic of the job becomes an error.
pub(crate) fn on_helper_thread(job: Box<dyn FnOnce() -> Result<HttpResp> + Send>) -> Result<HttpResp> {
    std::thread::Builder::new().name("s3client-creds".to_string()).spawn(job).map_err(anyhow::Error::new).and_then(join_helper_thread)
}

/// What the helper thread answered; a panic of the job is an error.
fn join_helper_thread(handle: std::thread::JoinHandle<Result<HttpResp>>) -> Result<HttpResp> {
    match handle.join() {
        Ok(outcome) => outcome,
        Err(payload) => {
            let what = match (payload.downcast_ref::<&str>(), payload.downcast_ref::<String>()) {
                (Some(message), _) => message.to_string(),
                (_, Some(message)) => message.clone(),
                _ => "non-string panic payload".to_string(),
            };
            Err(anyhow!("credentials: http helper thread panicked: {what}"))
        }
    }
}

/// Performs one HTTP request from a helper thread (blocking).
pub(crate) fn blocking_http(method: reqwest::Method, url: &str, headers: Vec<(String, String)>, timeout: Duration) -> Result<HttpResp> {
    let url = url.to_string();
    on_helper_thread(Box::new(move || -> Result<HttpResp> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::new);
        runtime.and_then(|rt| {
            let _entered = rt.enter();
            crate::request::new_http_client_with_timeout(timeout).and_then(|client| rt.block_on(fetch(client, method, url, headers)))
        })
    }))
}

/// One request of [`blocking_http`] on the runtime of the helper thread.
async fn fetch(client: reqwest::Client, method: reqwest::Method, url: String, headers: Vec<(String, String)>) -> Result<HttpResp> {
    let mut rb = client.request(method.clone(), &url);
    for (k, value) in headers.iter() {
        rb = rb.header(k.as_str(), value.as_str());
    }
    if method == reqwest::Method::POST || method == reqwest::Method::PUT {
        rb = rb.body(Vec::<u8>::new());
    }
    let response = rb.send().await?;
    let status = response.status().as_u16();
    response.bytes().await.map(|body| HttpResp { status, body: body.to_vec() }).map_err(anyhow::Error::new)
}

fn url_encode(pairs: &[(&str, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (k, value) in pairs {
        serializer.append_pair(k, value);
    }
    serializer.finish()
}

fn sts_error(status: u16, body: &[u8]) -> anyhow::Error {
    let mut error = ErrorResponse { status_code: status as i32, ..Default::default() };
    if let Ok(root) = xml::parse(body) {
        let err_node = if root.name == "Error" { Some(&root) } else { root.child("Error") };
        if let Some(n) = err_node {
            error.code = n.text_of("Code");
            error.message = n.text_of("Message");
            error.request_id = root.text_of("RequestId");
        }
    }
    if error.code == "" {
        error.code = format!("{status}");
        error.message = String::from_utf8_lossy(body).chars().take(512).collect();
    }
    anyhow::Error::new(error)
}

/// Finds the first descendant element called `name`.
fn find<'a>(n: &'a xml::Node, name: &str) -> Option<&'a xml::Node> {
    if n.name == name {
        return Some(n);
    }
    for child in n.children.iter() {
        if let Some(f) = find(child, name) {
            return Some(f);
        }
    }
    None
}

/// Parses the `Credentials` element of an STS response.
fn parse_sts_credentials(body: &[u8]) -> Result<(Value, Timestamp)> {
    let root = xml::parse(body).map_err(|error| anyhow!(error))?;
    let credentials = find(&root, "Credentials").ok_or_else(|| anyhow!("STS response without Credentials"))?;
    let exp = DateTime::parse_from_rfc3339(credentials.text_of("Expiration").trim()).map(|parsed| parsed.with_timezone(&Utc)).unwrap_or_else(|_| *(Timestamp::now() + chrono::Duration::hours(1)));
    Ok((
        Value { access_key_id: credentials.text_of("AccessKeyId"), secret_access_key: credentials.text_of("SecretAccessKey"), session_token: credentials.text_of("SessionToken"), },
        Timestamp(exp),
    ))
}

/// The AssumeRoleWithWebIdentity call: the token travels in the query of a POST, the answer carries the credentials.
fn sts_token_request(endpoint: &str, pairs: Vec<(&str, String)>) -> Result<(Value, Timestamp)> {
    let url = format!("{endpoint}?{}", url_encode(&pairs));
    let response = blocking_http(reqwest::Method::POST, &url, Vec::new(), Duration::from_secs(30))?;
    if response.status != 200 {
        return Err(sts_error(response.status, &response.body));
    }
    parse_sts_credentials(&response.body)
}

// ---------------------------------------------------------------------------------------------
// IAM (EC2 / ECS / EKS web identity)

#[derive(Debug, Clone, Default)]
pub struct EKSIdentity {
    pub token_file: String,
    pub role_arn: String,
    pub role_session_name: String,
}

/// The process environment the IAM provider reads: where the web identity token is, which role to assume and how the
/// container credentials endpoint is reached.
#[derive(Debug, Default, Clone)]
pub(crate) struct IamEnvironment {
    pub region: String,
    pub web_identity_token_file: String,
    pub role_arn: String,
    pub role_session_name: String,
    pub container_relative_uri: Option<String>,
    pub container_full_uri: Option<String>,
    pub container_token: String,
    pub container_token_file: String,
}

impl IamEnvironment {
    /// Whether the environment names a container credentials endpoint.
    pub(crate) fn has_container_endpoint(&self) -> bool {
        self.container_relative_uri.is_some() || self.container_full_uri.is_some()
    }

    pub(crate) fn from_process() -> IamEnvironment {
        let text = |name: &str| std::env::var(name).unwrap_or_default();
        IamEnvironment {
            region: text("AWS_REGION"),
            web_identity_token_file: text("AWS_WEB_IDENTITY_TOKEN_FILE"),
            role_arn: text("AWS_ROLE_ARN"),
            role_session_name: text("AWS_ROLE_SESSION_NAME"),
            container_relative_uri: std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").ok(),
            container_full_uri: std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").ok(),
            container_token: text("AWS_CONTAINER_AUTHORIZATION_TOKEN"),
            container_token_file: text("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE"),
        }
    }
}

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

fn json_credentials(body: &[u8]) -> Result<(Value, Timestamp)> {
    let j: serde_json::Value = serde_json::from_slice(body)?;
    let field = |k: &str| j.get(k).and_then(|value| value.as_str()).unwrap_or("").to_string();
    if let Some(code) = j.get("Code").and_then(|value| value.as_str())
        && code != "Success" && code != "" {
            return Err(anyhow!("{}: {}", code, field("Message")));
        }
    let token = if field("Token") != "" { field("Token") } else { field("SessionToken") };
    let exp = DateTime::parse_from_rfc3339(&field("Expiration")).map(|parsed| parsed.with_timezone(&Utc)).unwrap_or_else(|_| *(Timestamp::now() + chrono::Duration::hours(1)));
    Ok((Value { access_key_id: field("AccessKeyId"), secret_access_key: field("SecretAccessKey"), session_token: token, }, Timestamp(exp)))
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
