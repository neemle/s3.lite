//! PORT OF go-src/internal/config/dns/operator_dns.go (240 lines)
#![warn(unused_must_use)]
use crate::internal::config::dns::etcd_dns::DnsError;
use crate::internal::config::dns::store::{ErrBucketConflict, ErrInvalidBucketName, Store};
use crate::internal::config::dns::types::SrvRecord;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use crate::internal::config;

#[cfg(test)]
#[path = "operator_dns_tests.rs"]
mod tests;

pub const DEFAULT_OPERATOR_CONTEXT_TIMEOUT: Duration = Duration::from_secs(10);

// OperatorDNS - represents dns config for s3.lite k8s operator.
pub struct OperatorDNS {
    pub http_client: reqwest::Client,
    pub endpoint: String,
    pub root_c_as: Option<Arc<rustls::RootCertStore>>, // *x509.CertPool
    pub username: String,
    pub password: String,
}

impl OperatorDNS {
    pub(crate) fn add_auth_header(&self, request: &mut reqwest::Request) {
        if self.username == "" || self.password == "" {
            return;
        }

        // jwt.StandardClaims{ExpiresAt: int64(15 * time.Minute), Issuer: c.username, Subject: config.EnvDNSWebhook}
        let claims = serde_json::json!({
            "exp": 15i64 * 60 * 1_000_000_000i64,
            "iss": self.username,
            "sub": config::ENV_DNS_WEBHOOK,
        });

        let header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512);
        // claims of plain strings and numbers always encode, and the token is made of base64url and dots: a valid header value
        let ss = jsonwebtoken::encode(&header, &claims, &jsonwebtoken::EncodingKey::from_secret(self.password.as_bytes())).unwrap_or_default();
        let bearer = reqwest::header::HeaderValue::from_str(&("Bearer ".to_string() + &ss)).ok();
        request.headers_mut().extend(bearer.map(|value| (reqwest::header::AUTHORIZATION, value)));
    }

    pub fn endpoint(&self, bucket: &str, del: bool) -> Result<String> {
        Ok(self.endpoint_url(bucket, del)?.to_string())
    }

    fn endpoint_url(&self, bucket: &str, del: bool) -> Result<url::Url> {
        let mut url = url::Url::parse(&self.endpoint)?;
        // q := u.Query(); q.Add(..); u.RawQuery = q.Encode()
        // Go's Encode() sorts by key; "bucket" < "delete" so appending preserves order for the new keys.
        let mut pairs: Vec<(String, String)> = url.query_pairs().map(|(k, value)| (k.into_owned(), value.into_owned())).collect();
        pairs.push(("bucket".to_string(), bucket.to_string()));
        pairs.push(("delete".to_string(), del.to_string()));
        pairs.sort_by(|left, right| left.0.cmp(&right.0)); // stable, like url.Values.Encode()
        url.query_pairs_mut().clear().extend_pairs(pairs.iter());
        Ok(url)
    }

    // The POST request that adds (`del` false) or removes (`del` true) the DNS entry of a bucket.
    fn request(&self, bucket: &str, del: bool) -> Result<reqwest::Request> {
        let mut req = reqwest::Request::new(reqwest::Method::POST, self.endpoint_url(bucket, del)?);
        *req.timeout_mut() = Some(DEFAULT_OPERATOR_CONTEXT_TIMEOUT);
        self.add_auth_header(&mut req);
        Ok(req)
    }

    async fn put_with<Fut>(&self, bucket: &str, execute: impl Fn(reqwest::Request) -> Fut) -> Result<()>
    where
        Fut: Future<Output = Result<reqwest::Response>>,
    {
        // ctx with defaultOperatorContextTimeout
        let req = self.request(bucket, false).map_err(|error| new_error(bucket, error))?;
        let response = match execute(req).await {
            Ok(value) => value,
            // A failed send removes the entry again. An error during removal takes precedence.
            Err(error) => {
                let failure = match self.delete_with(bucket, &execute).await {
                    Ok(()) => error,
                    Err(delete_error) => new_error(bucket, delete_error),
                };
                return Err(failure);
            }
        };

        if response.status() != reqwest::StatusCode::OK {
            return Err(put_status_error(bucket, response).await);
        }
        // defer xhttp.DrainBody(resp.Body)
        let _ = response.bytes().await; // drain body
        Ok(())
    }

    async fn delete_with<Fut>(&self, bucket: &str, execute: impl FnOnce(reqwest::Request) -> Fut) -> Result<()>
    where
        Fut: Future<Output = Result<reqwest::Response>>,
    {
        // ctx with defaultOperatorContextTimeout
        let req = self.request(bucket, true)?;
        let response = execute(req).await?;
        let status = response.status();
        let _ = response.bytes().await; // drain body
        if status != reqwest::StatusCode::OK {
            return Err(anyhow!("request to delete the service for bucket {bucket}, failed with status {status}"));
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl Store for OperatorDNS {
    // Put - Adds DNS entries into operator webhook server
    async fn put(&self, bucket: &str) -> Result<()> {
        self.put_with(bucket, |request| async move {
            self.http_client.execute(request).await.map_err(Into::into)
        }).await
    }

    // Delete - Removes DNS entries added in Put().
    async fn delete(&self, bucket: &str) -> Result<()> {
        self.delete_with(bucket, |request| async move {
            self.http_client.execute(request).await.map_err(Into::into)
        }).await
    }

    // DeleteRecord - Removes a specific DNS entry
    // No Op for Operator because operator deals on with bucket entries
    async fn delete_record(&self, _record: SrvRecord) -> Result<()> {
        Err(anyhow::Error::new(DnsError::NotImplemented))
    }

    // Close closes the internal http client
    async fn close(&self) -> Result<()> {
        Ok(())
    }

    // List - Retrieves list of DNS entries for the domain.
    // This is a No Op for Operator because, there is no intent to enforce global
    // namespace at s3.lite level with this DNS entry. The global namespace in
    // enforced by the Kubernetes Operator
    async fn list_all(&self) -> Result<HashMap<String, Vec<SrvRecord>>> {
        Err(anyhow::Error::new(DnsError::NotImplemented))
    }

    // Get - Retrieves DNS records for a bucket.
    // This is a No Op for Operator because, there is no intent to enforce global
    // namespace at s3.lite level with this DNS entry. The global namespace in
    // enforced by the Kubernetes Operator
    async fn get_value(&self, _bucket: &str) -> Result<Vec<SrvRecord>> {
        Err(anyhow::Error::new(DnsError::NotImplemented))
    }

    // String stringer name for this implementation of dns.Store
    fn string(&self) -> String {
        "webhookDNS".to_string()
    }
}

pub fn new_error(bucket: &str, err: anyhow::Error) -> anyhow::Error {
    let error = super::Error { bucket: bucket.to_string(), err: err };
    if error.err.to_string().contains("invalid bucket name") {
        return anyhow::Error::new(ErrInvalidBucketName(error));
    }
    anyhow::Error::new(error)
}

// OperatorOption - functional options pattern style for OperatorDNS
pub type OperatorOption = Box<dyn Fn(&mut OperatorDNS) + Send + Sync>;

// Authentication - custom username and password for authenticating at the endpoint
pub fn authentication(username: String, password: String) -> OperatorOption {
    Box::new(move |args: &mut OperatorDNS| {
        args.username = username.clone();
        args.password = password.clone();
    })
}

// RootCAs - add custom trust certs pool
pub fn root_c_as(cert_pool: Arc<rustls::RootCertStore>) -> OperatorOption {
    Box::new(move |args: &mut OperatorDNS| {
        args.root_c_as = Some(cert_pool.clone());
    })
}

// NewOperatorDNS - initialize a new K8S Operator DNS set/unset values.
pub fn new_operator_dns(endpoint: &str, setters: Vec<OperatorOption>) -> Result<Arc<dyn Store>> {
    new_operator_dns_with(reqwest::Client::builder(), endpoint, setters)
}

// NewOperatorDNS over the builder of the HTTP client the caller prepared (a builder that cannot build is an error).
pub fn new_operator_dns_with(builder: reqwest::ClientBuilder, endpoint: &str, setters: Vec<OperatorOption>) -> Result<Arc<dyn Store>> {
    if endpoint == "" {
        return Err(anyhow!("invalid argument"));
    }

    let mut args = OperatorDNS {
        http_client: reqwest::Client::new(),
        endpoint: endpoint.to_string(),
        root_c_as: None,
        username: String::new(),
        password: String::new(),
    };
    for setter in &setters {
        setter(&mut args);
    }
    // Proxy: http.ProxyFromEnvironment (reqwest default), DialContext timeout 3s / keepalive 5s,
    // ResponseHeaderTimeout/TLSHandshakeTimeout/ExpectContinueTimeout 3s,
    // Go net/http automatically unzip if content-type is
    // gzip disable this feature, as we are always interested
    // in raw stream.
    // TODO(port): ResponseHeaderTimeout, TLSHandshakeTimeout, ExpectContinueTimeout and DisableCompression have no direct reqwest equivalent here
    let mut builder = builder
        .connect_timeout(Duration::from_secs(3))
        .tcp_keepalive(Duration::from_secs(5));
    if let Some(root_c_as) = &args.root_c_as {
        // an explicit crypto provider: `ClientConfig::builder()` panics when the process has not installed one
        let tls_cfg = s3lite_http::internal::http::roots_client_config((**root_c_as).clone());
        builder = builder.use_preconfigured_tls(tls_cfg);
    }
    args.http_client = builder.build()?;
    Ok(Arc::new(args))
}

// The error of a Put the operator answered with a status other than 200.
async fn put_status_error(bucket: &str, resp: reqwest::Response) -> anyhow::Error {
    let status = resp.status();
    // io.Copy(&errorStringBuilder, io.LimitReader(resp.Body, resp.ContentLength))
    // ContentLength == -1 => LimitReader with negative N reads nothing
    let n = resp.content_length().unwrap_or(0) as usize;
    let body = resp.bytes().await.unwrap_or_default();
    let error_string = String::from_utf8_lossy(&body[..std::cmp::min(n, body.len())]).to_string();
    if status == reqwest::StatusCode::CONFLICT {
        return anyhow::Error::new(ErrBucketConflict(super::Error { bucket: bucket.to_string(), err: anyhow!(error_string) }));
    }
    new_error(bucket, anyhow!("service create for bucket {bucket} failed with status {status}, error {error_string}"))
}
