//! Network credential providers of S3 client: IAM (EC2 / ECS / EKS), STS AssumeRole,
//! AssumeRoleWithWebIdentity, AssumeRoleWithClientGrants and AssumeRoleWithLDAPIdentity.
//!
//! `Provider::Retrieve` is synchronous, so HTTP is executed on a short lived helper thread with
//! its own runtime (safe to call from inside a tokio worker).
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::base::*;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;

use super::*;
use crate::signer::{self, SignRequest};
use crate::xml;

/// Fraction of the credential lifetime after which they are considered expired (Go: defaultExpiryWindow).
const DEFAULT_EXPIRY_WINDOW: f64 = 0.8;
const DEFAULT_DURATION_SECONDS: i64 = 3600;
const STS_VERSION: &str = "2011-06-15";

// ---------------------------------------------------------------------------------------------
// helpers

/// Expiry (Go: credentials.Expiry) -- when the cached credentials expire.
#[derive(Debug, Default)]
pub struct Expiry(Mutex<Option<Timestamp>>);

impl Clone for Expiry {
    fn clone(&self) -> Self {
        Expiry(Mutex::new(*self.0.lock()))
    }
}

impl Expiry {
    /// SetExpiration sets the expiration IsExpired will check. Window is used to compute the
    /// expiry (a fraction of the remaining lifetime).
    pub fn set_expiration(&self, expiration: Timestamp, window: f64) {
        let now = Timestamp::now();
        let life = expiration.signed_duration_since(*now);
        let adj = chrono::Duration::milliseconds((life.num_milliseconds() as f64 * window) as i64);
        *self.0.lock() = Some(now + adj);
    }

    /// IsExpired returns if the credentials are expired.
    pub fn is_expired(&self) -> bool {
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
    let handle = std::thread::Builder::new().name("s3client-creds".to_string()).spawn(job)?;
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
pub(crate) fn blocking_http(method: &str, url: &str, headers: Vec<(String, String)>, body: Vec<u8>, timeout: Duration) -> Result<HttpResp> {
    let (method, url) = (method.to_string(), url.to_string());
    on_helper_thread(Box::new(move || -> Result<HttpResp> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        rt.block_on(async move {
            let secure = url.starts_with("https://");
            let client = crate::request::new_http_client_with_timeout(secure, timeout)?;
            let mut rb = client.request(reqwest::Method::from_bytes(method.as_bytes())?, &url);
            for (k, value) in headers.iter() {
                rb = rb.header(k.as_str(), value.as_str());
            }
            if !body.is_empty() || method == "POST" || method == "PUT" {
                rb = rb.body(body);
            }
            let response = rb.send().await?;
            let status = response.status().as_u16();
            let body = response.bytes().await?.to_vec();
            Ok(HttpResp { status, body })
        })
    }))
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
        Value { access_key_id: credentials.text_of("AccessKeyId"), secret_access_key: credentials.text_of("SecretAccessKey"), session_token: credentials.text_of("SessionToken"), signer_type: SIGNATURE_V4 },
        Timestamp(exp),
    ))
}

