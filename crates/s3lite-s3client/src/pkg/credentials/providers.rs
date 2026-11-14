//! Network credential providers of S3 client: IAM (EC2 / ECS / EKS), STS AssumeRole,
//! AssumeRoleWithWebIdentity, AssumeRoleWithClientGrants and AssumeRoleWithLDAPIdentity.
//!
//! `Provider::Retrieve` is synchronous, so HTTP is executed on a short lived helper thread with
//! its own runtime (safe to call from inside a tokio worker).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::base::*;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;

use super::*;
use crate::signer::{self, SignRequest};
use crate::xml;

/// Fraction of the credential lifetime after which they are considered expired (Go: defaultExpiryWindow).
const defaultExpiryWindow: f64 = 0.8;
const defaultDurationSeconds: i64 = 3600;
const stsVersion: &str = "2011-06-15";

// ---------------------------------------------------------------------------------------------
// helpers

/// Expiry (Go: credentials.Expiry) -- when the cached credentials expire.
#[derive(Debug, Default)]
pub struct Expiry(Mutex<Option<crate::domain::kernel::gotime::Time>>);

impl Clone for Expiry {
    fn clone(&self) -> Self {
        Expiry(Mutex::new(*self.0.lock()))
    }
}

impl Expiry {
    /// SetExpiration sets the expiration IsExpired will check. Window is used to compute the
    /// expiry (a fraction of the remaining lifetime).
    pub fn SetExpiration(&self, expiration: crate::domain::kernel::gotime::Time, window: f64) {
        let now = crate::domain::kernel::gotime::Now();
        let life = expiration.signed_duration_since(*now);
        let adj = chrono::Duration::milliseconds((life.num_milliseconds() as f64 * window) as i64);
        *self.0.lock() = Some(now + adj);
    }

    /// IsExpired returns if the credentials are expired.
    pub fn IsExpired(&self) -> bool {
        match *self.0.lock() {
            Some(t) => crate::domain::kernel::gotime::Now() >= t,
            None => true,
        }
    }
}

#[derive(Debug)]
pub(crate) struct HttpResp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Runs `job` on a short lived named thread and waits for it; a panic of the job becomes an error.
pub(crate) fn onHelperThread(job: Box<dyn FnOnce() -> Result<HttpResp> + Send>) -> Result<HttpResp> {
    let handle = std::thread::Builder::new().name("s3client-creds".to_string()).spawn(job)?;
    match handle.join() {
        Ok(r) => r,
        Err(payload) => {
            let what = match (payload.downcast_ref::<&str>(), payload.downcast_ref::<String>()) {
                (Some(s), _) => s.to_string(),
                (_, Some(s)) => s.clone(),
                _ => "non-string panic payload".to_string(),
            };
            Err(anyhow!("credentials: http helper thread panicked: {}", what))
        }
    }
}

/// Performs one HTTP request from a helper thread (blocking).
pub(crate) fn blockingHTTP(method: &str, url: &str, headers: Vec<(String, String)>, body: Vec<u8>, timeout: Duration) -> Result<HttpResp> {
    let (method, url) = (method.to_string(), url.to_string());
    onHelperThread(Box::new(move || -> Result<HttpResp> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        rt.block_on(async move {
            let secure = url.starts_with("https://");
            let client = crate::request::newHTTPClientWithTimeout(secure, timeout)?;
            let mut rb = client.request(reqwest::Method::from_bytes(method.as_bytes())?, &url);
            for (k, v) in headers.iter() {
                rb = rb.header(k.as_str(), v.as_str());
            }
            if !body.is_empty() || method == "POST" || method == "PUT" {
                rb = rb.body(body);
            }
            let resp = rb.send().await?;
            let status = resp.status().as_u16();
            let headers = resp.headers().iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string())).collect();
            let body = resp.bytes().await?.to_vec();
            Ok(HttpResp { status, headers, body })
        })
    }))
}

