//! PORT OF go-src/cmd/healthcheck-main.go (304 lines)
#![warn(unused_must_use)]
use anyhow::{anyhow, bail};
use crate::cmd::App;
use s3lite_api::cmd::{HEALTH_CHECK_CLUSTER_PATH, HEALTH_CHECK_CLUSTER_READ_PATH, reply};
use s3lite_http::internal::rest;
use s3lite_http::pkg::certs;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AppState, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, ConfigDirectories,
    HEALTH_CHECK_LIVENESS_PATH, HEALTH_CHECK_PATH_PREFIX, HEALTH_CHECK_READINESS_PATH,
    LifecycleSysHandle, PRIVATE_KEY_FILE, PUBLIC_CERT_FILE, PoolDecommissionControl,
    ReplicationStatsReports, Type, cfg, host, is_file, target,
};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::endpoint::url;
use s3lite_types::prelude::Result;
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use base64::Engine as _;
use crate::cmd::ReaderPtr as _;
use crate::cmd::ReqInfoPtr as _;
use crate::cmd::Store as _;
use crate::cmd::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::io::Write as _;
use s3lite_api::prelude::ReaderPtr as _;
use s3lite_api::prelude::ReqInfoPtr as _;
use s3lite_api::prelude::Store as _;
use s3lite_api::prelude::Type as _;
use std::sync::LazyLock;
use super::cli::{GlobalArgs, HealthcheckArgs};
use s3lite_api::internal::http as xhttp;

// Default probe deadlines. Cluster checks are evaluated server-side under the
// (default 10s) cluster_deadline, so their client deadline must be longer or
// an unhealthy cluster answer would never be received.

pub(crate) const HEALTHCHECK_LOCAL_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const HEALTHCHECK_CLUSTER_TIMEOUT: Duration = Duration::from_secs(15);

// healthcheckChecks maps the CLI check vocabulary 1:1 onto the server's
// /minio/health/<path> endpoints. The path literals are shared with the
// health router; the semantics live server-side only.
pub(crate) static HEALTHCHECK_CHECKS: LazyLock<HashMap<String, String>> = LazyLock::new(|| HashMap::from([
    ("live".to_string(), HEALTH_CHECK_LIVENESS_PATH.to_string()),
    ("ready".to_string(), HEALTH_CHECK_READINESS_PATH.to_string()),
    ("cluster".to_string(), HEALTH_CHECK_CLUSTER_PATH.to_string()),
    ("cluster-read".to_string(), HEALTH_CHECK_CLUSTER_READ_PATH.to_string()),
]));

// healthcheckResult is the outcome of a single probe. It doubles as the
// --json output schema, so field changes are compatibility-relevant.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "healthcheckResult")]
pub(crate) struct HealthcheckResult {
    #[serde(rename = "check")]
    pub check: String,
    #[serde(rename = "healthy")]
    pub healthy: bool,
    #[serde(rename = "status", default, skip_serializing_if = "is_zero_i64")]
    pub status_code: i64,
    #[serde(rename = "durationMs", default, skip_serializing_if = "is_zero_i64")]
    pub duration_ms: i64,
    #[serde(rename = "serverStatus", default, skip_serializing_if = "String::is_empty")]
    pub server_status: String,
    #[serde(rename = "writeQuorum", default, skip_serializing_if = "String::is_empty")]
    pub write_quorum: String,
    #[serde(rename = "readQuorum", default, skip_serializing_if = "String::is_empty")]
    pub read_quorum: String,
    #[serde(rename = "healingDrives", default, skip_serializing_if = "String::is_empty")]
    pub healing_drives: String,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub err: String,
}

fn is_zero_i64(number: &i64) -> bool { *number == 0 }

impl HealthcheckResult {
    // line renders the single human-readable output line. Container runtimes
    // store only the first 4096 bytes of probe output, so it stays short.
    pub(crate) fn line(&self) -> String {
        let healthcheck_result = self;
        if healthcheck_result.err != "" {
            return format!("{}: unreachable ({})", healthcheck_result.check, healthcheck_result.err);
        }
        if healthcheck_result.healthy {
            return format!("{}: ok ({}, {}ms)", healthcheck_result.check, healthcheck_result.status_code, healthcheck_result.duration_ms);
        }
        let mut label = "unhealthy";
        if healthcheck_result.status_code == ::http::StatusCode::PRECONDITION_FAILED.as_u16() as i64 {
            label = "not safe for maintenance";
        }
        let mut output = String::new();
        output.push_str(&format!("{}: {} ({})", healthcheck_result.check, label, healthcheck_result.status_code));
        for (k, value) in [
            ("server-status", &healthcheck_result.server_status),
            ("write-quorum", &healthcheck_result.write_quorum),
            ("read-quorum", &healthcheck_result.read_quorum),
            ("healing-drives", &healthcheck_result.healing_drives),
        ] {
            if value != "" {
                output.push_str(&format!(" {k}={value}"));
            }
        }
        output
    }
}

