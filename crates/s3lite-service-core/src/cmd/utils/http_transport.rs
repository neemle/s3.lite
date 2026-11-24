use crate::cmd::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::config::identity::tls as xtls;
use crate::admin_types::logger::audit as xaudit;
use s3lite_urlkit as url;
use crate::internal::{config, crypto, handlers, logger};
use crate::domain::kernel::pathx;
use crate::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_ctx::Ctx;
use crate::internal::config::api;
use crate::internal::logger::message::audit;
use crate::pkg::{certs, env};
use s3lite_tlskit::{ClientAuth, ServerTlsConfig, TlsVersion};
use crate::cmd::utils::err_resp::conn_settings_of;
use crate::cmd::utils::constants::DEFAULT_DIAL_TIMEOUT;
use crate::cmd::utils::audit_log_options::AuditLogOptions;

// NewHTTPTransportWithClientCerts returns a new http configuration
// used while communicating with the cloud backends.
pub async fn new_http_transport_with_client_certs(runtime: HostPorts<'_>, client_cert: &str, client_key: &str) -> Arc<dyn xhttp::RoundTripper> {
    let settings = xhttp::ConnSettings {
        dial_timeout: DEFAULT_DIAL_TIMEOUT,
        cipher_suites: crypto::tls_ciphers_backward_compatible(),
        enable_http2: false,
        ..conn_settings_of(runtime)
    };

    if !client_cert.is_empty() && !client_key.is_empty() {
        if let Some(transport) = load_client_cert_transport(&settings, client_cert, client_key).await {
            return Arc::new(transport);
        }
        // Client certs are not readable return default transport.
        return Arc::new(settings.new_http_transport_with_timeout(Duration::from_secs(60)));
    }

    // TODO(port): Go returns globalRemoteTargetTransport (reqwest::Client here is not an xhttp::RoundTripper); use an equivalent default transport.
    Arc::new(settings.new_http_transport_with_timeout(Duration::from_secs(60)))
}

/// The transport with the client certificate loaded within a second; `None` (after the log) when that fails.
async fn load_client_cert_transport(settings: &xhttp::ConnSettings, client_cert: &str, client_key: &str) -> Option<xhttp::Transport> {
    let token = tokio_util::sync::CancellationToken::new();
    let ctx = Ctx::from(&token);
    // context.WithTimeout(context.Background(), time.Second); defer cancel()
    let _cancel = token.clone().drop_guard();
    let loaded = tokio::time::timeout(Duration::from_secs(1), settings.new_http_transport_with_client_certs(token.clone(), client_cert, client_key)).await;
    let failure = match loaded.map_err(anyhow::Error::from).and_then(|inner| inner.map_err(anyhow::Error::from)) {
        Ok(transport) => return Some(transport),
        Err(failure) => failure,
    };
    internal_log_if(&ctx, Some(&anyhow!("Unable to load client key and cert, please check your client certificate configuration: {failure}")), &[]);
    None
}

// NewHTTPTransportWithTimeout allows setting a timeout.
pub fn new_http_transport_with_timeout(runtime: HostPorts<'_>, timeout: Duration) -> xhttp::Transport {
    xhttp::ConnSettings {
        dial_timeout: DEFAULT_DIAL_TIMEOUT,
        cipher_suites: crypto::tls_ciphers_backward_compatible(),
        enable_http2: false,
        ..conn_settings_of(runtime)
    }
    .new_http_transport_with_timeout(timeout)
}

// NewRemoteTargetHTTPTransport returns a new http configuration
// used while communicating with the remote replication targets.
pub fn new_remote_target_http_transport(runtime: HostPorts<'_>, insecure: bool) -> Box<dyn Fn() -> Arc<xhttp::Transport> + Send + Sync> {
    xhttp::ConnSettings {
        cipher_suites: crypto::tls_ciphers_backward_compatible(),
        enable_http2: false,
        ..conn_settings_of(runtime)
    }
    .new_remote_target_http_transport(insecure)
}

