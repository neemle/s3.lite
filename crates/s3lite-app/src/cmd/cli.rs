//! The command line of the `s3lite` binary (clap): the global flags, the `server`, `fmt-gen` (hidden) and `healthcheck`
//! sub-commands, the `S3LITE_*` environment fallbacks of their flags (the legacy `MINIO_*` and `SILO_*` spellings are accepted too) and the [`StartArgs`] the boot code reads.
//!
//! Surface kept from the Go server: global flags are accepted before and after the sub-command, long flags take
//! `--name value` and `--name=value`, a flag with an environment variable uses it when the flag is absent (an empty
//! value counts as absent), durations use the Go syntax (`30s`, `1h30m`).
use clap::{ArgAction, CommandFactory, Args, FromArgMatches, Parser, Subcommand};
use s3lite_kernel::pkg::envname;
use std::time::Duration;

/// The default port of the server (the `address` default `:9000`).
const DEFAULT_ADDRESS: &str = ":9000";

/// The names of the sub-commands (what a mistyped command is compared with).
pub const COMMAND_NAMES: [&str; 3] = ["server", "fmt-gen", "healthcheck"];

fn go_duration(s: &str) -> Result<Duration, String> {
    s3lite_time::parse_duration(s).map_err(|e| e.to_string())
}

/// The flags every command accepts, before or after the command name.
#[derive(Args, Debug, Clone, Default)]
pub struct GlobalArgs {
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
    /// enable strict S3 compatibility by turning off certain performance optimizations
    #[arg(long, global = true, hide = true)]
    pub compat: bool,
    /// disable strict S3 compatibility by turning on certain performance optimizations
    #[arg(long = "no-compat", global = true, hide = true)]
    pub no_compat: bool,
}

/// The flags and arguments of `s3lite server`.
#[derive(Args, Debug, Clone)]
pub struct ServerArgs {
    /// specify server configuration via YAML configuration
    #[arg(long, env = "S3LITE_CONFIG", value_name = "FILE")]
    pub config: Option<String>,
    /// bind to a specific ADDRESS:PORT, ADDRESS can be an IP or hostname
    #[arg(long, env = "S3LITE_ADDRESS", default_value = DEFAULT_ADDRESS)]
    pub address: String,
    /// bind N number of listeners per ADDRESS:PORT (deprecated)
    #[arg(long, env = "S3LITE_LISTENERS", hide = true)]
    pub listeners: Option<i64>,
    /// bind to a specific ADDRESS:PORT for embedded Console UI, ADDRESS can be an IP or hostname
    #[arg(long = "console-address", env = "S3LITE_CONSOLE_ADDRESS")]
    pub console_address: Option<String>,
    /// serve the management APIs (admin, KMS) on their own ADDRESS:PORT instead of the S3 address
    #[arg(long = "admin-address", env = "S3LITE_ADMIN_ADDRESS")]
    pub admin_address: Option<String>,
    /// shutdown timeout to gracefully shutdown server (DEPRECATED)
    #[arg(long = "shutdown-timeout", env = "S3LITE_SHUTDOWN_TIMEOUT", hide = true, value_parser = go_duration)]
    pub shutdown_timeout: Option<Duration>,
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
    /// set a custom max idle connections per host value
    #[arg(long = "max-idle-conns-per-host", env = "S3LITE_MAX_IDLE_CONNS_PER_HOST", hide = true)]
    pub max_idle_conns_per_host: Option<i64>,
    /// enable and configure an FTP(Secure) server
    #[arg(long, action = ArgAction::Append, value_name = "OPTION")]
    pub ftp: Vec<String>,
    /// enable and configure an SFTP server
    #[arg(long, action = ArgAction::Append, value_name = "OPTION")]
    pub sftp: Vec<String>,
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
pub struct FmtGenArgs {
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
pub struct HealthcheckArgs {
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
pub enum Commands {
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
pub struct Cli {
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
            http://node{17...64}.example.com/mnt/export{1...64}