// healthcheckTarget derives the base URL to probe. An explicit rawURL wins;
// otherwise the address' host:port is used, with the scheme decided by the
// same certificate presence check the server performs at startup. URLs are
// serialized via url.URL so IPv6 zone identifiers survive as %25-escapes.
pub(crate) fn healthcheck_target(raw_url: &str, address: &str, certs_dir_arg: &str) -> Result<String> {
    if raw_url != "" {
        let parsed_url = url::Url::parse(raw_url).map_err(|error| anyhow!("invalid --url {raw_url:?}: {error}"))?;
        let host = match parsed_url.host_str() {
            Some(host_name) => match parsed_url.port() {
                Some(port_text) => format!("{host_name}:{port_text}"),
                None => host_name.to_string(),
            },
            None => String::new(),
        };
        if (parsed_url.scheme() != "http" && parsed_url.scheme() != "https") || host == "" {
            bail!("invalid --url {raw_url:?}: expected http[s]://HOST:PORT");
        }
        return Ok(format!("{}://{}", parsed_url.scheme(), host));
    }

    let (host, port) = net_split_host_port(address).map_err(|error| anyhow!("invalid --address {address:?}: {error}"))?;
    let mut host = host;
    if host == "" {
        host = "127.0.0.1".to_string();
    }
    let mut scheme = "http";
    if is_file(&s3lite_api::domain::kernel::pathx::join(&[certs_dir_arg, PUBLIC_CERT_FILE])) && is_file(&s3lite_api::domain::kernel::pathx::join(&[certs_dir_arg, PRIVATE_KEY_FILE])) {
        scheme = "https";
    }
    Ok(format!("{}://{}", scheme, net_join_host_port(&host, &port)))
}

// net.SplitHostPort
fn net_split_host_port(hostport: &str) -> Result<(String, String)> {
    // TODO(port): net.SplitHostPort edge cases (IPv6 brackets handled minimally)
    if let Some(rest) = hostport.strip_prefix('[') {
        let i = rest.find(']').ok_or_else(|| anyhow!("missing ']' in address"))?;
        let host = &rest[..i];
        let after = &rest[i + 1..];
        let port = after.strip_prefix(':').ok_or_else(|| anyhow!("missing port in address"))?;
        return Ok((host.to_string(), port.to_string()));
    }
    let i = hostport.rfind(':').ok_or_else(|| anyhow!("missing port in address"))?;
    let host = &hostport[..i];
    if host.contains(':') {
        bail!("too many colons in address");
    }
    Ok((host.to_string(), hostport[i + 1..].to_string()))
}

// net.JoinHostPort
fn net_join_host_port(host: &str, port: &str) -> String {
    if host.contains(':') {
        return format!("[{host}]:{port}");
    }
    format!("{host}:{port}")
}

// probeHealth performs one bounded, strictly anonymous GET against the
// health endpoint for check. Anonymity is load-bearing: a credentialed
// request is rejected by the reserved-path guard instead of answered.
pub(crate) async fn probe_health(base_url: &str, check: &str, maintenance: bool, timeout: Duration) -> HealthcheckResult {
    let mut res = HealthcheckResult { check: check.to_string(), ..Default::default() };

    let mut probe_url = base_url.to_string() + HEALTH_CHECK_PATH_PREFIX + HEALTHCHECK_CHECKS.get(check).map(std::string::String::as_str).unwrap_or("");
    if maintenance {
        probe_url += "?maintenance=true";
    }

    // Proxy is nil on purpose: a loopback probe must never be routed through
    // an HTTP_PROXY inherited from the container environment. Certificate
    // verification is skipped to match the kubelet's HTTPS probe behavior.
    let client = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .pool_max_idle_per_host(0)
        .timeout(timeout)
        .build();

    // ctx, cancel := context.WithTimeout(context.Background(), timeout) -> client timeout above
    fetch_probe(client, &probe_url, &mut res).await;
    res
}

