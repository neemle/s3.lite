//! PORT OF go-src/internal/config/dns/operator_dns.go (240 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

pub const defaultOperatorContextTimeout: Duration = Duration::from_secs(10);
// ErrNotImplemented - Indicates the functionality which is not implemented
pub const ErrNotImplemented: &str = "The method is not implemented";

// OperatorDNS - represents dns config for s3.lite k8s operator.
pub struct OperatorDNS {
    pub httpClient: reqwest::Client,
    pub Endpoint: String,
    pub rootCAs: Option<Arc<rustls::RootCertStore>>, // *x509.CertPool
    pub username: String,
    pub password: String,
}

impl OperatorDNS {
    pub fn addAuthHeader(&self, r: &mut reqwest::Request) -> Result<()> {
        if self.username == "" || self.password == "" {
            return Ok(());
        }

        // jwt.StandardClaims{ExpiresAt: int64(15 * time.Minute), Issuer: c.username, Subject: config.EnvDNSWebhook}
        let claims = serde_json::json!({
            "exp": 15i64 * 60 * 1_000_000_000i64,
            "iss": self.username,
            "sub": config::EnvDNSWebhook,
        });

        let ss = crate::vendor::jwtgo::NewWithClaims(&*crate::vendor::jwtgo::SigningMethodHS512, &claims)
            .SignedString(self.password.as_bytes())?;

        r.headers_mut().insert(
            reqwest::header::AUTHORIZATION,
            reqwest::header::HeaderValue::from_str(&("Bearer ".to_string() + &ss))?,
        );
        Ok(())
    }

    pub fn endpoint(&self, bucket: &str, del: bool) -> Result<String> {
        let mut u = url::Url::parse(&self.Endpoint)?;
        // q := u.Query(); q.Add(..); u.RawQuery = q.Encode()
        // Go's Encode() sorts by key; "bucket" < "delete" so appending preserves order for the new keys.
        let mut pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        pairs.push(("bucket".to_string(), bucket.to_string()));
        pairs.push(("delete".to_string(), del.to_string()));
        pairs.sort_by(|a, b| a.0.cmp(&b.0)); // stable, like url.Values.Encode()
        u.query_pairs_mut().clear().extend_pairs(pairs.iter());
        Ok(u.to_string())
    }
}

#[async_trait::async_trait]
impl Store for OperatorDNS {
    // Put - Adds DNS entries into operator webhook server
    async fn Put(&self, bucket: &str) -> Result<()> {
        // ctx with defaultOperatorContextTimeout
        let e = match self.endpoint(bucket, false) {
            Ok(e) => e,
            Err(err) => return Err(newError(bucket, err)),
        };
        let mut req = match self.httpClient.post(e).timeout(defaultOperatorContextTimeout).build() {
            Ok(r) => r,
            Err(err) => return Err(newError(bucket, err.into())),
        };
        if let Err(err) = self.addAuthHeader(&mut req) {
            return Err(newError(bucket, err));
        }

        let resp = match self.httpClient.execute(req).await {
            Ok(r) => r,
            Err(err) => {
                if let Err(derr) = self.Delete(bucket).await {
                    return Err(newError(bucket, derr));
                }
                return Err(err.into());
            }
        };

        let status = resp.status();
        let contentLength = resp.content_length();
        if status != reqwest::StatusCode::OK {
            // io.Copy(&errorStringBuilder, io.LimitReader(resp.Body, resp.ContentLength))
            let n: usize = match contentLength {
                Some(n) => n as usize,
                None => 0, // ContentLength == -1 => LimitReader with negative N reads nothing
            };
            let body = resp.bytes().await.unwrap_or_default();
            let errorString = String::from_utf8_lossy(&body[..std::cmp::min(n, body.len())]).to_string();
            if status == reqwest::StatusCode::CONFLICT {
                return Err(anyhow::Error::new(ErrBucketConflict(super::Error { Bucket: bucket.to_string(), Err: anyhow!(errorString) })));
            }
            return Err(newError(bucket, anyhow!("service create for bucket {} failed with status {}, error {}", bucket, status, errorString)));
        }
        // defer xhttp.DrainBody(resp.Body)
        let _ = resp.bytes().await; // drain body
        Ok(())
    }

