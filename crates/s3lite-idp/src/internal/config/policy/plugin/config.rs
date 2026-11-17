//! PORT OF go-src/internal/config/policy/plugin/config.go (250 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::net as xnet;
use crate::pkg::policy;

// Authorization Plugin config and env variables
pub const URL: &str = "url";
pub const AuthToken: &str = "auth_token";
pub const EnableHTTP2: &str = "enable_http2";

pub const EnvPolicyPluginURL: &str = "S3LITE_POLICY_PLUGIN_URL";
pub const EnvPolicyPluginAuthToken: &str = "S3LITE_POLICY_PLUGIN_AUTH_TOKEN";
pub const EnvPolicyPluginEnableHTTP2: &str = "S3LITE_POLICY_PLUGIN_ENABLE_HTTP2";

// DefaultKVS - default config for Authz plugin config
pub static DefaultKVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            Key: URL.to_string(),
            Value: String::new(),
            ..Default::default()
        },
        config::KV {
            Key: AuthToken.to_string(),
            Value: String::new(),
            ..Default::default()
        },
        config::KV {
            Key: EnableHTTP2.to_string(),
            Value: "off".to_string(),
            ..Default::default()
        },
    ])
});

// Args for general purpose policy engine configuration.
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
        let client = self.Transport.as_ref().cloned().unwrap_or_else(reqwest::Client::new); // None: http.DefaultTransport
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
        if oa.URL.as_ref().is_none_or(|u| u.String() == "") {
            *self = oa;
            return Ok(());
        }

        *self = oa;
        Ok(())
    }
}

// AuthZPlugin - implements opa policy agent calls.
pub struct AuthZPlugin {
    args: Args,
    client: reqwest::Client,
}

// Enabled returns if AuthZPlugin is enabled.
pub fn Enabled(kvs: &config::KVS) -> bool {
    kvs.Get(URL) != ""
}

// buildTransport - the HTTP client of the plugin.
// Go starts from the server's default `ConnSettings` and overwrites `EnableHTTP2` from the config; the other
// settings do not back a reqwest client, so the caller does not pass them (cut of the config::policy -> http edge).
fn buildTransport(enableHTTP2: bool) -> Result<reqwest::Client> {
    let mut transportBuilder = reqwest::Client::builder().connect_timeout(Duration::from_secs(60));
    if !enableHTTP2 {
        transportBuilder = transportBuilder.http1_only();
    }
    Ok(transportBuilder.build()?)
}

// LookupConfig lookup AuthZPlugin from config, override with any ENVs.
pub async fn LookupConfig(s: &config::Config, closeRespFn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>) -> Result<Args> {
    let mut args = Args::default();

    s.CheckValidKeys(config::PolicyPluginSubSys, &[])?;

    let getCfg = |cfgParam: &str| -> String {
        // As parameters are already validated, we skip checking
        // if the config param was found.
        let (val, _, _) = s.ResolveConfigParam(config::PolicyPluginSubSys, config::Default, cfgParam, false);
        val
    };

    let pluginURL = getCfg(URL);
    if pluginURL == "" {
        return Ok(args);
    }

    let u = xnet::ParseHTTPURL(&pluginURL)?;

    let mut enableHTTP2 = false;
    let v = getCfg(EnableHTTP2);
    if v != "" {
        enableHTTP2 = config::ParseBool(&v)?;
    }
    let transport = buildTransport(enableHTTP2)?;

    args = Args {
        URL: Some(u),
        AuthToken: getCfg(AuthToken),
        Transport: Some(transport),
        CloseRespFn: closeRespFn,
    };
    args.Validate().await?;
    Ok(args)
}

// New - initializes Authorization Management Plugin.
pub fn New(args: Args) -> Option<AuthZPlugin> {
    if args.URL.as_ref().is_none_or(|u| u.Scheme == "" && args.AuthToken == "") {
        return None;
    }
    let client = args.Transport.as_ref().cloned().unwrap_or_else(reqwest::Client::new); // None: http.DefaultTransport
    Some(AuthZPlugin {
        args: args,
        client: client,
    })
}

impl AuthZPlugin {
    // IsAllowed - checks given policy args is allowed to continue the REST API.
    pub async fn IsAllowed(&self, args: policy::Args) -> Result<bool> {
        self.IsAllowedContext(tokio_util::sync::CancellationToken::new(), args).await
    }

    // IsAllowedContext requires an explicit decision from a successful response.
    // The timeout also bounds a server that accepts a connection but never replies.
    // (Go: nil receiver => false; here callers use Option<AuthZPlugin>.)
    pub async fn IsAllowedContext(&self, ctx: tokio_util::sync::CancellationToken, args: policy::Args) -> Result<bool> {
        // TODO(port): context.WithTimeout(ctx, time.Minute) -- bounded by tokio timeout below, ctx cancellation ignored.
        tokio::time::timeout(Duration::from_secs(60), self.isAllowedInner(args))
            .await
            .unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
    }

    async fn isAllowedInner(&self, args: policy::Args) -> Result<bool> {
        // Access Management Plugin Input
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

        let mut resp = req.send().await?;
        // TODO(port): defer o.args.CloseRespFn(resp.Body)

        let sc = resp.status().as_u16();
        if !(200..300).contains(&sc) {
            return Err(anyhow!("authorization plugin returned HTTP {}", sc));
        }
        // Bound input and reject trailing data as well as absent/null decisions.
        decodeDecision(&readBounded(&mut resp).await?)
    }
}

// readBounded - the body of the response, at most 1 MiB of it.
async fn readBounded(resp: &mut reqwest::Response) -> Result<Vec<u8>> {
    let mut data: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        data.extend_from_slice(&chunk);
        if data.len() > (1 << 20) + 1 {
            data.truncate((1 << 20) + 1);
            break;
        }
    }
    if data.len() > (1 << 20) {
        return Err(anyhow!("authorization plugin response is too large"));
    }
    Ok(data)
}

#[derive(Deserialize)]
struct resultT {
    #[serde(rename = "result")]
    Result: Box<serde_json::value::RawValue>,
}

#[derive(Deserialize)]
struct nestedT {
    #[serde(rename = "allow")]
    Allow: Option<bool>,
}

// decodeDecision - the boolean decision of a plugin response: `{"result": true}` or `{"result": {"allow": true}}`.
fn decodeDecision(data: &[u8]) -> Result<bool> {
    let result: resultT = serde_json::from_slice(data)?;
    // TODO(port): needs serde_json "raw_value" feature; alternatively use serde_json::Value.
    if let Ok(Some(allowed)) = serde_json::from_str::<Option<bool>>(result.Result.get()) {
        return Ok(allowed);
    }
    if let Ok(nested) = serde_json::from_str::<nestedT>(result.Result.get())
        && let Some(a) = nested.Allow
    {
        return Ok(a);
    }
    Err(anyhow!("authorization plugin response has no boolean decision"))
}