// fetchProbe sends the probe request (when the client could be built) and records the answer of the server in res.
async fn fetch_probe(client: reqwest::Result<reqwest::Client>, probe_url: &str, res: &mut HealthcheckResult) {
    let started = std::time::Instant::now();
    let response = match client {
        Ok(client) => client.get(probe_url).header("User-Agent", format!("s3lite-healthcheck/{RELEASE_TAG}")).send().await,
        Err(error) => Err(error),
    };
    res.duration_ms = started.elapsed().as_millis() as i64;
    let response = match response {
        Ok(reply) => reply,
        Err(error) => {
            res.err = error.to_string();
            return;
        }
    };
    // io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
    let status = response.status().as_u16() as i64;
    let hdr = |k: &str| response.headers().get(k).and_then(|header_value| header_value.to_str().ok()).unwrap_or("").to_string();
    res.status_code = status;
    res.healthy = status == ::http::StatusCode::OK.as_u16() as i64;
    res.server_status = hdr(xhttp::SRV_SERVER_STATUS);
    res.write_quorum = hdr(xhttp::SRV_WRITE_QUORUM);
    res.read_quorum = hdr(xhttp::SRV_READ_QUORUM);
    res.healing_drives = hdr(xhttp::SRV_HEALING_DRIVES);
    let _ = response.bytes().await;
}

// healthcheckCertsDir mirrors the server's certs-dir resolution without its
// side effects: an explicit --certs-dir wins and the shared default applies otherwise.
pub(crate) fn healthcheck_certs_dir(app: App, global: &GlobalArgs) -> String {
    if let Some(directory) = &global.certs_dir {
        return directory.clone();
    }
    app.cells.rt.default_certs_dir.get_value()
}

// healthcheckFail reports a failure of the command line; the command ends with status 1.
fn healthcheck_fail(message: &str) -> i32 {
    eprintln!("healthcheck: {message}");
    1
}

// healthcheckCheckName is the check the command line selects; the error is the message of an invalid command line.
fn healthcheck_check_name(args: &HealthcheckArgs) -> std::result::Result<String, String> {
    if args.check.len() > 1 {
        return Err("too many arguments, expected at most one CHECK".to_string());
    }
    let check = args.check.first().cloned().unwrap_or_else(|| "live".to_string());
    if !HEALTHCHECK_CHECKS.contains_key(&check) {
        return Err(format!("unknown check {check:?}, expected one of: live, ready, cluster, cluster-read"));
    }
    if args.maintenance && check != "cluster" {
        return Err("--maintenance applies to the cluster check only".to_string());
    }
    Ok(check)
}

/// Runs `s3lite healthcheck` and returns the exit status of the command: 0 for a healthy server, else 1.
pub(crate) fn healthcheck_main(app: App, global: &GlobalArgs, args: &HealthcheckArgs) -> i32 {
    let check = match healthcheck_check_name(args) {
        Ok(check) => check,
        Err(message) => return healthcheck_fail(&message),
    };

    let timeout = args.timeout.unwrap_or(if check.starts_with("cluster") { HEALTHCHECK_CLUSTER_TIMEOUT } else { HEALTHCHECK_LOCAL_TIMEOUT });

    let base_url = match healthcheck_target(&args.url, &args.address, &healthcheck_certs_dir(app, global)) {
        Ok(target) => target,
        Err(error) => return healthcheck_fail(&format!("{error}")),
    };

    let res = s3lite_rt::block_on(probe_health(&base_url, &check, args.maintenance, timeout));

    print_healthcheck_result(&res, global);

    i32::from(!res.healthy)
}

/// The stream a line of the command is written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputStream {
    Stdout,
    Stderr,
}

// What the command prints for the outcome of the probe: the JSON document, or the one line (an unhealthy one to stderr);
// nothing for a healthy probe of a quiet command.
pub(crate) fn healthcheck_output(res: &HealthcheckResult, global: &GlobalArgs) -> Option<(OutputStream, String)> {
    if global.json {
        // a result of strings and numbers always serializes
        Some((OutputStream::Stdout, serde_json::to_string(res).unwrap_or_default()))
    } else if !res.healthy {
        Some((OutputStream::Stderr, res.line()))
    } else if !global.quiet {
        Some((OutputStream::Stdout, res.line()))
    } else {
        None
    }
}

// printHealthcheckResult writes the outcome of the probe.
fn print_healthcheck_result(res: &HealthcheckResult, global: &GlobalArgs) {
    match healthcheck_output(res, global) {
        Some((OutputStream::Stdout, text)) => println!("{text}"),
        Some((OutputStream::Stderr, text)) => eprintln!("{text}"),
        None => {}
    }
}

#[cfg(test)]
mod tests;
