//! The command line of the `s3lite` binary (clap): the global flags, the `server`, `fmt-gen` (hidden) and `healthcheck`
//! sub-commands, the `S3LITE_*` environment fallbacks of their flags (the legacy `MINIO_*` and `SILO_*` spellings are accepted too) and the [`StartArgs`] the boot code reads.
//!
//! Surface kept from the Go server: global flags are accepted before and after the sub-command, long flags take
//! `--name value` and `--name=value`, a flag with an environment variable uses it when the flag is absent (an empty
//! value counts as absent), durations use the Go syntax (`30s`, `1h30m`).
use clap::{CommandFactory, Args, FromArgMatches, Parser, Subcommand};
use s3lite_kernel::pkg::envname;
use std::time::Duration;

/// The default port of the server (the `address` default `:9000`).
const DEFAULT_ADDRESS: &str = ":9000";

/// The names of the sub-commands (what a mistyped command is compared with).
pub(crate) const COMMAND_NAMES: [&str; 3] = ["server", "fmt-gen", "healthcheck"];

fn go_duration(text: &str) -> Result<Duration, String> {
    s3lite_time::parse_duration(text).map_err(|error| error.to_string())
}

/// The flags every command accepts, before or after the command name.
#[derive(Args, Debug, Clone, Default)]
pub(crate) struct GlobalArgs {
    /// [DEPRECATED] path to legacy configuration directory
    #[arg(short = 'C', long = "config-dir", global = true, hide = true, value_name = "PATH")]
    pub config_dir: Option<String>,
    /// path to certs directory
    #[arg(short = 'S', long = "certs-dir", global = true, value_name = "PATH")]
    pub certs_dir: Option<String>,
    /// disable startup and info messages
    #[arg(long, global = true)]
    pub quiet: bool,
    /// hide sensitive information from logging
    #[arg(long, global = true)]
    pub anonymous: bool,
    /// output logs in JSON format
    #[arg(long, global = true)]
    pub json: bool,
    /// disable strict S3 compatibility by turning on certain performance optimizations
    #[arg(long = "no-compat", global = true, hide = true)]
    pub no_compat: bool,
}

/// The flags and arguments of `s3lite server`.
#[derive(Args, Debug, Clone)]
pub(crate) struct ServerArgs {
    /// specify server configuration via YAML configuration
    #[arg(long, env = "S3LITE_CONFIG", value_name = "FILE")]
    pub config: Option<String>,
    /// bind to a specific ADDRESS:PORT, ADDRESS can be an IP or hostname
    #[arg(long, env = "S3LITE_ADDRESS", default_value = DEFAULT_ADDRESS)]
    pub address: String,
    /// serve the management APIs (admin, KMS) on their own ADDRESS:PORT instead of the S3 address
    #[arg(long = "admin-address", env = "S3LITE_ADMIN_ADDRESS")]
    pub admin_address: Option<String>,
    /// idle timeout is the maximum amount of time to wait for the next request when keep-alive are enabled
    #[arg(long = "idle-timeout", env = "S3LITE_IDLE_TIMEOUT", hide = true, value_parser = go_duration)]
    pub idle_timeout: Option<Duration>,
    /// read header timeout is the amount of time allowed to read request headers
    #[arg(long = "read-header-timeout", env = "S3LITE_READ_HEADER_TIMEOUT", hide = true, value_parser = go_duration)]
    pub read_header_timeout: Option<Duration>,
    /// custom TCP_USER_TIMEOUT for socket buffers
    #[arg(long = "conn-user-timeout", env = "S3LITE_CONN_USER_TIMEOUT", hide = true, value_parser = go_duration)]
    pub conn_user_timeout: Option<Duration>,
    /// bind to the VRF device used by s3.lite services
    #[arg(long, env = "S3LITE_INTERFACE", hide = true)]
    pub interface: Option<String>,
    /// custom DNS cache TTL
    #[arg(long = "dns-cache-ttl", env = "S3LITE_DNS_CACHE_TTL", hide = true, value_parser = go_duration)]
    pub dns_cache_ttl: Option<Duration>,
    /// provide a custom crossdomain-xml configuration to report at http://endpoint/crossdomain.xml
    #[arg(long = "crossdomain-xml", env = "S3LITE_CROSSDOMAIN_XML", hide = true)]
    pub crossdomain_xml: Option<String>,
    /// set global memory limit per server
    #[arg(long, env = "S3LITE_MEMLIMIT", hide = true)]
    pub memlimit: Option<String>,
    #[arg(long = "send-buf-size", env = "S3LITE_SEND_BUF_SIZE", hide = true)]
    pub send_buf_size: Option<i64>,
    #[arg(long = "recv-buf-size", env = "S3LITE_RECV_BUF_SIZE", hide = true)]
    pub recv_buf_size: Option<i64>,
    /// specify the directory to save the server log
    #[arg(long = "log-dir", env = "S3LITE_LOG_DIR", hide = true)]
    pub log_dir: Option<String>,
    /// specify the maximum server log file size in bytes before its rotated
    #[arg(long = "log-size", env = "S3LITE_LOG_SIZE", hide = true)]
    pub log_size: Option<i64>,
    /// specify if we want the rotated logs to be gzip compressed or not
    #[arg(long = "log-compress", env = "S3LITE_LOG_COMPRESS", hide = true)]
    pub log_compress: bool,
    /// specify the log prefix name for the server log
    #[arg(long = "log-prefix", env = "S3LITE_LOG_PREFIX", hide = true)]
    pub log_prefix: Option<String>,
    /// directories (or endpoints) of the drives
    #[arg(value_name = "DIR")]
    pub dirs: Vec<String>,
}