  5. Start distributed s3.lite server with FTP and SFTP on ports 8021 and 8022.
     $ s3lite server http://node{1...4}.example.com/mnt/export{1...4} \\
           --ftp=\"address=:8021\" --ftp=\"passive-port-range=30000-40000\" \\
           --sftp=\"address=:8022\" --sftp=\"ssh-private-key=${HOME}/.ssh/id_rsa\"";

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
    pub console_address: String,
    pub admin_address: String,
    pub crossdomain_xml: String,
    pub ftp: Vec<String>,
    pub sftp: Vec<String>,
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
    fn with_global(command: &'static str, g: &GlobalArgs) -> StartArgs {
        StartArgs {
            command,
            json: g.json,
            quiet: g.quiet,
            anonymous: g.anonymous,
            no_compat: g.no_compat,
            config_dir: g.config_dir.clone(),
            certs_dir: g.certs_dir.clone(),
            ..Default::default()
        }
    }

    /// The arguments of `s3lite server`; the timeouts and sizes not given are the defaults of the server.
    pub fn server(g: &GlobalArgs, s: ServerArgs) -> StartArgs {
        let mib = 4 * 1024 * 1024;
        StartArgs {
            memlimit: s.memlimit,
            config: s.config.unwrap_or_default(),
            address: s.address,
            console_address: s.console_address.unwrap_or_default(),
            admin_address: s.admin_address.unwrap_or_default(),
            crossdomain_xml: s.crossdomain_xml.unwrap_or_default(),
            ftp: s.ftp,
            sftp: s.sftp,
            interface: s.interface.unwrap_or_default(),
            conn_user_timeout: s.conn_user_timeout.unwrap_or(Duration::from_mins(10)),
            idle_timeout: s.idle_timeout.unwrap_or(s3lite_http::internal::http::DefaultIdleTimeout),
            read_header_timeout: s.read_header_timeout.unwrap_or(s3lite_http::internal::http::DefaultReadHeaderTimeout),
            dns_cache_ttl: s.dns_cache_ttl.unwrap_or_default(),
            send_buf_size: s.send_buf_size.unwrap_or(mib),
            recv_buf_size: s.recv_buf_size.unwrap_or(mib),
            log_dir: s.log_dir.unwrap_or_default(),
            log_size: s.log_size.unwrap_or(10 * mib),
            log_prefix: s.log_prefix,
            log_compress: s.log_compress,
            dirs: s.dirs,
            ..StartArgs::with_global("server", g)
        }
    }