    // Delete - Removes DNS entries added in Put().
    async fn Delete(&self, bucket: &str) -> Result<()> {
        // ctx with defaultOperatorContextTimeout
        let e = self.endpoint(bucket, true)?;
        let mut req = self.httpClient.post(e).timeout(defaultOperatorContextTimeout).build()?;
        self.addAuthHeader(&mut req)?;
        let resp = self.httpClient.execute(req).await?;
        let status = resp.status();
        let _ = resp.bytes().await; // drain body
        if status != reqwest::StatusCode::OK {
            return Err(anyhow!("request to delete the service for bucket {}, failed with status {}", bucket, status));
        }
        Ok(())
    }

    // DeleteRecord - Removes a specific DNS entry
    // No Op for Operator because operator deals on with bucket entries
    async fn DeleteRecord(&self, record: SrvRecord) -> Result<()> {
        Err(anyhow!(ErrNotImplemented))
    }

    // Close closes the internal http client
    async fn Close(&self) -> Result<()> {
        Ok(())
    }

    // List - Retrieves list of DNS entries for the domain.
    // This is a No Op for Operator because, there is no intent to enforce global
    // namespace at s3.lite level with this DNS entry. The global namespace in
    // enforced by the Kubernetes Operator
    async fn List(&self) -> Result<HashMap<String, Vec<SrvRecord>>> {
        Err(anyhow!(ErrNotImplemented))
    }

    // Get - Retrieves DNS records for a bucket.
    // This is a No Op for Operator because, there is no intent to enforce global
    // namespace at s3.lite level with this DNS entry. The global namespace in
    // enforced by the Kubernetes Operator
    async fn Get(&self, bucket: &str) -> Result<Vec<SrvRecord>> {
        Err(anyhow!(ErrNotImplemented))
    }

    // String stringer name for this implementation of dns.Store
    fn String(&self) -> String {
        "webhookDNS".to_string()
    }
}

pub fn newError(bucket: &str, err: anyhow::Error) -> anyhow::Error {
    let e = super::Error { Bucket: bucket.to_string(), Err: err };
    if e.Err.to_string().contains("invalid bucket name") {
        return anyhow::Error::new(ErrInvalidBucketName(e));
    }
    anyhow::Error::new(e)
}

// OperatorOption - functional options pattern style for OperatorDNS
pub type OperatorOption = Box<dyn Fn(&mut OperatorDNS) + Send + Sync>;

// Authentication - custom username and password for authenticating at the endpoint
pub fn Authentication(username: String, password: String) -> OperatorOption {
    Box::new(move |args: &mut OperatorDNS| {
        args.username = username.clone();
        args.password = password.clone();
    })
}

// RootCAs - add custom trust certs pool
pub fn RootCAs(certPool: Arc<rustls::RootCertStore>) -> OperatorOption {
    Box::new(move |args: &mut OperatorDNS| {
        args.rootCAs = Some(certPool.clone());
    })
}

// NewOperatorDNS - initialize a new K8S Operator DNS set/unset values.
pub fn NewOperatorDNS(endpoint: &str, setters: Vec<OperatorOption>) -> Result<Arc<dyn Store>> {
    if endpoint == "" {
        return Err(anyhow!("invalid argument"));
    }

    let mut args = OperatorDNS {
        httpClient: reqwest::Client::new(),
        Endpoint: endpoint.to_string(),
        rootCAs: None,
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
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .tcp_keepalive(Duration::from_secs(5));
    if let Some(rootCAs) = &args.rootCAs {
        // an explicit crypto provider: `ClientConfig::builder()` panics when the process has not installed one
        let tlsCfg = s3lite_http::internal::http::RootsClientConfig((**rootCAs).clone());
        builder = builder.use_preconfigured_tls(tlsCfg);
    }
    args.httpClient = builder.build()?;
    Ok(Arc::new(args))
}
