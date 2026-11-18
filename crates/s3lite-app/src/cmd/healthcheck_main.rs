//! PORT OF go-src/cmd/healthcheck-main.go (304 lines)
#![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;
use std::sync::LazyLock;
use super::cli::{GlobalArgs, HealthcheckArgs};
use s3lite_api::internal::http as xhttp;

// Default probe deadlines. Cluster checks are evaluated server-side under the
// (default 10s) cluster_deadline, so their client deadline must be longer or
// an unhealthy cluster answer would never be received.

pub(crate) const healthcheckLocalTimeout: Duration = Duration::from_secs(5);
pub(crate) const healthcheckClusterTimeout: Duration = Duration::from_secs(15);

// healthcheckChecks maps the CLI check vocabulary 1:1 onto the server's
// /minio/health/<path> endpoints. The path literals are shared with the
// health router; the semantics live server-side only.
pub(crate) static healthcheckChecks: LazyLock<HashMap<String, String>> = LazyLock::new(|| HashMap::from([
    ("live".to_string(), healthCheckLivenessPath.to_string()),
    ("ready".to_string(), healthCheckReadinessPath.to_string()),
    ("cluster".to_string(), healthCheckClusterPath.to_string()),
    ("cluster-read".to_string(), healthCheckClusterReadPath.to_string()),
]));

// healthcheckResult is the outcome of a single probe. It doubles as the
// --json output schema, so field changes are compatibility-relevant.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct healthcheckResult {
    #[serde(rename = "check")]
    pub Check: String,
    #[serde(rename = "healthy")]
    pub Healthy: bool,
    #[serde(rename = "status", default, skip_serializing_if = "is_zero_i64")]
    pub StatusCode: i64,
    #[serde(rename = "durationMs", default, skip_serializing_if = "is_zero_i64")]
    pub DurationMS: i64,
    #[serde(rename = "serverStatus", default, skip_serializing_if = "String::is_empty")]
    pub ServerStatus: String,
    #[serde(rename = "writeQuorum", default, skip_serializing_if = "String::is_empty")]
    pub WriteQuorum: String,
    #[serde(rename = "readQuorum", default, skip_serializing_if = "String::is_empty")]
    pub ReadQuorum: String,
    #[serde(rename = "healingDrives", default, skip_serializing_if = "String::is_empty")]
    pub HealingDrives: String,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub Err: String,
}

fn is_zero_i64(v: &i64) -> bool { *v == 0 }

impl healthcheckResult {
    // line renders the single human-readable output line. Container runtimes
    // store only the first 4096 bytes of probe output, so it stays short.
    pub fn line(&self) -> String {
        let r = self;
        if r.Err != "" {
            return format!("{}: unreachable ({})", r.Check, r.Err);
        }
        if r.Healthy {
            return format!("{}: ok ({}, {}ms)", r.Check, r.StatusCode, r.DurationMS);
        }
        let mut label = "unhealthy";
        if r.StatusCode == ::http::StatusCode::PRECONDITION_FAILED.as_u16() as i64 {
            label = "not safe for maintenance";
        }
        let mut b = String::new();
        b.push_str(&format!("{}: {} ({})", r.Check, label, r.StatusCode));
        for (k, v) in [
            ("server-status", &r.ServerStatus),
            ("write-quorum", &r.WriteQuorum),
            ("read-quorum", &r.ReadQuorum),
            ("healing-drives", &r.HealingDrives),
        ] {
            if v != "" {
                b.push_str(&format!(" {k}={v}"));
            }
        }
        b
    }
}

// healthcheckTarget derives the base URL to probe. An explicit rawURL wins;
// otherwise the address' host:port is used, with the scheme decided by the
// same certificate presence check the server performs at startup. URLs are
// serialized via url.URL so IPv6 zone identifiers survive as %25-escapes.
pub(crate) fn healthcheckTarget(rawURL: &str, address: &str, certsDirArg: &str) -> Result<String> {
    if rawURL != "" {
        let u = url::Url::parse(rawURL).map_err(|err| anyhow!("invalid --url {rawURL:?}: {err}"))?;
        let host = match u.host_str() {
            Some(h) => match u.port() {
                Some(p) => format!("{h}:{p}"),
                None => h.to_string(),
            },
            None => String::new(),
        };
        if (u.scheme() != "http" && u.scheme() != "https") || host == "" {
            bail!("invalid --url {rawURL:?}: expected http[s]://HOST:PORT");
        }
        return Ok(format!("{}://{}", u.scheme(), host));
    }

    let (host, port) = net_SplitHostPort(address).map_err(|err| anyhow!("invalid --address {address:?}: {err}"))?;
    let mut host = host;
    if host == "" {
        host = "127.0.0.1".to_string();
    }
    let mut scheme = "http";
    if isFile(&s3lite_api::domain::kernel::pathx::join(&[certsDirArg, publicCertFile])) && isFile(&s3lite_api::domain::kernel::pathx::join(&[certsDirArg, privateKeyFile])) {
        scheme = "https";
    }
    Ok(format!("{}://{}", scheme, net_JoinHostPort(&host, &port)))
}

