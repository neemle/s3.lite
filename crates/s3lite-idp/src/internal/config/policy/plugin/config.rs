//! PORT OF go-src/internal/config/policy/plugin/config.go (250 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::net as xnet;
use crate::pkg::policy;

// Authorization Plugin config and env variables
pub const URL: &str = "url";
pub const AUTH_TOKEN: &str = "auth_token";
pub const ENABLE_HTTP2: &str = "enable_http2";


// DefaultKVS - default config for Authz plugin config
pub static DEFAULT_KVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: URL.to_string(),
            value: String::new(),
            ..Default::default()
        },
        config::KV {
            key: AUTH_TOKEN.to_string(),
            value: String::new(),
            ..Default::default()
        },
        config::KV {
            key: ENABLE_HTTP2.to_string(),
            value: "off".to_string(),
            ..Default::default()
        },
    ])
});

// Args for general purpose policy engine configuration.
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

// AuthZPlugin - implements opa policy agent calls.
pub struct AuthZPlugin {
    args: Args,
    client: reqwest::Client,
}

// Enabled returns if AuthZPlugin is enabled.
pub fn enabled(kvs: &config::KVS) -> bool {
    kvs.get_value(URL) != ""
}

// buildTransport - the HTTP client of the plugin.
// Go starts from the server's default `ConnSettings` and overwrites `EnableHTTP2` from the config; the other
// settings do not back a reqwest client, so the caller does not pass them (cut of the config::policy -> http edge).
fn build_transport(enable_http2: bool) -> Result<reqwest::Client> {
    let mut transport_builder = reqwest::Client::builder().connect_timeout(Duration::from_secs(60));
    if !enable_http2 {
        transport_builder = transport_builder.http1_only();
    }
    Ok(transport_builder.build()?)
}

// LookupConfig lookup AuthZPlugin from config, override with any ENVs.
pub async fn lookup_config(server_config: &config::Config, close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>) -> Result<Args> {
    let mut args = Args::default();

    server_config.check_valid_keys(config::POLICY_PLUGIN_SUB_SYS, &[])?;

    let get_cfg = |cfg_param: &str| -> String {
        // As parameters are already validated, we skip checking
        // if the config param was found.
        let (value, _, _) = server_config.resolve_config_param(config::POLICY_PLUGIN_SUB_SYS, config::DEFAULT, cfg_param, false);
        value
    };

    let plugin_url = get_cfg(URL);
    if plugin_url == "" {
        return Ok(args);
    }

    let parsed_url = xnet::parse_httpurl(&plugin_url)?;

    let mut enable_http2 = false;
    let http2 = get_cfg(ENABLE_HTTP2);
    if http2 != "" {
        enable_http2 = config::parse_bool(&http2)?;
    }
    let transport = build_transport(enable_http2)?;

    args = Args {
        url: Some(parsed_url),
        auth_token: get_cfg(AUTH_TOKEN),
        transport: Some(transport),
        close_resp_fn: close_resp_fn,
    };
    args.ensure_valid().await?;
    Ok(args)
}

// New - initializes Authorization Management Plugin.
pub fn new(args: Args) -> Option<AuthZPlugin> {
    if args.url.as_ref().is_none_or(|url| url.scheme == "" && args.auth_token == "") {
        return None;
    }
    let client = args.transport.as_ref().cloned().unwrap_or_else(reqwest::Client::new); // None: http.DefaultTransport
    Some(AuthZPlugin {
        args: args,
        client: client,
    })
}

impl AuthZPlugin {
    // IsAllowed - checks given policy args is allowed to continue the REST API.
    pub async fn is_allowed(&self, args: policy::Args) -> Result<bool> {
        self.is_allowed_context(tokio_util::sync::CancellationToken::new(), args).await
    }

    // IsAllowedContext requires an explicit decision from a successful response.
    // The timeout also bounds a server that accepts a connection but never replies.
    // (Go: nil receiver => false; here callers use Option<AuthZPlugin>.)
    pub async fn is_allowed_context(&self, _ctx: tokio_util::sync::CancellationToken, args: policy::Args) -> Result<bool> {
        // TODO(port): context.WithTimeout(ctx, time.Minute) -- bounded by tokio timeout below, ctx cancellation ignored.
        tokio::time::timeout(Duration::from_secs(60), self.is_allowed_inner(args))
            .await
            .unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
    }

    async fn is_allowed_inner(&self, args: policy::Args) -> Result<bool> {
        // Access Management Plugin Input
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

        let mut response = request.send().await?;
        // TODO(port): defer o.args.CloseRespFn(resp.Body)

        let sc = response.status().as_u16();
        if !(200..300).contains(&sc) {
            return Err(anyhow!("authorization plugin returned HTTP {}", sc));
        }
        // Bound input and reject trailing data as well as absent/null decisions.
        decode_decision(&read_bounded(&mut response).await?)
    }
}

// readBounded - the body of the response, at most 1 MiB of it.
async fn read_bounded(resp: &mut reqwest::Response) -> Result<Vec<u8>> {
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
#[serde(rename = "resultT")]
struct ResultT {
    #[serde(rename = "result")]
    result: Box<serde_json::value::RawValue>,
}

#[derive(Deserialize)]
#[serde(rename = "nestedT")]
struct NestedT {
    #[serde(rename = "allow")]
    allow: Option<bool>,
}

// decodeDecision - the boolean decision of a plugin response: `{"result": true}` or `{"result": {"allow": true}}`.
fn decode_decision(data: &[u8]) -> Result<bool> {
    let result: ResultT = serde_json::from_slice(data)?;
    // TODO(port): needs serde_json "raw_value" feature; alternatively use serde_json::Value.
    if let Ok(Some(allowed)) = serde_json::from_str::<Option<bool>>(result.result.get()) {
        return Ok(allowed);
    }
    if let Ok(nested) = serde_json::from_str::<NestedT>(result.result.get())
        && let Some(allowed_value) = nested.allow
    {
        return Ok(allowed_value);
    }
    Err(anyhow!("authorization plugin response has no boolean decision"))
}