pub fn trim_leading_slash(endpoint: &str) -> String {
    let mut endpoint = endpoint.to_string();
    if !endpoint.is_empty() && endpoint.as_bytes()[0] == b'/' {
        // Path ends with '/' preserve it
        if endpoint.as_bytes()[endpoint.len() - 1] == b'/' && endpoint.len() > 1 {
            endpoint = pathx::clean(&endpoint);
            endpoint += SLASH_PATH_SEPARATOR;
        } else {
            endpoint = pathx::clean(&endpoint);
        }
        endpoint = endpoint[1..].to_string();
    }
    endpoint
}

// unescapeGeneric is similar to url.PathUnescape or url.QueryUnescape
// depending on input, additionally also handles situations such as
// `//` are normalized as `/`, also removes any `/` prefix before
// returning.
pub fn unescape_generic(path: &str, escape_fn: impl Fn(&str) -> Result<String>) -> Result<String> {
    let endpoint = escape_fn(path)?;
    Ok(trim_leading_slash(&endpoint))
}

// similar to unescapeGeneric but never returns any error if the unescaping
// fails, returns the input as is in such occasion, not meant to be
// used where strict validation is expected.
pub fn likely_unescape_generic(path: &str, escape_fn: impl Fn(&str) -> Result<String>) -> String {
    match unescape_generic(path, escape_fn) {
        Ok(endpoint) => endpoint,
        Err(_err) => path.to_string(),
    }
}

pub fn update_req_context(ctx: &Ctx, objects: &[ObjectV]) -> Ctx {
    // The request info of a context is always there (a context without one carries an empty value), so the objects are always set.
    let request = logger::request_info(ctx);
    // TODO(port): Go mutates req under req.Lock() and re-sets it; ReqInfo is immutable behind an Arc here, so clone-and-replace.
    let mut request = (*request).clone();
    request.objects = objects.iter().map(|ov| logger::ObjectVersion { object_name: ov.object_name.clone(), version_id: ov.version_id.clone() }).collect();
    logger::set_req_info(ctx, Arc::new(request))
}

// Returns context with ReqInfo details set in the context: the request info of a call of the head with the route variables
// (`bucket`, `object`); `api` is the name of the API, `reqID` the id of the request.
pub fn new_context(host: HostPorts<'_>, base: &Ctx, head: &ReqHead, vars: &HashMap<String, String>, call: (&str, &str)) -> Ctx {
    let (api, req_id) = call;
    let bucket = vars.get("bucket").cloned().unwrap_or_default();
    let object = likely_unescape_generic(&vars.get("object").cloned().unwrap_or_default(), url::path_unescape);
    let req_info = logger::ReqInfo {
        deployment_id: host.node.deployment_id(),
        request_id: req_id.to_string(),
        remote_host: handlers::get_source_ip(&head.source()),
        host: get_host_name(host, &head.host),
        site_region: host.site.snapshot().region(),
        user_agent: head.value("User-Agent"),
        api: api.to_string(),
        bucket_name: bucket.into(),
        object_name: object.into(),
        version_id: head.form().get_value(xhttp::VERSION_ID).trim().to_string().into(),
        ..Default::default()
    };

    logger::set_req_info(base, Arc::new(req_info))
}

// Suffix returns the longest common suffix of the provided strings
pub fn lcp_suffix(strs: &[String]) -> String {
    lcp(strs, false)
}