fn urlEncode(pairs: &[(&str, String)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

fn stsError(status: u16, body: &[u8]) -> anyhow::Error {
    let mut e = ErrorResponse { StatusCode: status as i32, ..Default::default() };
    if let Ok(root) = xml::parse(body) {
        let errNode = if root.name == "Error" { Some(&root) } else { root.child("Error") };
        if let Some(n) = errNode {
            e.Code = n.text_of("Code");
            e.Message = n.text_of("Message");
            e.RequestID = root.text_of("RequestId");
        }
    }
    if e.Code == "" {
        e.Code = format!("{}", status);
        e.Message = String::from_utf8_lossy(body).chars().take(512).collect();
    }
    anyhow::Error::new(e)
}

/// Finds the first descendant element called `name`.
fn find<'a>(n: &'a xml::Node, name: &str) -> Option<&'a xml::Node> {
    if n.name == name {
        return Some(n);
    }
    for c in n.children.iter() {
        if let Some(f) = find(c, name) {
            return Some(f);
        }
    }
    None
}

/// Parses the `Credentials` element of an STS response.
fn parseSTSCredentials(body: &[u8]) -> Result<(Value, crate::domain::kernel::gotime::Time)> {
    let root = xml::parse(body).map_err(|e| anyhow!(e))?;
    let c = find(&root, "Credentials").ok_or_else(|| anyhow!("STS response without Credentials"))?;
    let exp = DateTime::parse_from_rfc3339(c.text_of("Expiration").trim()).map(|t| t.with_timezone(&Utc)).unwrap_or_else(|_| *(crate::domain::kernel::gotime::Now() + chrono::Duration::hours(1)));
    Ok((
        Value { AccessKeyID: c.text_of("AccessKeyId"), SecretAccessKey: c.text_of("SecretAccessKey"), SessionToken: c.text_of("SessionToken"), SignerType: SignatureV4 },
        crate::domain::kernel::gotime::Time(exp),
    ))
}

fn hostHeader(u: &url::Url) -> String {
    match (u.host_str(), u.port()) {
        (Some(h), Some(p)) => format!("{}:{}", h, p),
        (Some(h), None) => h.to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// STS AssumeRole (SigV4 signed form POST)

#[derive(Debug, Clone, Default)]
pub struct STSAssumeRoleOptions {
    pub AccessKey: String,
    pub SecretKey: String,
    pub Location: String,
    pub DurationSeconds: i64,
    pub Policy: String,
    pub RoleARN: String,
    pub RoleSessionName: String,
    pub ExternalID: String,
}

#[derive(Debug, Clone, Default)]
pub struct STSAssumeRole {
    pub STSEndpoint: String,
    pub Options: STSAssumeRoleOptions,
    pub expiry: Expiry,
}

impl Provider for STSAssumeRole {
    fn Retrieve(&self) -> Result<Value> {
        let o = &self.Options;
        let mut pairs: Vec<(&str, String)> = vec![("Action", "AssumeRole".into()), ("Version", stsVersion.into())];
        let dur = if o.DurationSeconds > 0 { o.DurationSeconds } else { defaultDurationSeconds };
        pairs.push(("DurationSeconds", dur.to_string()));
        if o.Policy != "" {
            pairs.push(("Policy", o.Policy.clone()));
        }
        if o.RoleARN != "" {
            pairs.push(("RoleArn", o.RoleARN.clone()));
        }
        if o.RoleSessionName != "" {
            pairs.push(("RoleSessionName", o.RoleSessionName.clone()));
        }
        if o.ExternalID != "" {
            pairs.push(("ExternalId", o.ExternalID.clone()));
        }
        let body = urlEncode(&pairs).into_bytes();
        let u = url::Url::parse(&self.STSEndpoint)?;
        let region = if o.Location != "" { o.Location.clone() } else { "us-east-1".to_string() };
        let payload = hex::encode(signer::sum256(&body));
        let mut req = SignRequest {
            method: "POST".into(),
            host: match (u.scheme(), u.port()) {
                (_, None) => hostHeader(&u),
                _ => hostHeader(&u),
            },
            path: if u.path().is_empty() { "/".into() } else { u.path().to_string() },
            query: Vec::new(),
            headers: vec![("Content-Type".into(), "application/x-www-form-urlencoded".into()), ("X-Amz-Content-Sha256".into(), payload.clone())],
        };
        signer::signV4(&mut req, &o.AccessKey, &o.SecretKey, "", &region, "sts", &payload, crate::domain::kernel::gotime::Now());
        let resp = blockingHTTP("POST", &self.STSEndpoint, req.headers, body, Duration::from_secs(30))?;
        if resp.status != 200 {
            return Err(stsError(resp.status, &resp.body));
        }
        let (v, exp) = parseSTSCredentials(&resp.body)?;
        self.expiry.SetExpiration(exp, defaultExpiryWindow);
        Ok(v)
    }

    fn IsExpired(&self) -> bool {
        self.expiry.IsExpired()
    }
}

pub fn NewSTSAssumeRole(stsEndpoint: &str, opts: STSAssumeRoleOptions) -> Result<Credentials> {
    if stsEndpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    if opts.AccessKey == "" || opts.SecretKey == "" {
        return Err(anyhow!("AssumeRole credentials access/secret key is mandatory"));
    }
    Ok(New(Box::new(STSAssumeRole { STSEndpoint: stsEndpoint.to_string(), Options: opts, expiry: Expiry::default() })))
}

// ---------------------------------------------------------------------------------------------
// AssumeRoleWithWebIdentity

/// WebIdentityToken - web identity token with expiry.
#[derive(Debug, Clone, Default)]
pub struct WebIdentityToken {
    pub Token: String,
    pub AccessToken: String,
    pub Expiry: i64,
}

pub type WebIdentityTokenFn = Box<dyn Fn() -> Result<WebIdentityToken> + Send + Sync>;

pub struct STSWebIdentity {
    pub Client: (),
    pub STSEndpoint: String,
    /// GetWebIDTokenExpiry returns the web identity token (and its lifetime in seconds).
    pub GetWebIDTokenExpiry: Option<WebIdentityTokenFn>,
    pub RoleARN: String,
    pub roleSessionName: String,
    pub Policy: String,
    pub expiry: Expiry,
}

impl Default for STSWebIdentity {
    fn default() -> Self {
        STSWebIdentity { Client: (), STSEndpoint: String::new(), GetWebIDTokenExpiry: None, RoleARN: String::new(), roleSessionName: String::new(), Policy: String::new(), expiry: Expiry::default() }
    }
}

impl std::fmt::Debug for STSWebIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("STSWebIdentity").field("STSEndpoint", &self.STSEndpoint).field("RoleARN", &self.RoleARN).finish()
    }
}

