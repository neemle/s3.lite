//! PORT OF go-src/internal/config/policy/opa/config.go (230 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::pkg::net as xnet;
use crate::pkg::policy;

// Env IAM OPA URL
pub const URL: &str = "url";
pub const AuthToken: &str = "auth_token";

pub const EnvPolicyOpaURL: &str = "S3LITE_POLICY_OPA_URL";
pub const EnvPolicyOpaAuthToken: &str = "S3LITE_POLICY_OPA_AUTH_TOKEN";

// DefaultKVS - default config for OPA config
pub static DefaultKVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            Key: URL.to_string(),
            Value: "".to_string(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
        config::KV {
            Key: AuthToken.to_string(),
            Value: "".to_string(),
            HiddenIfEmpty: true,
            ..Default::default()
        },
    ])
});

// Args opa general purpose policy engine configuration.
// TODO(port): Transport is http.RoundTripper in Go; mapped to a reqwest client.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Args {
    #[serde(rename = "url")]
    pub URL: Option<xnet::URL>,
    #[serde(rename = "authToken")]
    pub AuthToken: String,
    #[serde(skip)]
    pub Transport: Option<reqwest::Client>,
    #[serde(skip)]
    pub CloseRespFn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,
}

impl Args {
    // Validate - validate opa configuration params.
    pub async fn Validate(&self) -> Result<()> {
        let client = match &self.Transport {
            Some(c) => c.clone(),
            None => reqwest::Client::new(),
        };
        let mut req = client
            .post(self.URL.as_ref().ok_or_else(|| anyhow!("nil url"))?.String())
            .body(Vec::<u8>::new());

        req = req.header("Content-Type", "application/json");
        if self.AuthToken != "" {
            req = req.header("Authorization", self.AuthToken.clone());
        }

        let resp = req.send().await?;
        if let Some(f) = &self.CloseRespFn {
            f(resp);
        }

        Ok(())
    }

    // UnmarshalJSON - decodes JSON data.
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        // subtype to avoid recursive call to UnmarshalJSON()
        type subArgs = Args;
        let so: subArgs = serde_json::from_slice(data)?;

        let oa = so;
        if oa.URL.is_none() || oa.URL.as_ref().unwrap().String() == "" {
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
pub fn Enabled(kvs: &config::KVS) -> bool {
    kvs.Get(URL) != ""
}

// LookupConfig lookup Opa from config, override with any ENVs.
pub async fn LookupConfig(kv: &config::KVS, transport: Option<reqwest::Client>, closeRespFn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>) -> Result<Args> {
    let mut args = Args::default();

    config::CheckValidKeys(config::PolicyOPASubSys, kv, &DefaultKVS, &[])?;

    let mut opaURL = env::Get(EnvIamOpaURL, "");
    if opaURL == "" {
        opaURL = env::Get(EnvPolicyOpaURL, &kv.Get(URL));
        if opaURL == "" {
            return Ok(args);
        }
    }
    let mut authToken = env::Get(EnvIamOpaAuthToken, "");
    if authToken == "" {
        authToken = env::Get(EnvPolicyOpaAuthToken, &kv.Get(AuthToken));
    }

    let u = xnet::ParseHTTPURL(&opaURL)?;
    args = Args {
        URL: Some(u),
        AuthToken: authToken,
        Transport: transport,
        CloseRespFn: closeRespFn,
    };
    args.Validate().await?;
    Ok(args)
}

// New - initializes opa policy engine connector.
pub fn New(args: Args) -> Option<Opa> {
    // No opa args.
    if args.URL.is_none() || (args.URL.as_ref().unwrap().Scheme == "" && args.AuthToken == "") {
        return None;
    }
    let client = match &args.Transport {
        Some(c) => c.clone(),
        None => reqwest::Client::new(),
    };
    Some(Opa {
        args: args,
        client: client,
    })
}

impl Opa {
    // IsAllowed - checks given policy args is allowed to continue the REST API.
    // (Go: method on *Opa, nil receiver => false; here callers use Option<Opa>.)
    pub async fn IsAllowed(&self, args: policy::Args) -> Result<bool> {
        // OPA input
        let mut body: HashMap<String, serde_json::Value> = HashMap::new();
        body.insert("input".to_string(), serde_json::to_value(&args)?);

        let inputBytes = serde_json::to_vec(&body)?;

        let mut req = self
            .client
            .post(self.args.URL.as_ref().unwrap().String())
            .body(inputBytes);

        req = req.header("Content-Type", "application/json");
        if self.args.AuthToken != "" {
            req = req.header("Authorization", self.args.AuthToken.clone());
        }

        let resp = req.send().await?;
        // TODO(port): defer o.args.CloseRespFn(resp.Body) -- body is consumed below.

        // Read the body to be saved later.
        let opaRespBytes = resp.bytes().await?;

        // Handle large OPA responses when OPA URL is of
        // form http://localhost:8181/v1/data/httpapi/authz
        #[derive(Deserialize)]
        struct opaResultAllow_Result {
            #[serde(rename = "allow")]
            Allow: bool,
        }
        #[derive(Deserialize)]
        struct opaResultAllow {
            #[serde(rename = "result")]
            Result: opaResultAllow_Result,
        }

        // Handle simpler OPA responses when OPA URL is of
        // form http://localhost:8181/v1/data/httpapi/authz/allow
        #[derive(Deserialize)]
        struct opaResult {
            #[serde(rename = "result")]
            Result: bool,
        }

        match serde_json::from_slice::<opaResult>(&opaRespBytes) {
            Err(_) => {
                let resultAllow: opaResultAllow = serde_json::from_slice(&opaRespBytes)?;
                return Ok(resultAllow.Result.Allow);
            }
            Ok(result) => Ok(result.Result),
        }
    }
}