pub fn lcp(strs: &[String], pre: bool) -> String {
    // short-circuit empty list
    let Some((first, others)) = strs.split_first() else {
        return String::new();
    };
    // short-circuit single-element list
    if others.is_empty() {
        return first.clone();
    }
    let mut common = first.as_bytes();
    // compare first to rest
    for other in others {
        let other = other.as_bytes();
        // short-circuit empty strings
        if common.is_empty() || other.is_empty() {
            return String::new();
        }
        // maximum possible length
        let max_len = std::cmp::min(common.len(), other.len());
        // compare letters
        common = if pre {
            // prefix, iterate left to right
            match (0..max_len).find(|&i| common[i] != other[i]) {
                Some(mismatch) => &common[..mismatch],
                None => common,
            }
        } else {
            // suffix, iterate right to left
            match (0..max_len).find(|&i| common[common.len() - i - 1] != other[other.len() - i - 1]) {
                Some(mismatch) => &common[common.len() - mismatch..],
                None => common,
            }
        };
    }
    String::from_utf8_lossy(common).to_string()
}

// Returns the mode in which s3.lite is running
pub fn get_srv_mode(runtime: HostPorts<'_>) -> String {
    
    if runtime.node.is_dist_erasure() {
        GLOBAL_SRV_MODE_DIST_ERASURE.to_string()
    } else if runtime.node.is_erasure() {
        GLOBAL_SRV_MODE_ERASURE.to_string()
    } else if runtime.node.is_erasure_sd() {
        GLOBAL_SRV_MODE_ERASURE_SD.to_string()
    } else {
        GLOBAL_SRV_MODE_FS.to_string()
    }
}

pub fn iam_policy_claim_name_sa() -> String {
    "sa-policy".to_string()
}

// Helper method to return total number of nodes in cluster
pub fn total_node_count(runtime: HostPorts<'_>) -> usize {
    let mut total_nodes_count = runtime.node.endpoints().hostnames().len();
    if total_nodes_count == 0 {
        total_nodes_count = 1; // For standalone erasure coding
    }
    total_nodes_count
}

// sends audit logs for internal subsystem activity
pub fn audit_log_internal(runtime: HostPorts<'_>, ctx: &Ctx, mut options: AuditLogOptions) {
    let ctx = ctx.clone();
    let ctx = &ctx;
    if logger::audit_targets().is_empty() {
        return;
    }

    let mut entry = audit::new_entry(&runtime.node.deployment_id());
    entry.trigger = options.event.clone();
    entry.event = options.event.clone();
    entry.error = options.error.clone();
    entry.api.name = options.api_name.clone();
    entry.api.bucket = options.bucket.clone();
    entry.api.objects = vec![xaudit::ObjectVersion { object_name: options.object.clone(), version_id: options.version_id.clone() }];
    entry.api.status = options.status.clone();
    entry.tags = HashMap::with_capacity(options.tags.len());
    for (k, value) in options.tags.iter() {
        entry.tags.insert(k.clone(), serde_json::Value::String(value.clone()));
    }

    // Merge tag information if found - this is currently needed for tags
    // set during decommissioning.
    logger::request_info(ctx).populate_tags_map(Some(&mut options.tags));
    let ctx = logger::set_audit_entry(ctx, Arc::new(entry));
    logger::audit_log(&ctx);
}

pub fn new_tls_config(get_cert: Option<certs::GetCertificateFunc>) -> Option<ServerTlsConfig> {
    let get_cert = get_cert?;

    let mut tls_config = ServerTlsConfig {
        min_version: TlsVersion::Tls12,
        alpn_protocols: vec!["http/1.1".to_string(), "h2".to_string()],
        get_certificate: Some(get_cert),
        ..Default::default()
    };

    let tls_client_identity = env::get_value(xtls::ENV_IDENTITY_TLS_ENABLED, "") == config::ENABLE_ON;
    if tls_client_identity {
        tls_config.client_auth = ClientAuth::Request;
    }

    let secure_ciphers = env::get_value(api::ENV_API_SECURE_CIPHERS, config::ENABLE_ON) == config::ENABLE_ON;
    if secure_ciphers {
        tls_config.cipher_suites = crypto::tls_ciphers();
    } else {
        tls_config.cipher_suites = crypto::tls_ciphers_backward_compatible();
    }
    Some(tls_config)
}