/// The flags and arguments of `s3lite fmt-gen`.
#[derive(Args, Debug, Clone)]
pub(crate) struct FmtGenArgs {
    /// specify erasure code parity
    #[arg(long)]
    pub parity: Option<i64>,
    /// deployment-id of the s3.lite cluster for which format.json is needed
    #[arg(long = "deployment-id", default_value = "")]
    pub deployment_id: String,
    /// bind to a specific ADDRESS:PORT, ADDRESS can be an IP or hostname
    #[arg(long, env = "S3LITE_ADDRESS", default_value = DEFAULT_ADDRESS)]
    pub address: String,
    /// directories (or endpoints) of the drives
    #[arg(value_name = "DIR")]
    pub dirs: Vec<String>,
}

/// The flags and arguments of `s3lite healthcheck`.
#[derive(Args, Debug, Clone)]
pub(crate) struct HealthcheckArgs {
    /// probe the server bound to a specific ADDRESS:PORT, an empty ADDRESS is probed as 127.0.0.1
    #[arg(long, env = "S3LITE_ADDRESS", default_value = DEFAULT_ADDRESS)]
    pub address: String,
    /// probe this base URL (http[s]://HOST:PORT) instead of deriving one from --address and the certs directory
    #[arg(long, env = "S3LITE_HEALTHCHECK_URL", default_value = "")]
    pub url: String,
    /// with the cluster check only: ask whether taking this node down would lose quorum (HTTP 412 means it would)
    #[arg(long)]
    pub maintenance: bool,
    /// overall probe deadline (default: 5s for live/ready, 15s for cluster checks)
    #[arg(long, value_parser = go_duration)]
    pub timeout: Option<Duration>,
    /// live (default), ready, cluster or cluster-read
    #[arg(value_name = "CHECK")]
    pub check: Vec<String>,
}

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum Commands {
    /// start object storage server
    #[command(after_help = SERVER_EXAMPLES)]
    Server(ServerArgs),
    /// Generate format.json files for an erasure server pool
    #[command(name = "fmt-gen", hide = true, after_help = FMT_GEN_EXAMPLES)]
    FmtGen(FmtGenArgs),
    /// Probe the health of a s3.lite server and report it as the exit code
    #[command(after_help = HEALTHCHECK_EXAMPLES)]
    Healthcheck(HealthcheckArgs),
    /// A command this binary does not have.
    #[command(external_subcommand)]
    External(Vec<String>),
}

