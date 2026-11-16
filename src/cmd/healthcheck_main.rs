//! PORT OF go-src/cmd/healthcheck-main.go (304 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;
use once_cell::sync::Lazy;
use s3lite_api::vendor::cli; // cli
use s3lite_api::vendor::net_http as http;
use s3lite_api::internal::http as xhttp;

// Default probe deadlines. Cluster checks are evaluated server-side under the
// (default 10s) cluster_deadline, so their client deadline must be longer or
// an unhealthy cluster answer would never be received.

pub const healthcheckLocalTimeout: Duration = Duration::from_secs(5);
pub const healthcheckClusterTimeout: Duration = Duration::from_secs(15);

// healthcheckChecks maps the CLI check vocabulary 1:1 onto the server's
// /minio/health/<path> endpoints. The path literals are shared with the
// health router; the semantics live server-side only.
pub static healthcheckChecks: Lazy<HashMap<String, String>> = Lazy::new(|| HashMap::from([
    ("live".to_string(), healthCheckLivenessPath.to_string()),
    ("ready".to_string(), healthCheckReadinessPath.to_string()),
    ("cluster".to_string(), healthCheckClusterPath.to_string()),
    ("cluster-read".to_string(), healthCheckClusterReadPath.to_string()),
]));

pub static healthcheckFlags: Lazy<Vec<cli::Flag>> = Lazy::new(|| vec![
    cli::Flag::StringFlag(cli::StringFlag {
        Name: "address".to_string(),
        Value: ":".to_string() + GlobalSrvDefaultPort,
        Usage: "probe the server bound to a specific ADDRESS:PORT, an empty ADDRESS is probed as 127.0.0.1".to_string(),
        EnvVar: "MINIO_ADDRESS".to_string(),
        ..Default::default()
    }),
    cli::Flag::StringFlag(cli::StringFlag {
        Name: "url".to_string(),
        Usage: "probe this base URL (http[s]://HOST:PORT) instead of deriving one from --address and the certs directory".to_string(),
        EnvVar: "MINIO_HEALTHCHECK_URL".to_string(),
        ..Default::default()
    }),
    cli::Flag::BoolFlag(cli::BoolFlag {
        Name: "maintenance".to_string(),
        Usage: "with the cluster check only: ask whether taking this node down would lose quorum (HTTP 412 means it would)".to_string(),
        ..Default::default()
    }),
    cli::Flag::DurationFlag(cli::DurationFlag {
        Name: "timeout".to_string(),
        Usage: "overall probe deadline (default: 5s for live/ready, 15s for cluster checks)".to_string(),
        ..Default::default()
    }),
]);

pub static healthcheckCmd: Lazy<cli::Command> = Lazy::new(|| cli::Command {
    Name: "healthcheck".to_string(),
    Usage: "Probe the health of a s3.lite server and report it as the exit code".to_string(),
    Flags: { let mut f = healthcheckFlags.clone(); f.extend(GlobalFlags.iter().cloned()); f },
    Action: Some(Box::new(|ctxt: &cli::Context| healthcheckMain(ctxt))),
    CustomHelpTemplate: r#"NAME:
  {{.HelpName}} - {{.Usage}}

USAGE:
  {{.HelpName}} {{if .VisibleFlags}}[FLAGS] {{end}}[CHECK]

CHECK:
  live          the process is serving requests (default); touches no external system
  ready         live, plus KMS and etcd reachability when they are configured
  cluster       cluster-wide write quorum across every erasure set
  cluster-read  cluster-wide read quorum across every erasure set
{{if .VisibleFlags}}
FLAGS:
  {{range .VisibleFlags}}{{.}}
  {{end}}{{end}}
EXIT CODE:
  0 - healthy (with --maintenance: safe to take the node down)
  1 - anything else

EXAMPLES:
  1. Probe local liveness, e.g. as a container HEALTHCHECK:
     {{.Prompt}} {{.HelpName}}
  2. Probe readiness of a server on a non-default port:
     {{.Prompt}} {{.HelpName}} --address :9010 ready
  3. Ask whether this node can be taken down without losing HA:
     {{.Prompt}} {{.HelpName}} --maintenance cluster
"#.to_string(),
    ..Default::default()
});

// healthcheckResult is the outcome of a single probe. It doubles as the
// --json output schema, so field changes are compatibility-relevant.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct healthcheckResult {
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
        if r.StatusCode == http::StatusPreconditionFailed as i64 {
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
                b.push_str(&format!(" {}={}", k, v));
            }
        }
        return b;
    }
}

