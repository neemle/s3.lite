use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::pkg::net as xnet;
use std::io::{BufRead, IsTerminal};
use std::sync::atomic::Ordering;
use s3lite_api::internal::{auth, color, config, handlers, kms, logger};
use s3lite_api::pkg::{certs, console, env};
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_api::domain::kernel::units;
use s3lite_api::s3_client::pkg::set;
use s3lite_api::kms_go::kes;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;

// github.com/dustin/go-humanize
 // github.com/fatih/color
 // github.com/go-openapi/loads
 // github.com/inconshreveable/mousetrap
 // github.com/miekg/dns
 // cli
 // kms-go/kes
 // Go stdlib errors: Is / New
 // path
 // net
 // s3client/pkg/set















/// Whether the console output of the process is colored: both outputs are terminals, `NO_COLOR` is not set and the terminal is
/// not `dumb`.
pub(crate) fn color_enabled(stdout_is_terminal: bool, stderr_is_terminal: bool, no_color: &str, term: &str) -> bool {
    stdout_is_terminal && stderr_is_terminal && no_color.is_empty() && term != "dumb"
}

/// Whether the process runs in a CI/CD pipeline: either variable is set.
pub(crate) fn is_ci_cd(ci_cd: &str, ci: &str) -> bool {
    !ci_cd.is_empty() || !ci.is_empty()
}

/// Colors stay on only where they are wanted.
pub(crate) fn apply_color_choice(enabled: bool) {
    if !enabled {
        color::turn_off();
    }
}

// func init()
pub fn init(app: App) {
    apply_color_choice(color_enabled(std::io::stdout().is_terminal(), std::io::stderr().is_terminal(), &env::get_value("NO_COLOR", ""), &env::get_value("TERM", "")));

    logger::register_error(Arc::new(|intro_msg: &str, err: &Error, json_flag: bool| config::fmt_error(intro_msg, Some(err), json_flag)));

    app.cells.rt.is_cicd.store(is_ci_cd(&env::get_value("S3LITE_CI_CD", ""), &env::get_value("CI", "")), Ordering::SeqCst);

    console::set_debug_color(""); // fcolor.New() (no attributes) == empty SGR prefix
}

/// The directory `directory` (made absolute and created when it does not exist).
pub(crate) fn new_config_dir(directory: &str) -> Result<Arc<ConfigDir>> {
    if directory.is_empty() {
        return Err(anyhow!("provided option cannot be empty"));
    }

    // Disallow relative paths, figure out absolute paths.
    let dir_abs = std::path::absolute(directory)?.to_string_lossy().to_string();
    mkdir_all_ignore_perm(&dir_abs).map_err(|error| anyhow!("unable to create the directory `{dir_abs}`: {error}"))?;

    Ok(Arc::new(ConfigDir { path: dir_abs }))
}

/// The server context the command line selects: the output mode, the listen addresses, the timeouts and the drives.
pub(crate) fn build_server_ctxt(ctx: &StartArgs, ctxt: &mut ServerCtxt) -> BootResult<()> {
    set_server_ctxt_addrs(ctx, ctxt);

    // Strict S3 compatibility of the incoming PUT and POST payload validation.
    ctxt.strict_s3_compat = true;

    if let Some(directory) = &ctx.certs_dir {
        ctxt.certs_dir = directory.clone();
        ctxt.certs_dir_set = true;
    }

    set_server_ctxt_mem_limit(ctx, ctxt).or_boot_error("Unable to prepare the list of endpoints")?;

    ctxt.interface = ctx.interface.clone();
    ctxt.user_timeout = ctx.conn_user_timeout;
    ctxt.send_buf_size = ctx.send_buf_size as isize;
    ctxt.recv_buf_size = ctx.recv_buf_size as isize;
    ctxt.idle_timeout = ctx.idle_timeout;
    ctxt.read_header_timeout = ctx.read_header_timeout;

    if ctx.config.is_empty() {
        let set_drive_count = s3lite_api::pkg::env::get_int(ENV_ERASURE_SET_DRIVE_COUNT, 0).or_boot_error("Unable to read the erasure set drive count")? as u64;
        merge_disks_layout_from_args(&server_cmd_args(ctx)?, set_drive_count, ctxt).or_boot_error("Unable to prepare the list of endpoints")
    } else {
        merge_server_ctxt_from_config_file(&ctx.config, ctxt).or_boot_error("Unable to prepare the list of endpoints")
    }
}

/// The flags of the command line that select the output mode and the listen addresses.
pub(crate) fn set_server_ctxt_addrs(ctx: &StartArgs, ctxt: &mut ServerCtxt) {
    // Get "json" flag from command line argument and
    ctxt.json = ctx.json;
    // Get quiet flag from command line argument.
    ctxt.quiet = ctx.quiet;
    // Get anonymous flag from command line argument.
    ctxt.anonymous = ctx.anonymous;
    // Fetch address option
    ctxt.addr = ctx.address.clone();

    // Fetch the address of the management APIs: empty serves them on the S3 address.
    ctxt.admin_addr = ctx.admin_address.clone();
    // The directory of the web console: empty looks for the default one.
    ctxt.console_dir = ctx.console_dir.clone();
}