// net.SplitHostPort
fn net_SplitHostPort(hostport: &str) -> Result<(String, String)> {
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
fn net_JoinHostPort(host: &str, port: &str) -> String {
    if host.contains(':') {
        return format!("[{host}]:{port}");
    }
    format!("{host}:{port}")
}

// probeHealth performs one bounded, strictly anonymous GET against the
// health endpoint for check. Anonymity is load-bearing: a credentialed
// request is rejected by the reserved-path guard instead of answered.
pub fn probeHealth(baseURL: &str, check: &str, maintenance: bool, timeout: Duration) -> healthcheckResult {
    let mut res = healthcheckResult { Check: check.to_string(), ..Default::default() };

    let mut probeURL = baseURL.to_string() + healthCheckPathPrefix + healthcheckChecks.get(check).map(std::string::String::as_str).unwrap_or("");
    if maintenance {
        probeURL += "?maintenance=true";
    }

    // Proxy is nil on purpose: a loopback probe must never be routed through
    // an HTTP_PROXY inherited from the container environment. Certificate
    // verification is skipped to match the kubelet's HTTPS probe behavior.
    let client = match reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .pool_max_idle_per_host(0)
        .timeout(timeout)
        .build() {
        Ok(c) => c,
        Err(err) => {
            res.Err = err.to_string();
            return res;
        }
    };

    // ctx, cancel := context.WithTimeout(context.Background(), timeout) -> client timeout above
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(fetchProbe(&client, &probeURL, &mut res));
    res
}

// fetchProbe sends the probe request and records the answer of the server in res.
async fn fetchProbe(client: &reqwest::Client, probeURL: &str, res: &mut healthcheckResult) {
    let started = std::time::Instant::now();
    let resp = client.get(probeURL)
        .header("User-Agent", format!("s3lite-healthcheck/{ReleaseTag}"))
        .send().await;
    res.DurationMS = started.elapsed().as_millis() as i64;
    let resp = match resp {
        Ok(r) => r,
        Err(err) => {
            res.Err = err.to_string();
            return;
        }
    };
    // io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
    let status = resp.status().as_u16() as i64;
    let hdr = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    res.StatusCode = status;
    res.Healthy = status == ::http::StatusCode::OK.as_u16() as i64;
    res.ServerStatus = hdr(xhttp::SrvServerStatus);
    res.WriteQuorum = hdr(xhttp::SrvWriteQuorum);
    res.ReadQuorum = hdr(xhttp::SrvReadQuorum);
    res.HealingDrives = hdr(xhttp::SrvHealingDrives);
    let _ = resp.bytes().await;
}

// healthcheckCertsDir mirrors the server's certs-dir resolution without its
// side effects: an explicit --certs-dir wins, an explicit --config-dir
// implies <config-dir>/certs, and the shared default applies otherwise.
pub(crate) fn healthcheckCertsDir(app: App, global: &GlobalArgs) -> String {
    if let Some(dir) = &global.certs_dir {
        return dir.clone();
    }
    if let Some(dir) = &global.config_dir {
        return s3lite_api::domain::kernel::pathx::join(&[dir.as_str(), certsDir]);
    }
    app.rt.default_certs_dir.Get()
}

// healthcheckFail reports a failure of the command line and exits.
fn healthcheckFail(msg: &str) -> ! {
    eprint!("healthcheck: {msg}\n");
    std::process::exit(1);
}

// healthcheckCheckName is the check the command line selects; an invalid command line stops the command.
fn healthcheckCheckName(args: &HealthcheckArgs) -> String {
    if args.check.len() > 1 {
        healthcheckFail("too many arguments, expected at most one CHECK");
    }
    let check = args.check.first().cloned().unwrap_or_else(|| "live".to_string());
    if !healthcheckChecks.contains_key(&check) {
        healthcheckFail(&format!("unknown check {check:?}, expected one of: live, ready, cluster, cluster-read"));
    }
    if args.maintenance && check != "cluster" {
        healthcheckFail("--maintenance applies to the cluster check only");
    }
    check
}

pub(crate) fn healthcheckMain(app: App, global: &GlobalArgs, args: &HealthcheckArgs) {
    let check = healthcheckCheckName(args);

    let timeout = args.timeout.unwrap_or(if check.starts_with("cluster") { healthcheckClusterTimeout } else { healthcheckLocalTimeout });

    let baseURL = match healthcheckTarget(&args.url, &args.address, &healthcheckCertsDir(app, global)) {
        Ok(b) => b,
        Err(err) => healthcheckFail(&format!("{err}")),
    };

    let res = probeHealth(&baseURL, &check, args.maintenance, timeout);

    printHealthcheckResult(&res, global);

    if !res.Healthy {
        std::process::exit(1);
    }
}

// printHealthcheckResult writes the outcome of the probe: the JSON document, or the one line (an unhealthy one to stderr).
fn printHealthcheckResult(res: &healthcheckResult, global: &GlobalArgs) {
    if global.json {
        let buf = match serde_json::to_vec(res) {
            Ok(b) => b,
            Err(jerr) => healthcheckFail(&format!("{jerr}")),
        };
        println!("{}", String::from_utf8_lossy(&buf));
    } else if !res.Healthy {
        eprintln!("{}", res.line());
    } else if !global.quiet {
        println!("{}", res.line());
    }
}