// healthcheckTarget derives the base URL to probe. An explicit rawURL wins;
// otherwise the address' host:port is used, with the scheme decided by the
// same certificate presence check the server performs at startup. URLs are
// serialized via url.URL so IPv6 zone identifiers survive as %25-escapes.
pub fn healthcheckTarget(rawURL: &str, address: &str, certsDirArg: &str) -> Result<String> {
    if rawURL != "" {
        let u = url::Url::parse(rawURL).map_err(|err| anyhow!("invalid --url {:?}: {}", rawURL, err))?;
        let host = match u.host_str() {
            Some(h) => match u.port() {
                Some(p) => format!("{}:{}", h, p),
                None => h.to_string(),
            },
            None => String::new(),
        };
        if (u.scheme() != "http" && u.scheme() != "https") || host == "" {
            bail!("invalid --url {:?}: expected http[s]://HOST:PORT", rawURL);
        }
        return Ok(format!("{}://{}", u.scheme(), host));
    }

    let (host, port) = net_SplitHostPort(address).map_err(|err| anyhow!("invalid --address {:?}: {}", address, err))?;
    let mut host = host;
    if host == "" {
        host = "127.0.0.1".to_string();
    }
    let mut scheme = "http";
    if isFile(&s3lite_api::domain::kernel::pathx::join_os(&[certsDirArg, publicCertFile])) && isFile(&s3lite_api::domain::kernel::pathx::join_os(&[certsDirArg, privateKeyFile])) {
        scheme = "https";
    }
    return Ok(format!("{}://{}", scheme, net_JoinHostPort(&host, &port)));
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
    return Ok((host.to_string(), hostport[i + 1..].to_string()));
}

// net.JoinHostPort
fn net_JoinHostPort(host: &str, port: &str) -> String {
    if host.contains(':') {
        return format!("[{}]:{}", host, port);
    }
    return format!("{}:{}", host, port);
}

// probeHealth performs one bounded, strictly anonymous GET against the
// health endpoint for check. Anonymity is load-bearing: a credentialed
// request is rejected by the reserved-path guard instead of answered.
pub fn probeHealth(baseURL: &str, check: &str, maintenance: bool, timeout: Duration) -> healthcheckResult {
    let mut res = healthcheckResult { Check: check.to_string(), ..Default::default() };

    let mut probeURL = baseURL.to_string() + healthCheckPathPrefix + healthcheckChecks.get(check).map(|s| s.as_str()).unwrap_or("");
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
    rt.block_on(async {
        let started = std::time::Instant::now();
        let resp = client.get(&probeURL)
            .header("User-Agent", format!("s3lite-healthcheck/{}", ReleaseTag))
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
        res.Healthy = status == http::StatusOK as i64;
        res.ServerStatus = hdr(xhttp::SrvServerStatus);
        res.WriteQuorum = hdr(xhttp::SrvWriteQuorum);
        res.ReadQuorum = hdr(xhttp::SrvReadQuorum);
        res.HealingDrives = hdr(xhttp::SrvHealingDrives);
        let _ = resp.bytes().await;
    });
    return res;
}

// healthcheckCertsDir mirrors the server's certs-dir resolution without its
// side effects: an explicit --certs-dir wins, an explicit --config-dir
// implies <config-dir>/certs, and the shared default applies otherwise.
pub fn healthcheckCertsDir(ctx: &cli::Context) -> String {
    if ctx.IsSet("certs-dir") {
        return ctx.String("certs-dir");
    } else if ctx.GlobalIsSet("certs-dir") {
        return ctx.GlobalString("certs-dir");
    } else if ctx.IsSet("config-dir") {
        return s3lite_api::domain::kernel::pathx::join_os(&[ctx.String("config-dir").as_str(), certsDir]);
    } else if ctx.GlobalIsSet("config-dir") {
        return s3lite_api::domain::kernel::pathx::join_os(&[ctx.GlobalString("config-dir").as_str(), certsDir]);
    }
    return app().rt.default_certs_dir.Get();
}

pub fn healthcheckMain(ctx: &cli::Context) {
    let fail = |msg: String| -> ! {
        eprint!("healthcheck: {}\n", msg);
        std::process::exit(1);
    };

    if ctx.Args().len() > 1 {
        fail("too many arguments, expected at most one CHECK".to_string());
    }
    let mut check = "live".to_string();
    let arg = ctx.Args().First();
    if arg != "" {
        check = arg;
    }
    if !healthcheckChecks.contains_key(&check) {
        fail(format!("unknown check {:?}, expected one of: live, ready, cluster, cluster-read", check));
    }
    if ctx.Bool("maintenance") && check != "cluster" {
        fail("--maintenance applies to the cluster check only".to_string());
    }

    let mut timeout = ctx.Duration("timeout");
    if !ctx.IsSet("timeout") {
        timeout = healthcheckLocalTimeout;
        if check.starts_with("cluster") {
            timeout = healthcheckClusterTimeout;
        }
    }

    let baseURL = match healthcheckTarget(&ctx.String("url"), &ctx.String("address"), &healthcheckCertsDir(ctx)) {
        Ok(b) => b,
        Err(err) => fail(format!("{}", err)),
    };

    let res = probeHealth(&baseURL, &check, ctx.Bool("maintenance"), timeout);

    let quiet = ctx.Bool("quiet") || ctx.GlobalBool("quiet");
    if ctx.Bool("json") || ctx.GlobalBool("json") {
        let buf = match serde_json::to_vec(&res) {
            Ok(b) => b,
            Err(jerr) => fail(format!("{}", jerr)),
        };
        println!("{}", String::from_utf8_lossy(&buf));
    } else if !res.Healthy {
        eprintln!("{}", res.line());
    } else if !quiet {
        println!("{}", res.line());
    }

    if !res.Healthy {
        std::process::exit(1);
    }
}