fn host_header(url: &url::Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// STS AssumeRole (SigV4 signed form POST)

#[derive(Debug, Clone, Default)]
pub struct STSAssumeRoleOptions {
    pub access_key: String,
    pub secret_key: String,
    pub location: String,
    pub duration_seconds: i64,
    pub policy: String,
    pub role_arn: String,
    pub role_session_name: String,
    pub external_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct STSAssumeRole {
    pub sts_endpoint: String,
    pub options: STSAssumeRoleOptions,
    pub expiry: Expiry,
}

/// Form fields of an AssumeRole request.
fn assume_role_pairs(options: &STSAssumeRoleOptions) -> Vec<(&'static str, String)> {
    let dur = if options.duration_seconds > 0 { options.duration_seconds } else { DEFAULT_DURATION_SECONDS };
    let mut pairs: Vec<(&str, String)> = vec![("Action", "AssumeRole".into()), ("Version", STS_VERSION.into()), ("DurationSeconds", dur.to_string())];
    let optional = [("Policy", &options.policy), ("RoleArn", &options.role_arn), ("RoleSessionName", &options.role_session_name), ("ExternalId", &options.external_id)];
    pairs.extend(optional.into_iter().filter(|(_, value)| !value.is_empty()).map(|(k, value)| (k, value.clone())));
    pairs
}

/// The AssumeRole POST of `u`, signed with signature V4 for the `sts` service.
fn signed_assume_role(url: &url::Url, options: &STSAssumeRoleOptions, payload: &str) -> SignRequest {
    let region = if options.location != "" { options.location.clone() } else { "us-east-1".to_string() };
    let mut request = SignRequest {
        method: "POST".into(),
        host: host_header(url),
        path: if url.path().is_empty() { "/".into() } else { url.path().to_string() },
        query: Vec::new(),
        headers: vec![("Content-Type".into(), "application/x-www-form-urlencoded".into()), ("X-Amz-Content-Sha256".into(), payload.to_string())],
    };
    signer::sign_v4_with(&mut request, &signer::SignParams::new(&options.access_key, &options.secret_key, "", &region), "sts", payload, Timestamp::now());
    request
}

impl Provider for STSAssumeRole {
    fn retrieve(&self) -> Result<Value> {
        let options = &self.options;
        let body = url_encode(&assume_role_pairs(options)).into_bytes();
        let url = url::Url::parse(&self.sts_endpoint)?;
        let request = signed_assume_role(&url, options, &hex::encode(signer::sum256(&body)));
        let response = blocking_http("POST", &self.sts_endpoint, request.headers, body, Duration::from_secs(30))?;
        if response.status != 200 {
            return Err(sts_error(response.status, &response.body));
        }
        let (credentials, exp) = parse_sts_credentials(&response.body)?;
        self.expiry.set_expiration(exp, DEFAULT_EXPIRY_WINDOW);
        Ok(credentials)
    }

    fn is_expired(&self) -> bool {
        self.expiry.is_expired()
    }
}

pub fn new_sts_assume_role(sts_endpoint: &str, opts: STSAssumeRoleOptions) -> Result<Credentials> {
    if sts_endpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    if opts.access_key == "" || opts.secret_key == "" {
        return Err(anyhow!("AssumeRole credentials access/secret key is mandatory"));
    }
    Ok(new(Box::new(STSAssumeRole { sts_endpoint: sts_endpoint.to_string(), options: opts, expiry: Expiry::default() })))
}

// ---------------------------------------------------------------------------------------------
// AssumeRoleWithWebIdentity

/// WebIdentityToken - web identity token with expiry.
#[derive(Debug, Clone, Default)]
pub struct WebIdentityToken {
    pub token: String,
    pub access_token: String,
    pub expiry: i64,
}

pub(crate) type WebIdentityTokenFn = Box<dyn Fn() -> Result<WebIdentityToken> + Send + Sync>;

pub struct STSWebIdentity {
    pub client: (),
    pub sts_endpoint: String,
    /// GetWebIDTokenExpiry returns the web identity token (and its lifetime in seconds).
    pub get_web_id_token_expiry: Option<WebIdentityTokenFn>,
    pub role_arn: String,
    pub role_session_name: String,
    pub policy: String,
    pub expiry: Expiry,
}

impl Default for STSWebIdentity {
    fn default() -> Self {
        STSWebIdentity { client: (), sts_endpoint: String::new(), get_web_id_token_expiry: None, role_arn: String::new(), role_session_name: String::new(), policy: String::new(), expiry: Expiry::default() }
    }
}

impl std::fmt::Debug for STSWebIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("STSWebIdentity").field("STSEndpoint", &self.sts_endpoint).field("RoleARN", &self.role_arn).finish()
    }
}