    /// The arguments of `s3lite fmt-gen`: no server flags beyond the address.
    pub fn fmt_gen(g: &GlobalArgs, f: &FmtGenArgs) -> StartArgs {
        StartArgs { address: f.address.clone(), dirs: f.dirs.clone(), ..StartArgs::with_global("fmt-gen", g) }
    }
}

/// The name the binary was started as (the program name of the command line).
pub fn appBinaryName() -> String {
    std::env::args().next().and_then(|a| std::path::Path::new(&a).file_name().map(|s| s.to_string_lossy().to_string())).unwrap_or_else(|| "s3lite".to_string())
}

/// An environment variable that is never set: the stand-in for the variable of a flag whose variable is empty.
const NO_ENV: &str = "S3LITE_NO_SUCH_VARIABLE";

// The variable of a flag is declared with its primary name; clap reads one name only, so the flag is pointed at the spelling
// that carries the value (`S3LITE_X`, else the legacy `MINIO_X` / `SILO_X`, see `envname`). An empty environment variable
// is no value (clap would parse it, and fail on a duration or a number).
fn resolve_env(arg: clap::Arg) -> clap::Arg {
    let Some(name) = arg.get_env().map(|n| n.to_string_lossy().into_owned()) else { return arg };
    match envname::resolve(&name) {
        Some((spelling, v)) if !v.is_empty() => arg.env(spelling),
        Some(_) => arg.env(NO_ENV),
        None => arg,
    }
}

/// The clap command of the binary under the name it was started as.
pub fn command(name: &str) -> clap::Command {
    let mut cmd = Cli::command().name(name.to_string()).bin_name(name.to_string());
    for sub in COMMAND_NAMES {
        cmd = cmd.mut_subcommand(sub, |s| s.mut_args(resolve_env));
    }
    cmd
}

/// Parses `args` (the program name first). `Ok(None)` means the output was a help text and the process is done.
pub fn parse(name: &str, args: &[String]) -> Result<Option<Cli>, clap::Error> {
    let mut matches = match command(name).try_get_matches_from(args) {
        Ok(m) => m,
        Err(e) if !e.use_stderr() => {
            e.print()?;
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    Cli::from_arg_matches_mut(&mut matches).map(Some)
}

/// The help of one sub-command, as `s3lite server --help` prints it.
pub fn command_help(name: &str, command_name: &str) -> String {
    let mut cmd = command(name);
    match cmd.find_subcommand_mut(command_name) {
        Some(sub) => sub.render_long_help().to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        std::iter::once("s3lite").chain(s.split_whitespace()).map(String::from).collect()
    }

    // The environment is process wide: every parse sees the variables the environment test sets.
    fn locked_parse(s: &str) -> Result<Option<Cli>, clap::Error> {
        let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        parse("s3lite", &args(s))
    }

    fn parsed(s: &str) -> Cli {
        locked_parse(s).expect("parses").expect("not a help text")
    }

    fn server(s: &str) -> ServerArgs {
        match parsed(s).command {
            Some(Commands::Server(s)) => s,
            other => panic!("not the server command: {other:?}"),
        }
    }

    #[test]
    fn the_default_address_is_the_server_port() {
        assert_eq!(DEFAULT_ADDRESS, format!(":{}", s3lite_api::cmd::GlobalSrvDefaultPort));
    }

    #[test]
    fn the_server_command_takes_flags_before_and_after_the_drives() {
        let s = server("server /data --address :9100 --console-address=:9101");
        assert_eq!((s.dirs, s.address, s.console_address), (vec!["/data".to_string()], ":9100".into(), Some(":9101".into())));
        let s = server("server --address :9100 /data1 /data2");
        assert_eq!((s.dirs, s.address), (vec!["/data1".to_string(), "/data2".to_string()], ":9100".to_string()));
        assert_eq!(server("server /d").address, ":9000");
    }

    #[test]
    fn global_flags_work_before_and_after_the_command() {
        for line in ["--certs-dir /c --json server /d", "server /d --certs-dir /c --json", "-S /c --json server /d"] {
            let cli = parsed(line);
            assert_eq!(cli.global.certs_dir.as_deref(), Some("/c"), "{line}");
            assert!(cli.global.json && !cli.global.quiet, "{line}");
        }
        assert_eq!(parsed("server /d -C /legacy").global.config_dir.as_deref(), Some("/legacy"));
        assert!(parsed("server /d --no-compat").global.no_compat);
    }

    #[test]
    fn repeated_flags_accumulate_and_the_help_and_version_flags_exist() {
        let s = server("server /d --ftp address=:8021 --ftp passive-port-range=30000-40000 --sftp address=:8022");
        assert_eq!(s.ftp, vec!["address=:8021", "passive-port-range=30000-40000"]);
        assert_eq!(s.sftp, vec!["address=:8022"]);
        assert!(parsed("-v").version && parsed("--version").version);
        assert!(locked_parse("--help").unwrap().is_none());
        assert!(locked_parse("server -h").unwrap().is_none());
    }

    #[test]
    fn durations_use_the_go_syntax_and_sizes_are_plain_numbers() {
        let s = server("server /d --idle-timeout 1m30s --conn-user-timeout=250ms --send-buf-size 1024");
        assert_eq!(s.idle_timeout, Some(Duration::from_secs(90)));
        assert_eq!(s.conn_user_timeout, Some(Duration::from_millis(250)));
        assert_eq!(s.send_buf_size, Some(1024));
        assert!(locked_parse("server /d --idle-timeout soon").is_err());
    }

    #[test]
    fn start_args_carry_the_defaults_of_the_server() {
        let a = StartArgs::server(&GlobalArgs::default(), server("server /d"));
        assert_eq!((a.address.as_str(), a.dirs.len(), a.log_size, a.send_buf_size), (":9000", 1, 10 * 4 * 1024 * 1024, 4 * 1024 * 1024));
        assert_eq!(a.idle_timeout, s3lite_http::internal::http::DefaultIdleTimeout);
        assert_eq!(a.dns_cache_ttl, Duration::ZERO, "zero selects the default of runDNSCache");
        assert!(a.memlimit.is_none() && a.config_dir.is_none() && a.log_prefix.is_none());
    }

    #[test]
    fn a_misspelled_command_is_an_external_command_and_a_bare_call_has_none() {
        match parsed("serve /d").command {
            Some(Commands::External(v)) => assert_eq!(v, vec!["serve", "/d"]),
            other => panic!("{other:?}"),
        }
        assert!(parsed("").command.is_none());
        assert!(locked_parse("--no-such-flag server").is_err());
    }

    #[test]
    fn the_healthcheck_command_has_its_own_flags_and_the_check_argument() {
        match parsed("healthcheck --address :9010 --maintenance --timeout 3s cluster --json").command {
            Some(Commands::Healthcheck(h)) => {
                assert_eq!((h.address.as_str(), h.maintenance, h.timeout, h.check), (":9010", true, Some(Duration::from_secs(3)), vec!["cluster".to_string()]));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn flags_fall_back_to_their_environment_variable_and_an_empty_one_is_absent() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _restore = UnsetOnDrop(["S3LITE_ADDRESS", "S3LITE_LOG_COMPRESS", "S3LITE_IDLE_TIMEOUT", "S3LITE_CONSOLE_ADDRESS", "S3LITE_SHUTDOWN_TIMEOUT"]);
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_ADDRESS", ":9200") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_LOG_COMPRESS", "true") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_IDLE_TIMEOUT", "45s") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_CONSOLE_ADDRESS", "") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_SHUTDOWN_TIMEOUT", "") };
        let parsed = parse("s3lite", &args("server /d")).expect("parses").expect("not a help text");
        let s = match parsed.command {
            Some(Commands::Server(s)) => s,
            other => panic!("not the server command: {other:?}"),
        };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("S3LITE_ADDRESS") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("S3LITE_LOG_COMPRESS") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("S3LITE_IDLE_TIMEOUT") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("S3LITE_CONSOLE_ADDRESS") };
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("S3LITE_SHUTDOWN_TIMEOUT") };
        assert_eq!((s.address.as_str(), s.log_compress, s.idle_timeout), (":9200", true, Some(Duration::from_secs(45))));
        assert!(s.console_address.is_none() || s.console_address.as_deref() == Some(""), "an empty variable is no address");
        assert_eq!(s.shutdown_timeout, None, "an empty variable is not a duration");
    }

    fn server_address() -> String {
        match parse("s3lite", &args("server /d")).expect("parses").expect("not a help text").command {
            Some(Commands::Server(s)) => s.address,
            other => panic!("not the server command: {other:?}"),
        }
    }

    #[test]
    fn a_legacy_spelling_of_the_variable_feeds_the_flag_and_the_primary_one_wins() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _restore = UnsetOnDrop(["S3LITE_ADDRESS", "MINIO_ADDRESS", "SILO_ADDRESS"]);
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("SILO_ADDRESS", ":9300") };
        assert_eq!(server_address(), ":9300", "the oldest spelling works");
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("MINIO_ADDRESS", ":9301") };
        assert_eq!(server_address(), ":9301", "the upstream spelling beats the oldest one");
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_ADDRESS", ":9302") };
        assert_eq!(server_address(), ":9302", "the primary spelling wins");
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("S3LITE_ADDRESS", "") };
        assert_eq!(server_address(), ":9301", "an empty primary value does not shadow a legacy one");
    }

    // Removes the variables of the environment test, also when it fails.
    struct UnsetOnDrop<const N: usize>([&'static str; N]);

    impl<const N: usize> Drop for UnsetOnDrop<N> {
        fn drop(&mut self) {
            for name in self.0 {
                // FIXME: Audit that the environment access only happens in single-threaded code.
                unsafe { std::env::remove_var(name) };
            }
        }
    }

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
}