/// The whole command line.
#[derive(Parser, Debug, Clone)]
#[command(name = "s3lite", about = "S3-compatible object storage", disable_version_flag = true, disable_help_subcommand = true)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,
    /// print the version
    #[arg(short = 'v', long = "version")]
    pub version: bool,
    #[command(subcommand)]
    pub command: Option<Commands>,
}

const SERVER_EXAMPLES: &str = "DIR:
  DIR points to a directory on a filesystem. When you want to combine
  multiple drives into a single large system, pass one directory per
  filesystem separated by space. You may also use a '...' convention
  to abbreviate the directory arguments. Remote directories in a
  distributed setup are encoded as HTTP(s) URIs.

EXAMPLES:
  1. Start s3.lite server on \"/home/shared\" directory.
     $ s3lite server /home/shared

  2. Start single node server with 64 local drives \"/mnt/data1\" to \"/mnt/data64\".
     $ s3lite server /mnt/data{1...64}

  3. Start distributed s3.lite server on a 32-node setup with 32 drives each; run the following command on all nodes.
     $ s3lite server http://node{1...32}.example.com/mnt/export{1...32}

  4. Start distributed s3.lite server in an expanded setup; run the following command on all nodes.
     $ s3lite server http://node{1...16}.example.com/mnt/export{1...32} \\
            http://node{17...64}.example.com/mnt/export{1...64}";

const FMT_GEN_EXAMPLES: &str = "EXAMPLES:
  1. Generate format.json.zip containing format.json files for all drives in a distributed s3.lite server pool of 32 nodes with 32 drives each.
     $ s3lite fmt-gen http://node{1...32}.example.com/mnt/export{1...32}";

const HEALTHCHECK_EXAMPLES: &str = "CHECK:
  live          the process is serving requests (default); touches no external system
  ready         live, plus KMS and etcd reachability when they are configured
  cluster       cluster-wide write quorum across every erasure set
  cluster-read  cluster-wide read quorum across every erasure set

EXIT CODE:
  0 - healthy (with --maintenance: safe to take the node down)
  1 - anything else

EXAMPLES:
  1. Probe local liveness, e.g. as a container HEALTHCHECK:
     $ s3lite healthcheck
  2. Probe readiness of a server on a non-default port:
     $ s3lite healthcheck --address :9010 ready
  3. Ask whether this node can be taken down without losing HA:
     $ s3lite healthcheck --maintenance cluster";

/// What the boot code reads of the command line of `server` and `fmt-gen`: the values with the Go zero value for a flag
/// the command does not have (a duration or size of 0 means "the default of the server").
#[derive(Debug, Clone, Default)]
pub struct StartArgs {
    /// The name of the sub-command (for its help).
    pub command: &'static str,
    pub json: bool,
    pub quiet: bool,
    pub anonymous: bool,
    pub no_compat: bool,
    pub config_dir: Option<String>,
    pub certs_dir: Option<String>,
    pub memlimit: Option<String>,
    pub config: String,
    pub address: String,
    pub admin_address: String,
    pub crossdomain_xml: String,
    pub interface: String,
    pub conn_user_timeout: Duration,
    pub idle_timeout: Duration,
    pub read_header_timeout: Duration,
    pub dns_cache_ttl: Duration,
    pub send_buf_size: i64,
    pub recv_buf_size: i64,
    pub log_dir: String,
    pub log_size: i64,
    pub log_prefix: Option<String>,
    pub log_compress: bool,
    pub dirs: Vec<String>,
}

impl StartArgs {
    fn with_global(command: &'static str, global_args: &GlobalArgs) -> StartArgs {
        StartArgs {
            command,
            json: global_args.json,
            quiet: global_args.quiet,
            anonymous: global_args.anonymous,
            no_compat: global_args.no_compat,
            config_dir: global_args.config_dir.clone(),
            certs_dir: global_args.certs_dir.clone(),
            ..Default::default()
        }
    }

