//! PORT OF go-src/internal/config/policy/opa/config.go (230 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::pkg::policy;

// Env IAM OPA URL
pub const URL: &str = "url";
pub const AUTH_TOKEN: &str = "auth_token";

pub(crate) const ENV_POLICY_OPA_URL: &str = "S3LITE_POLICY_OPA_URL";
pub(crate) const ENV_POLICY_OPA_AUTH_TOKEN: &str = "S3LITE_POLICY_OPA_AUTH_TOKEN";

// DefaultKVS - default config for OPA config
pub static DEFAULT_KVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: URL.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
        config::KV {
            key: AUTH_TOKEN.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
    ])
});

// Args opa general purpose policy engine configuration.
// TODO(port): Transport is http.RoundTripper in Go; mapped to a reqwest client.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Args {
    #[serde(rename = "url")]
    pub url: Option<xnet::URL>,
    #[serde(rename = "authToken")]
    pub auth_token: String,
    #[serde(skip)]
    pub transport: Option<reqwest::Client>,
    #[serde(skip)]
    pub close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,
}

impl Args {
    // Validate - validate opa configuration params.
    pub async fn ensure_valid(&self) -> Result<()> {
        let client = self.transport.as_ref().cloned().unwrap_or_else(reqwest::Client::new); // None: http.DefaultTransport
        let mut request = client
            .post(self.url.as_ref().ok_or_else(|| anyhow!("nil url"))?.string())
            .body(Vec::<u8>::new());

        request = request.header("Content-Type", "application/json");
        if self.auth_token != "" {
            request = request.header("Authorization", self.auth_token.clone());
        }

        let response = request.send().await?;
        if let Some(f) = &self.close_resp_fn {
            f(response);
        }

        Ok(())
    }

    // UnmarshalJSON - decodes JSON data.
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        // subtype to avoid recursive call to UnmarshalJSON()
        type SubArgs = Args;
        let so: SubArgs = serde_json::from_slice(data)?;

        let oa = so;
        if oa.url.as_ref().is_none_or(|url| url.string() == "") {
            *self = oa;
            return Ok(());
        }

        *self = oa;
        Ok(())
    }
}

// Opa - implements opa policy agent calls.
pub struct Opa {
    args: Args,
    client: reqwest::Client,
}

// Enabled returns if opa is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    kvs.get_value(URL) != ""
}

// LookupConfig lookup Opa from config, override with any ENVs.
pub async fn lookup_config(kv: &config::KVS, transport: Option<reqwest::Client>, close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>) -> Result<Args> {
    let mut args = Args::default();

    config::check_valid_keys(config::POLICY_OPA_SUB_SYS, kv, &DEFAULT_KVS, &[])?;

    let mut opa_url = env::get_value(ENV_IAM_OPA_URL, "");
    if opa_url == "" {
        opa_url = env::get_value(ENV_POLICY_OPA_URL, &kv.get_value(URL));
        if opa_url == "" {
            return Ok(args);
        }
    }
    let mut auth_token = env::get_value(ENV_IAM_OPA_AUTH_TOKEN, "");
    if auth_token == "" {
        auth_token = env::get_value(ENV_POLICY_OPA_AUTH_TOKEN, &kv.get_value(AUTH_TOKEN));
    }

    let parsed_url = xnet::parse_httpurl(&opa_url)?;
    args = Args {
        url: Some(parsed_url),
        auth_token: auth_token,
        transport: transport,
        close_resp_fn: close_resp_fn,
    };
    args.ensure_valid().await?;
    Ok(args)
}

// New - initializes opa policy engine connector.
pub fn new(args: Args) -> Option<Opa> {
    // No opa args.
    if args.url.as_ref().is_none_or(|url| url.scheme == "" && args.auth_token == "") {
        return None;
    }
    let client = args.transport.as_ref().cloned().unwrap_or_else(reqwest::Client::new); // None: http.DefaultTransport
    Some(Opa {
        args: args,
        client: client,
    })
}

impl Opa {
    // IsAllowed - checks given policy args is allowed to continue the REST API.
    // (Go: method on *Opa, nil receiver => false; here callers use Option<Opa>.)
    pub async fn is_allowed(&self, args: policy::Args) -> Result<bool> {
        // OPA input
        let mut body: HashMap<String, serde_json::Value> = HashMap::new();
        body.insert("input".to_string(), serde_json::to_value(&args)?);

        let input_bytes = serde_json::to_vec(&body)?;

        let mut request = self
            .client
            .post(self.args.url.as_ref().unwrap().string())
            .body(input_bytes);

        request = request.header("Content-Type", "application/json");
        if self.args.auth_token != "" {
            request = request.header("Authorization", self.args.auth_token.clone());
        }

        let response = request.send().await?;
        // TODO(port): defer o.args.CloseRespFn(resp.Body) -- body is consumed below.

        // Read the body to be saved later.
        let opa_resp_bytes = response.bytes().await?;
        decode_decision(&opa_resp_bytes)
    }
}

// Handle large OPA responses when OPA URL is of
// form http://localhost:8181/v1/data/httpapi/authz
#[derive(Deserialize)]
#[serde(rename = "opaResultAllow_Result")]
struct OpaResultAllowResult {
    #[serde(rename = "allow")]
    allow: bool,
}
#[derive(Deserialize)]
#[serde(rename = "opaResultAllow")]
struct OpaResultAllow {
    #[serde(rename = "result")]
    result: OpaResultAllowResult,
}

// Handle simpler OPA responses when OPA URL is of
// form http://localhost:8181/v1/data/httpapi/authz/allow
#[derive(Deserialize)]
#[serde(rename = "opaResult")]
struct OpaResult {
    #[serde(rename = "result")]
    result: bool,
}

// decodeDecision - the decision of an OPA response, in either of the two forms.
fn decode_decision(opa_resp_bytes: &[u8]) -> Result<bool> {
    match serde_json::from_slice::<OpaResult>(opa_resp_bytes) {
        Err(_) => {
            let result_allow: OpaResultAllow = serde_json::from_slice(opa_resp_bytes)?;
            Ok(result_allow.result.allow)
        }
        Ok(result) => Ok(result.result),
    }
}