fn sts_token_request(endpoint: &str, pairs: Vec<(&str, String)>, secret_in_body: bool) -> Result<(Value, Timestamp)> {
    let enc = url_encode(&pairs);
    let (url, body, headers) = if secret_in_body {
        (endpoint.to_string(), enc.into_bytes(), vec![("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string())])
    } else {
        let sep = if endpoint.contains('?') { '&' } else { '?' };
        (format!("{endpoint}{sep}{enc}"), Vec::new(), Vec::new())
    };
    let response = blocking_http("POST", &url, headers, body, Duration::from_secs(30))?;
    if response.status != 200 {
        return Err(sts_error(response.status, &response.body));
    }
    parse_sts_credentials(&response.body)
}

impl Provider for STSWebIdentity {
    fn retrieve(&self) -> Result<Value> {
        let getter = self.get_web_id_token_expiry.as_ref().ok_or_else(|| anyhow!("STSWebIdentity: no web identity token function"))?;
        let tok = getter()?;
        let mut pairs: Vec<(&str, String)> = vec![("Action", "AssumeRoleWithWebIdentity".into()), ("Version", STS_VERSION.into()), ("WebIdentityToken", tok.token.clone())];
        if tok.expiry > 0 {
            pairs.push(("DurationSeconds", tok.expiry.to_string()));
        }
        if self.role_arn != "" {
            pairs.push(("RoleArn", self.role_arn.clone()));
            let name = if self.role_session_name != "" { self.role_session_name.clone() } else { format!("{}", Timestamp::now().timestamp_nanos_opt().unwrap_or(0)) };
            pairs.push(("RoleSessionName", name));
        }
        if self.policy != "" {
            pairs.push(("Policy", self.policy.clone()));
        }
        let (credentials, exp) = sts_token_request(&self.sts_endpoint, pairs, false)?;
        self.expiry.set_expiration(exp, DEFAULT_EXPIRY_WINDOW);
        Ok(credentials)
    }

    fn is_expired(&self) -> bool {
        self.expiry.is_expired()
    }
}

/// NewSTSWebIdentity returns a pointer to a new Credentials object wrapping the STSWebIdentity provider.
pub fn new_sts_web_identity(sts_endpoint: &str, get_web_id_token_expiry: WebIdentityTokenFn) -> Result<Credentials> {
    if sts_endpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    Ok(new(Box::new(STSWebIdentity { sts_endpoint: sts_endpoint.to_string(), get_web_id_token_expiry: Some(get_web_id_token_expiry), ..Default::default() })))
}

// ---------------------------------------------------------------------------------------------
// AssumeRoleWithClientGrants

/// STSClientGrantsToken - client grants token with expiry.
#[derive(Debug, Clone, Default)]
pub struct ClientGrantsToken {
    pub token: String,
    pub expiry: i64,
}

pub(crate) type ClientGrantsTokenFn = Box<dyn Fn() -> Result<ClientGrantsToken> + Send + Sync>;

pub struct STSClientGrants {
    pub sts_endpoint: String,
    pub get_client_grants_token_expiry: Option<ClientGrantsTokenFn>,
    pub expiry: Expiry,
}

impl Default for STSClientGrants {
    fn default() -> Self {
        STSClientGrants { sts_endpoint: String::new(), get_client_grants_token_expiry: None, expiry: Expiry::default() }
    }
}

impl std::fmt::Debug for STSClientGrants {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("STSClientGrants").field("STSEndpoint", &self.sts_endpoint).finish()
    }
}

impl Provider for STSClientGrants {
    fn retrieve(&self) -> Result<Value> {
        let getter = self.get_client_grants_token_expiry.as_ref().ok_or_else(|| anyhow!("STSClientGrants: no token function"))?;
        let tok = getter()?;
        let mut pairs: Vec<(&str, String)> = vec![("Action", "AssumeRoleWithClientGrants".into()), ("Version", STS_VERSION.into()), ("Token", tok.token.clone())];
        if tok.expiry > 0 {
            pairs.push(("DurationSeconds", tok.expiry.to_string()));
        }
        let (credentials, exp) = sts_token_request(&self.sts_endpoint, pairs, false)?;
        self.expiry.set_expiration(exp, DEFAULT_EXPIRY_WINDOW);
        Ok(credentials)
    }

    fn is_expired(&self) -> bool {
        self.expiry.is_expired()
    }
}

/// NewSTSClientGrants returns a pointer to a new Credentials object wrapping the STSClientGrants provider.
pub fn new_sts_client_grants(sts_endpoint: &str, get_client_grants_token_expiry: ClientGrantsTokenFn) -> Result<Credentials> {
    if sts_endpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    Ok(new(Box::new(STSClientGrants { sts_endpoint: sts_endpoint.to_string(), get_client_grants_token_expiry: Some(get_client_grants_token_expiry), expiry: Expiry::default() })))
}

// ---------------------------------------------------------------------------------------------
// AssumeRoleWithLDAPIdentity

#[derive(Debug, Clone, Default)]
pub struct LDAPIdentity {
    pub sts_endpoint: String,
    pub ldap_username: String,
    pub ldap_password: String,
    pub policy: String,
    pub requested_expiry: i64,
    pub expiry: Expiry,
}

impl Provider for LDAPIdentity {
    fn retrieve(&self) -> Result<Value> {
        let mut pairs: Vec<(&str, String)> = vec![
            ("Action", "AssumeRoleWithLDAPIdentity".into()),
            ("Version", STS_VERSION.into()),
            ("LDAPUsername", self.ldap_username.clone()),
            ("LDAPPassword", self.ldap_password.clone()),
        ];
        if self.policy != "" {
            pairs.push(("Policy", self.policy.clone()));
        }
        if self.requested_expiry > 0 {
            pairs.push(("DurationSeconds", self.requested_expiry.to_string()));
        }
        // the password travels in the body, not in the URL
        let (credentials, exp) = sts_token_request(&self.sts_endpoint, pairs, true)?;
        self.expiry.set_expiration(exp, DEFAULT_EXPIRY_WINDOW);
        Ok(credentials)
    }

    fn is_expired(&self) -> bool {
        self.expiry.is_expired()
    }
}

/// NewLDAPIdentity returns new credentials object that uses LDAP Identity.
pub fn new_ldap_identity(sts_endpoint: &str, ldap_username: &str, ldap_password: &str) -> Result<Credentials> {
    if sts_endpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    Ok(new(Box::new(LDAPIdentity { sts_endpoint: sts_endpoint.to_string(), ldap_username: ldap_username.to_string(), ldap_password: ldap_password.to_string(), ..Default::default() })))
}

// ---------------------------------------------------------------------------------------------
// IAM (EC2 / ECS / EKS web identity)

#[derive(Debug, Clone, Default)]
pub struct EKSIdentity {
    pub token_file: String,
    pub role_arn: String,
    pub role_session_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Container {
    pub authorization_token: String,
    pub authorization_token_file: String,
    pub credentials_full_uri: String,
    pub credentials_relative_uri: String,
}

/// A IAM retrieves credentials from the EC2 service, and keeps track if
/// those credentials are expired. `C` is the HTTP client type of the Go API (unused).
pub struct IAM<C = ()> {
    pub client: C,
    /// Custom endpoint to fetch IAM role credentials.
    pub endpoint: String,
    /// Region configurable custom region for STS
    pub region: String,
    /// Support for container authorization token support
    pub container: Container,
    /// Support for EKS web identity
    pub eks_identity: EKSIdentity,
    pub expiry: Expiry,
}

impl<C: Default> Default for IAM<C> {
    fn default() -> Self {
        IAM { client: C::default(), endpoint: String::new(), region: String::new(), container: Container::default(), eks_identity: EKSIdentity::default(), expiry: Expiry::default() }
    }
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
    Ok((Value { access_key_id: field("AccessKeyId"), secret_access_key: field("SecretAccessKey"), session_token: token, signer_type: SIGNATURE_V4 }, Timestamp(exp)))
}

impl<C: Send + Sync> IAM<C> {
    fn sts_endpoint(&self) -> String {
        let region = if self.region != "" { self.region.clone() } else { std::env::var("AWS_REGION").unwrap_or_default() };
        if region.starts_with("cn-") {
            format!("https://sts.{region}.amazonaws.com.cn")
        } else if region != "" {
            format!("https://sts.{region}.amazonaws.com")
        } else {
            "https://sts.amazonaws.com".to_string()
        }
    }

    fn retrieve_eks(&self, token_file: &str, role_arn: &str, session_name: &str) -> Result<(Value, Timestamp)> {
        let token = std::fs::read_to_string(token_file)?;
        let name = if session_name != "" { session_name.to_string() } else { format!("{}", Timestamp::now().timestamp_nanos_opt().unwrap_or(0)) };
        let pairs: Vec<(&str, String)> = vec![
            ("Action", "AssumeRoleWithWebIdentity".into()),
            ("Version", STS_VERSION.into()),
            ("WebIdentityToken", token.trim().to_string()),
            ("RoleArn", role_arn.to_string()),
            ("RoleSessionName", name),
        ];
        sts_token_request(&self.sts_endpoint(), pairs, false)
    }

    fn retrieve_container(&self) -> Result<(Value, Timestamp)> {
        let container = &self.container;
        let rel = if container.credentials_relative_uri != "" { container.credentials_relative_uri.clone() } else { std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").unwrap_or_default() };
        let full = if container.credentials_full_uri != "" { container.credentials_full_uri.clone() } else { std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").unwrap_or_default() };
        let url = if rel != "" { format!("http://169.254.170.2{rel}") } else { full };
        let mut headers = Vec::new();
        let mut token = if container.authorization_token != "" { container.authorization_token.clone() } else { std::env::var("AWS_CONTAINER_AUTHORIZATION_TOKEN").unwrap_or_default() };
        let tok_file = if container.authorization_token_file != "" { container.authorization_token_file.clone() } else { std::env::var("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE").unwrap_or_default() };
        if token == "" && tok_file != "" {
            token = std::fs::read_to_string(&tok_file)?.trim().to_string();
        }
        if token != "" {
            headers.push(("Authorization".to_string(), token));
        }
        let response = blocking_http("GET", &url, headers, Vec::new(), Duration::from_secs(10))?;
        if response.status != 200 {
            return Err(sts_error(response.status, &response.body));
        }
        json_credentials(&response.body)
    }

    fn retrieve_ec2(&self) -> Result<(Value, Timestamp)> {
        let endpoint = if self.endpoint != "" { self.endpoint.trim_end_matches('/').to_string() } else { "http://169.254.169.254".to_string() };
        // IMDSv2 token; fall back to IMDSv1 when unavailable.
        let mut hdrs: Vec<(String, String)> = Vec::new();
        if let Ok(token_response) = blocking_http("PUT", &format!("{endpoint}/latest/api/token"), vec![("X-aws-ec2-metadata-token-ttl-seconds".to_string(), "21600".to_string())], Vec::new(), Duration::from_secs(5))
            && token_response.status == 200 {
                hdrs.push(("X-aws-ec2-metadata-token".to_string(), String::from_utf8_lossy(&token_response.body).trim().to_string()));
            }
        let list = blocking_http("GET", &format!("{endpoint}/latest/meta-data/iam/security-credentials/"), hdrs.clone(), Vec::new(), Duration::from_secs(10))?;
        if list.status != 200 {
            return Err(sts_error(list.status, &list.body));
        }
        let role = String::from_utf8_lossy(&list.body).lines().next().unwrap_or("").trim().to_string();
        if role == "" {
            return Err(anyhow!("No IAM roles attached to this EC2 service"));
        }
        let response = blocking_http("GET", &format!("{endpoint}/latest/meta-data/iam/security-credentials/{role}"), hdrs, Vec::new(), Duration::from_secs(10))?;
        if response.status != 200 {
            return Err(sts_error(response.status, &response.body));
        }
        json_credentials(&response.body)
    }
}

impl<C: Send + Sync> Provider for IAM<C> {
    fn retrieve(&self) -> Result<Value> {
        let eks_file = if self.eks_identity.token_file != "" { self.eks_identity.token_file.clone() } else { std::env::var("AWS_WEB_IDENTITY_TOKEN_FILE").unwrap_or_default() };
        let eks_role = if self.eks_identity.role_arn != "" { self.eks_identity.role_arn.clone() } else { std::env::var("AWS_ROLE_ARN").unwrap_or_default() };
        let eks_session = if self.eks_identity.role_session_name != "" { self.eks_identity.role_session_name.clone() } else { std::env::var("AWS_ROLE_SESSION_NAME").unwrap_or_default() };
        let has_container = self.container.credentials_relative_uri != "" || self.container.credentials_full_uri != "" || std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").is_ok() || std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").is_ok();
        let (credentials, exp) = if eks_file != "" && eks_role != "" {
            self.retrieve_eks(&eks_file, &eks_role, &eks_session)?
        } else if has_container {
            self.retrieve_container()?
        } else {
            self.retrieve_ec2()?
        };
        self.expiry.set_expiration(exp, DEFAULT_EXPIRY_WINDOW);
        Ok(credentials)
    }

    fn is_expired(&self) -> bool {
        self.expiry.is_expired()
    }
}

// NewIAM returns a pointer to a new Credentials object wrapping the IAM provider.
pub fn new_iam(endpoint: &str) -> Credentials {
    new(Box::new(IAM::<()> { endpoint: endpoint.to_string(), ..Default::default() }))
}