/// The memory limit: `--memlimit` capped by the available memory.
pub(crate) fn set_server_ctxt_mem_limit(ctx: &StartArgs, ctxt: &mut ServerCtxt) -> Result<()> {
    let mem_avail = available_memory();
    if let Some(memlimit) = ctx.memlimit.clone() {
        let mlimit = units::parse_bytes(&memlimit)?;
        if mlimit > mem_avail {
            logger::info(
                "WARNING: maximum memory available (%s) smaller than specified --memlimit=%s, ignoring --memlimit value",
                &[&units::ibytes(mem_avail), &memlimit],
            );
        }
        ctxt.mem_limit = mlimit;
    } else {
        ctxt.mem_limit = mem_avail;
    }

    if mem_avail < ctxt.mem_limit {
        ctxt.mem_limit = mem_avail;
    }
    Ok(())
}

pub(crate) fn handle_common_args(app: App, ctxt: ServerCtxt) -> BootResult<()> {
    if ctxt.json {
        logger::enable_json();
    }
    if ctxt.quiet {
        logger::enable_quiet();
    }
    if ctxt.anonymous {
        logger::enable_anonymous();
    }

    let address = ctxt.addr.clone();

    set_server_host_port(app, &address)?;

    *app.cells.rt.srv_addr.write() = address;

    *app.cells.rt.config_dir.write() = new_config_dir(&app.cells.rt.default_config_dir.get_value()).or_boot_error("Unable to initialize the config directory")?;
    init_certs_dirs(app, &ctxt.certs_dir)?;

    mkdir_all_ignore_perm(&app.cells.rt.certs_ca_dir.read().get_value()).or_boot_error(format!("Unable to create certs CA directory at {}", app.cells.rt.certs_ca_dir.read().get_value()).as_str())
}

/// The host and the port of the S3 address; port 0 selects a free port.
fn set_server_host_port(app: App, address: &str) -> BootResult<()> {
    let (host, port) = must_split_host_port(address);
    *app.cells.rt.srv_host.write() = host;
    *app.cells.rt.srv_port.write() = port;
    if *app.cells.rt.srv_port.read() == "0" {
        *app.cells.rt.srv_port.write() = xnet::get_free_port().or_boot_error("Unable to get free port for S3 API on the host")?.string();
        app.cells.rt.dynamic_api_port.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Set the certs and CAs directories.
pub(crate) fn init_certs_dirs(app: App, certs_dir: &str) -> BootResult<()> {
    let directory = if certs_dir.is_empty() { app.cells.rt.default_certs_dir.get_value() } else { certs_dir.to_string() };
    *app.cells.rt.certs_dir.write() = new_config_dir(&directory).or_boot_error("Unable to initialize the certs directory")?;
    *app.cells.rt.certs_ca_dir.write() = Arc::new(ConfigDir { path: std::path::Path::new(&app.cells.rt.certs_dir.read().get_value()).join(CERTS_CA_DIR).to_string_lossy().to_string() });
    Ok(())
}

/// How often the DNS cache is refreshed: the TTL of the command line, else 30 seconds in an orchestrated deployment (its DNS
/// changes fast) and 10 minutes on bare metal.
pub(crate) fn dns_refresh_interval(requested: Duration, orchestrated: bool) -> Duration {
    if requested > Duration::ZERO {
        requested
    } else if orchestrated {
        Duration::from_secs(30)
    } else {
        Duration::from_mins(10)
    }
}

pub(crate) fn run_dns_cache(ctx: &StartArgs) {
    let interval = dns_refresh_interval(ctx.dns_cache_ttl, *ORCHESTRATED);
    // Call to refresh will refresh names in cache.
    spawn_supervised("DNS cache refresh", GLOBAL_CONTEXT.to_token(), move || refresh_dns_cache(interval, GLOBAL_CONTEXT.to_token()));
}

/// Refreshes the names of the DNS cache every `interval` until `cancel` is cancelled.
pub(crate) async fn refresh_dns_cache(interval: Duration, cancel: tokio_util::sync::CancellationToken) {
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                GLOBAL_DNS_CACHE.refresh().await;
            }

            _ = cancel.cancelled() => {
                return;
            }
        }
    }
}

pub(crate) fn is_valid_env_name(name: &str) -> bool {
    // utf8.ValidString is always true for &str
    if name == "" {
        return false;
    }
    for ch in name.chars() {
        // TODO(port): unicode.IsGraphic approximated by !is_control()
        if ch == '=' || ch.is_whitespace() || ch.is_control() {
            return false;
        }
    }
    true
}

pub(crate) fn trim_export_prefix(env_entry: &str) -> String {
    let rest = match env_entry.strip_prefix("export") {
        Some(remainder) if remainder != "" => remainder,
        _ => return env_entry.to_string(),
    };
    let trimmed = rest.trim_start_matches(|character: char| character.is_whitespace());
    if trimmed.len() == rest.len() {
        return env_entry.to_string();
    }
    trimmed.to_string()
}