fn stsTokenRequest(endpoint: &str, pairs: Vec<(&str, String)>, secretInBody: bool) -> Result<(Value, crate::domain::kernel::gotime::Time)> {
    let enc = urlEncode(&pairs);
    let (url, body, headers) = if secretInBody {
        (endpoint.to_string(), enc.into_bytes(), vec![("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string())])
    } else {
        let sep = if endpoint.contains('?') { '&' } else { '?' };
        (format!("{}{}{}", endpoint, sep, enc), Vec::new(), Vec::new())
    };
    let resp = blockingHTTP("POST", &url, headers, body, Duration::from_secs(30))?;
    if resp.status != 200 {
        return Err(stsError(resp.status, &resp.body));
    }
    parseSTSCredentials(&resp.body)
}

impl Provider for STSWebIdentity {
    fn Retrieve(&self) -> Result<Value> {
        let getter = self.GetWebIDTokenExpiry.as_ref().ok_or_else(|| anyhow!("STSWebIdentity: no web identity token function"))?;
        let tok = getter()?;
        let mut pairs: Vec<(&str, String)> = vec![("Action", "AssumeRoleWithWebIdentity".into()), ("Version", stsVersion.into()), ("WebIdentityToken", tok.Token.clone())];
        if tok.Expiry > 0 {
            pairs.push(("DurationSeconds", tok.Expiry.to_string()));
        }
        if self.RoleARN != "" {
            pairs.push(("RoleArn", self.RoleARN.clone()));
            let name = if self.roleSessionName != "" { self.roleSessionName.clone() } else { format!("{}", crate::domain::kernel::gotime::Now().timestamp_nanos_opt().unwrap_or(0)) };
            pairs.push(("RoleSessionName", name));
        }
        if self.Policy != "" {
            pairs.push(("Policy", self.Policy.clone()));
        }
        let (v, exp) = stsTokenRequest(&self.STSEndpoint, pairs, false)?;
        self.expiry.SetExpiration(exp, defaultExpiryWindow);
        Ok(v)
    }

    fn IsExpired(&self) -> bool {
        self.expiry.IsExpired()
    }
}

/// NewSTSWebIdentity returns a pointer to a new Credentials object wrapping the STSWebIdentity provider.
pub fn NewSTSWebIdentity(stsEndpoint: &str, getWebIDTokenExpiry: WebIdentityTokenFn) -> Result<Credentials> {
    if stsEndpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    Ok(New(Box::new(STSWebIdentity { STSEndpoint: stsEndpoint.to_string(), GetWebIDTokenExpiry: Some(getWebIDTokenExpiry), ..Default::default() })))
}

// ---------------------------------------------------------------------------------------------
// AssumeRoleWithClientGrants

/// STSClientGrantsToken - client grants token with expiry.
#[derive(Debug, Clone, Default)]
pub struct ClientGrantsToken {
    pub Token: String,
    pub Expiry: i64,
}

pub type ClientGrantsTokenFn = Box<dyn Fn() -> Result<ClientGrantsToken> + Send + Sync>;

pub struct STSClientGrants {
    pub STSEndpoint: String,
    pub GetClientGrantsTokenExpiry: Option<ClientGrantsTokenFn>,
    pub expiry: Expiry,
}

impl Default for STSClientGrants {
    fn default() -> Self {
        STSClientGrants { STSEndpoint: String::new(), GetClientGrantsTokenExpiry: None, expiry: Expiry::default() }
    }
}

impl std::fmt::Debug for STSClientGrants {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("STSClientGrants").field("STSEndpoint", &self.STSEndpoint).finish()
    }
}

impl Provider for STSClientGrants {
    fn Retrieve(&self) -> Result<Value> {
        let getter = self.GetClientGrantsTokenExpiry.as_ref().ok_or_else(|| anyhow!("STSClientGrants: no token function"))?;
        let tok = getter()?;
        let mut pairs: Vec<(&str, String)> = vec![("Action", "AssumeRoleWithClientGrants".into()), ("Version", stsVersion.into()), ("Token", tok.Token.clone())];
        if tok.Expiry > 0 {
            pairs.push(("DurationSeconds", tok.Expiry.to_string()));
        }
        let (v, exp) = stsTokenRequest(&self.STSEndpoint, pairs, false)?;
        self.expiry.SetExpiration(exp, defaultExpiryWindow);
        Ok(v)
    }

    fn IsExpired(&self) -> bool {
        self.expiry.IsExpired()
    }
}

/// NewSTSClientGrants returns a pointer to a new Credentials object wrapping the STSClientGrants provider.
pub fn NewSTSClientGrants(stsEndpoint: &str, getClientGrantsTokenExpiry: ClientGrantsTokenFn) -> Result<Credentials> {
    if stsEndpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    Ok(New(Box::new(STSClientGrants { STSEndpoint: stsEndpoint.to_string(), GetClientGrantsTokenExpiry: Some(getClientGrantsTokenExpiry), expiry: Expiry::default() })))
}

// ---------------------------------------------------------------------------------------------
// AssumeRoleWithLDAPIdentity

#[derive(Debug, Clone, Default)]
pub struct LDAPIdentity {
    pub STSEndpoint: String,
    pub LDAPUsername: String,
    pub LDAPPassword: String,
    pub Policy: String,
    pub RequestedExpiry: i64,
    pub expiry: Expiry,
}

impl Provider for LDAPIdentity {
    fn Retrieve(&self) -> Result<Value> {
        let mut pairs: Vec<(&str, String)> = vec![
            ("Action", "AssumeRoleWithLDAPIdentity".into()),
            ("Version", stsVersion.into()),
            ("LDAPUsername", self.LDAPUsername.clone()),
            ("LDAPPassword", self.LDAPPassword.clone()),
        ];
        if self.Policy != "" {
            pairs.push(("Policy", self.Policy.clone()));
        }
        if self.RequestedExpiry > 0 {
            pairs.push(("DurationSeconds", self.RequestedExpiry.to_string()));
        }
        // the password travels in the body, not in the URL
        let (v, exp) = stsTokenRequest(&self.STSEndpoint, pairs, true)?;
        self.expiry.SetExpiration(exp, defaultExpiryWindow);
        Ok(v)
    }

    fn IsExpired(&self) -> bool {
        self.expiry.IsExpired()
    }
}

/// NewLDAPIdentity returns new credentials object that uses LDAP Identity.
pub fn NewLDAPIdentity(stsEndpoint: &str, ldapUsername: &str, ldapPassword: &str) -> Result<Credentials> {
    if stsEndpoint == "" {
        return Err(anyhow!("STS endpoint cannot be empty"));
    }
    Ok(New(Box::new(LDAPIdentity { STSEndpoint: stsEndpoint.to_string(), LDAPUsername: ldapUsername.to_string(), LDAPPassword: ldapPassword.to_string(), ..Default::default() })))
}

// ---------------------------------------------------------------------------------------------
// IAM (EC2 / ECS / EKS web identity)

#[derive(Debug, Clone, Default)]
pub struct EKSIdentity {
    pub TokenFile: String,
    pub RoleARN: String,
    pub RoleSessionName: String,
}

#[derive(Debug, Clone, Default)]
pub struct Container {
    pub AuthorizationToken: String,
    pub AuthorizationTokenFile: String,
    pub CredentialsFullURI: String,
    pub CredentialsRelativeURI: String,
}

/// A IAM retrieves credentials from the EC2 service, and keeps track if
/// those credentials are expired. `C` is the HTTP client type of the Go API (unused).
pub struct IAM<C = ()> {
    pub Client: C,
    /// Custom endpoint to fetch IAM role credentials.
    pub Endpoint: String,
    /// Region configurable custom region for STS
    pub Region: String,
    /// Support for container authorization token support
    pub Container: Container,
    /// Support for EKS web identity
    pub EKSIdentity: EKSIdentity,
    pub expiry: Expiry,
}

impl<C: Default> Default for IAM<C> {
    fn default() -> Self {
        IAM { Client: C::default(), Endpoint: String::new(), Region: String::new(), Container: Container::default(), EKSIdentity: EKSIdentity::default(), expiry: Expiry::default() }
    }
}

fn jsonCredentials(body: &[u8]) -> Result<(Value, crate::domain::kernel::gotime::Time)> {
    let j: serde_json::Value = serde_json::from_slice(body)?;
    let s = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    if let Some(code) = j.get("Code").and_then(|v| v.as_str()) {
        if code != "Success" && code != "" {
            return Err(anyhow!("{}: {}", code, s("Message")));
        }
    }
    let token = if s("Token") != "" { s("Token") } else { s("SessionToken") };
    let exp = DateTime::parse_from_rfc3339(&s("Expiration")).map(|t| t.with_timezone(&Utc)).unwrap_or_else(|_| *(crate::domain::kernel::gotime::Now() + chrono::Duration::hours(1)));
    Ok((Value { AccessKeyID: s("AccessKeyId"), SecretAccessKey: s("SecretAccessKey"), SessionToken: token, SignerType: SignatureV4 }, crate::domain::kernel::gotime::Time(exp)))
}

impl<C: Send + Sync> IAM<C> {
    fn stsEndpoint(&self) -> String {
        let region = if self.Region != "" { self.Region.clone() } else { std::env::var("AWS_REGION").unwrap_or_default() };
        if region.starts_with("cn-") {
            format!("https://sts.{}.amazonaws.com.cn", region)
        } else if region != "" {
            format!("https://sts.{}.amazonaws.com", region)
        } else {
            "https://sts.amazonaws.com".to_string()
        }
    }

    fn retrieveEKS(&self, tokenFile: &str, roleARN: &str, sessionName: &str) -> Result<(Value, crate::domain::kernel::gotime::Time)> {
        let token = std::fs::read_to_string(tokenFile)?;
        let name = if sessionName != "" { sessionName.to_string() } else { format!("{}", crate::domain::kernel::gotime::Now().timestamp_nanos_opt().unwrap_or(0)) };
        let pairs: Vec<(&str, String)> = vec![
            ("Action", "AssumeRoleWithWebIdentity".into()),
            ("Version", stsVersion.into()),
            ("WebIdentityToken", token.trim().to_string()),
            ("RoleArn", roleARN.to_string()),
            ("RoleSessionName", name),
        ];
        stsTokenRequest(&self.stsEndpoint(), pairs, false)
    }

    fn retrieveContainer(&self) -> Result<(Value, crate::domain::kernel::gotime::Time)> {
        let c = &self.Container;
        let rel = if c.CredentialsRelativeURI != "" { c.CredentialsRelativeURI.clone() } else { std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").unwrap_or_default() };
        let full = if c.CredentialsFullURI != "" { c.CredentialsFullURI.clone() } else { std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").unwrap_or_default() };
        let url = if rel != "" { format!("http://169.254.170.2{}", rel) } else { full };
        let mut headers = Vec::new();
        let mut tok = if c.AuthorizationToken != "" { c.AuthorizationToken.clone() } else { std::env::var("AWS_CONTAINER_AUTHORIZATION_TOKEN").unwrap_or_default() };
        let tokFile = if c.AuthorizationTokenFile != "" { c.AuthorizationTokenFile.clone() } else { std::env::var("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE").unwrap_or_default() };
        if tok == "" && tokFile != "" {
            tok = std::fs::read_to_string(&tokFile)?.trim().to_string();
        }
        if tok != "" {
            headers.push(("Authorization".to_string(), tok));
        }
        let resp = blockingHTTP("GET", &url, headers, Vec::new(), Duration::from_secs(10))?;
        if resp.status != 200 {
            return Err(stsError(resp.status, &resp.body));
        }
        jsonCredentials(&resp.body)
    }

    fn retrieveEC2(&self) -> Result<(Value, crate::domain::kernel::gotime::Time)> {
        let endpoint = if self.Endpoint != "" { self.Endpoint.trim_end_matches('/').to_string() } else { "http://169.254.169.254".to_string() };
        // IMDSv2 token; fall back to IMDSv1 when unavailable.
        let mut hdrs: Vec<(String, String)> = Vec::new();
        if let Ok(r) = blockingHTTP("PUT", &format!("{}/latest/api/token", endpoint), vec![("X-aws-ec2-metadata-token-ttl-seconds".to_string(), "21600".to_string())], Vec::new(), Duration::from_secs(5)) {
            if r.status == 200 {
                hdrs.push(("X-aws-ec2-metadata-token".to_string(), String::from_utf8_lossy(&r.body).trim().to_string()));
            }
        }
        let list = blockingHTTP("GET", &format!("{}/latest/meta-data/iam/security-credentials/", endpoint), hdrs.clone(), Vec::new(), Duration::from_secs(10))?;
        if list.status != 200 {
            return Err(stsError(list.status, &list.body));
        }
        let role = String::from_utf8_lossy(&list.body).lines().next().unwrap_or("").trim().to_string();
        if role == "" {
            return Err(anyhow!("No IAM roles attached to this EC2 service"));
        }
        let resp = blockingHTTP("GET", &format!("{}/latest/meta-data/iam/security-credentials/{}", endpoint, role), hdrs, Vec::new(), Duration::from_secs(10))?;
        if resp.status != 200 {
            return Err(stsError(resp.status, &resp.body));
        }
        jsonCredentials(&resp.body)
    }
}

impl<C: Send + Sync> Provider for IAM<C> {
    fn Retrieve(&self) -> Result<Value> {
        let eksFile = if self.EKSIdentity.TokenFile != "" { self.EKSIdentity.TokenFile.clone() } else { std::env::var("AWS_WEB_IDENTITY_TOKEN_FILE").unwrap_or_default() };
        let eksRole = if self.EKSIdentity.RoleARN != "" { self.EKSIdentity.RoleARN.clone() } else { std::env::var("AWS_ROLE_ARN").unwrap_or_default() };
        let eksSession = if self.EKSIdentity.RoleSessionName != "" { self.EKSIdentity.RoleSessionName.clone() } else { std::env::var("AWS_ROLE_SESSION_NAME").unwrap_or_default() };
        let hasContainer = self.Container.CredentialsRelativeURI != "" || self.Container.CredentialsFullURI != "" || std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").is_ok() || std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").is_ok();
        let (v, exp) = if eksFile != "" && eksRole != "" {
            self.retrieveEKS(&eksFile, &eksRole, &eksSession)?
        } else if hasContainer {
            self.retrieveContainer()?
        } else {
            self.retrieveEC2()?
        };
        self.expiry.SetExpiration(exp, defaultExpiryWindow);
        Ok(v)
    }

    fn IsExpired(&self) -> bool {
        self.expiry.IsExpired()
    }
}

// NewIAM returns a pointer to a new Credentials object wrapping the IAM provider.
pub fn NewIAM(endpoint: &str) -> Credentials {
    New(Box::new(IAM::<()> { Endpoint: endpoint.to_string(), ..Default::default() }))
}