    /// The arguments of `s3lite server`; the timeouts and sizes not given are the defaults of the server.
    pub fn server(global_args: &GlobalArgs, server_args: ServerArgs) -> StartArgs {
        let mib = 4 * 1024 * 1024;
        StartArgs {
            memlimit: server_args.memlimit,
            config: server_args.config.unwrap_or_default(),
            address: server_args.address,
            admin_address: server_args.admin_address.unwrap_or_default(),
            crossdomain_xml: server_args.crossdomain_xml.unwrap_or_default(),
            interface: server_args.interface.unwrap_or_default(),
            conn_user_timeout: server_args.conn_user_timeout.unwrap_or(Duration::from_mins(10)),
            idle_timeout: server_args.idle_timeout.unwrap_or(s3lite_http::internal::http::DEFAULT_IDLE_TIMEOUT),
            read_header_timeout: server_args.read_header_timeout.unwrap_or(s3lite_http::internal::http::DEFAULT_READ_HEADER_TIMEOUT),
            dns_cache_ttl: server_args.dns_cache_ttl.unwrap_or_default(),
            send_buf_size: server_args.send_buf_size.unwrap_or(mib),
            recv_buf_size: server_args.recv_buf_size.unwrap_or(mib),
            log_dir: server_args.log_dir.unwrap_or_default(),
            log_size: server_args.log_size.unwrap_or(10 * mib),
            log_prefix: server_args.log_prefix,
            log_compress: server_args.log_compress,
            dirs: server_args.dirs,
            ..StartArgs::with_global("server", global_args)
        }
    }

    /// The arguments of `s3lite fmt-gen`: no server flags beyond the address.
    pub fn fmt_gen(global_args: &GlobalArgs, f: &FmtGenArgs) -> StartArgs {
        StartArgs { address: f.address.clone(), dirs: f.dirs.clone(), ..StartArgs::with_global("fmt-gen", global_args) }
    }
}

/// The name the binary was started as (the program name of the command line).
pub(crate) fn app_binary_name() -> String {
    std::env::args().next().and_then(|program| std::path::Path::new(&program).file_name().map(|name| name.to_string_lossy().to_string())).unwrap_or_else(|| "s3lite".to_string())
}

/// An environment variable that is never set: the stand-in for the variable of a flag whose variable is empty.
const NO_ENV: &str = "S3LITE_NO_SUCH_VARIABLE";

// The variable of a flag is declared with its primary name; clap reads one name only, so the flag is pointed at the spelling
// that carries the value (`S3LITE_X`, else the legacy `MINIO_X` / `SILO_X`, see `envname`). An empty environment variable
// is no value (clap would parse it, and fail on a duration or a number).
fn resolve_env(arg: clap::Arg) -> clap::Arg {
    let Some(name) = arg.get_env().map(|n| n.to_string_lossy().into_owned()) else { return arg };
    match envname::resolve(&name) {
        Some((spelling, value)) if !value.is_empty() => arg.env(spelling),
        Some(_) => arg.env(NO_ENV),
        None => arg,
    }
}

/// The clap command of the binary under the name it was started as.
pub fn command(name: &str) -> clap::Command {
    let mut cmd = Cli::command().name(name.to_string()).bin_name(name.to_string());
    for sub in COMMAND_NAMES {
        cmd = cmd.mut_subcommand(sub, |subcommand| subcommand.mut_args(resolve_env));
    }
    cmd
}

/// Parses `args` (the program name first). `Ok(None)` means the output was a help text and the process is done.
pub fn parse(name: &str, args: &[String]) -> Result<Option<Cli>, clap::Error> {
    let mut matches = match command(name).try_get_matches_from(args) {
        Ok(command_matches) => command_matches,
        Err(error) if !error.use_stderr() => {
            error.print()?;
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    Cli::from_arg_matches_mut(&mut matches).map(Some)
}

/// The help of one sub-command, as `s3lite server --help` prints it.
pub(crate) fn command_help(name: &str, command_name: &str) -> String {
    let mut cmd = command(name);
    match cmd.find_subcommand_mut(command_name) {
        Some(sub) => sub.render_long_help().to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests;
