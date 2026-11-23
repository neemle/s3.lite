use crate::cmd::*;
use s3lite_api::prelude::*;
use s3lite_api::internal::http as xhttp;
use s3lite_api::internal::ioutil as xioutil;
use std::io::Write as _;
use s3lite_api::internal::{config, handlers, logger};
use s3lite_api::pkg::{certs, env};
use std::sync::atomic::Ordering;
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;
use s3lite_api::internal::config::notify;
use s3lite_time::Timestamp;
use s3lite_api::s3_client::pkg::set;
use std::future::Future;
use crate::cmd::server_main::set_global_internode_interface;

// cli

 // github.com/dustin/go-humanize
 // gopkg.in/yaml.v2
 // stdlib log

















// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

/// The drives of the server: the environment variable of the arguments, else of the volumes, else the command line. A command
/// line without drives (or asking for `help`) is a usage error.
pub(crate) fn server_cmd_args(ctx: &StartArgs) -> BootResult<Vec<String>> {
    let mut args_env = lookup_args_env(config::ENV_ARGS)?;
    if args_env.is_empty() {
        args_env = lookup_args_env(config::ENV_VOLUMES)?;
    }
    if args_env.is_empty() {
        if ctx.dirs.first().is_none_or(|first| first == "help") {
            return Err(BootError::Usage(cli::command_help(&cli::app_binary_name(), "server")));
        }
        return Ok(ctx.dirs.clone());
    }
    Ok(args_env.split_whitespace().map(std::string::ToString::to_string).collect())
}

/// The value of the environment variable `name` that holds the server arguments; an invalid one is an error.
fn lookup_args_env(name: &str) -> BootResult<String> {
    env::lookup_env(name)
        .map(|(value, _, _)| value)
        .map_err(|error| BootError::fatal(format!("Unable to validate passed arguments in {name}:{}", s3lite_kernel::pkg::envname::var(name).unwrap_or_default()), error))
}

pub(crate) fn config_common_to_srv_ctx(cf: config::ServerConfigCommon, ctxt: &mut ServerCtxt) {
    ctxt.root_user = cf.root_user.clone();
    ctxt.root_pwd = cf.root_pwd.clone();

    if cf.addr != "" {
        ctxt.addr = cf.addr.clone();
    }
    if cf.certs_dir != "" {
        ctxt.certs_dir = cf.certs_dir.clone();
        ctxt.certs_dir_set = true;
    }
}

pub(crate) fn merge_server_ctxt_from_config_file(config_file: &str, ctxt: &mut ServerCtxt) -> Result<()> {
    let reader = xioutil::read_file(config_file)?;

    let cv: config::ServerConfigVersion = serde_yaml_ng::from_slice(&reader)?;

    match cv.version.as_str() {
        "v1" | "v2" => {}
        _ => {
            return Err(anyhow!("unexpected version: {}", cv.version));
        }
    }

    let cf_common: config::ServerConfigCommon = serde_yaml_ng::from_slice(&reader)?;

    config_common_to_srv_ctx(cf_common, ctxt);

    let drive_count = env::get_int(ENV_ERASURE_SET_DRIVE_COUNT, 0)?;
    let set_drive_count = drive_count as u64;

    let pools = match cv.version.as_str() {
        "v1" => pools_of_config_v1(&reader, set_drive_count)?,
        "v2" => pools_of_config_v2(&reader, set_drive_count)?,
        _ => Vec::new(),
    };
    ctxt.layout = build_disks_layout_from_conf_file(&pools)?;
    Ok(())
}

/// The pools of a version 1 config file: the list of arguments of each pool.
pub(crate) fn pools_of_config_v1(reader: &[u8], set_drive_count: u64) -> Result<Vec<PoolArgs>> {
    let cf_v1: config::ServerConfigV1 = serde_yaml_ng::from_slice(reader)?;

    let mut pools = Vec::with_capacity(cf_v1.pools.len());
    for list in cf_v1.pools.iter() {
        pools.push(PoolArgs {
            args: list.clone(),
            set_drive_count: set_drive_count,
        });
    }
    Ok(pools)
}

/// The pools of a version 2 config file: the arguments and the set drive count of each pool (the environment wins).
pub(crate) fn pools_of_config_v2(reader: &[u8], set_drive_count: u64) -> Result<Vec<PoolArgs>> {
    let cf: config::ServerConfig = serde_yaml_ng::from_slice(reader)?;

    let mut pools = Vec::with_capacity(cf.pools.len());
    for list in cf.pools.iter() {
        let mut drive_count_ = list.set_drive_count;
        if set_drive_count > 0 {
            drive_count_ = set_drive_count;
        }
        pools.push(PoolArgs {
            args: list.args.clone(),
            set_drive_count: drive_count_,
        });
    }
    Ok(pools)
}

pub(crate) fn server_handle_cmd_args(app: App, ctxt: ServerCtxt) -> BootResult<()> {
    handle_common_args(app, ctxt.clone())?;

    check_local_server_addr(&app.cells.rt.srv_addr.read()).or_boot_error("Unable to validate passed arguments")?;

    load_tls_and_root_c_as(app)?;
    setup_server_endpoints(app, &ctxt)?;

    *app.cells.rt.local_node_name.write() = get_local_peer(&app.cells.rt.endpoints.read(), &app.cells.rt.srv_host.read(), &app.cells.rt.srv_port.read());
    let node_name_sum = Sha256::digest(app.cells.rt.local_node_name.read().as_bytes());
    *app.cells.rt.local_node_name_hex.write() = hex::encode(node_name_sum);

    // Initialize, see which NIC the service is running on, and save it as global value
    set_global_internode_interface(app, &ctxt.interface);

    *app.cells.rt.tcp_options.write() = xhttp::TCPOptions {
        user_timeout: ctxt.user_timeout.as_millis() as i32,
        // FIXME: Bring this back when we have valid way to handle deadlines
        //		DriveOPTimeout: globalDriveConfig.read().GetOPTimeout,
        interface: ctxt.interface.clone(),
        send_buf_size: ctxt.send_buf_size as i32,
        recv_buf_size: ctxt.recv_buf_size as i32,
        idle_timeout: ctxt.idle_timeout,
        ..Default::default()
    };

    setup_transports(app, &ctxt);

    // If a process already listens on LOCALIPADDR:PORT, net.Listen() may fall back
    // to IPv6 address ie s3.lite will start listening on IPv6 address whereas another
    // (non-)s3.lite process is listening on IPv4 of given port.
    // To avoid this error situation we check for port availability.
    xhttp::check_port_availability(&app.cells.rt.srv_host.read(), &app.cells.rt.srv_port.read(), app.cells.rt.tcp_options.read().clone()).or_boot_error("Unable to start the server")
}

/// Check and load the TLS certificates and the Root CAs.
pub(crate) fn load_tls_and_root_c_as(app: App) -> BootResult<()> {
    // Check and load TLS certificates.
    let (public_certs, tls_certs, is_tls) = get_tls_config(app).or_boot_error("Unable to load the TLS configuration")?;
    *app.cells.rt.public_certs.write() = public_certs;
    *app.cells.rt.tls_certs.write() = tls_certs.map(Arc::new);
    app.cells.rt.is_tls.store(is_tls, Ordering::SeqCst);

    // Check and load Root CAs.
    let mut root_c_as = certs::get_root_c_as(&app.cells.rt.certs_ca_dir.read().get_value()).or_boot_error("Failed to read root CAs")?;

    // Add the global public crts as part of global root CAs
    for public_crt in app.cells.rt.public_certs.read().iter() {
        root_c_as.add_cert(public_crt);
    }
    *app.cells.rt.root_c_as.write() = Some(Arc::new(root_c_as.0.clone()));

    // Register root CAs for remote ENVs
    env::register_global_c_as(&root_c_as.0);
    Ok(())
}

/// Create the endpoints of the layout and record the setup type they make.
pub(crate) fn setup_server_endpoints(app: App, ctxt: &ServerCtxt) -> BootResult<()> {
    let (endpoints, setup_type) = s3lite_services::envs::types_env::with_endpoint_ctx(&app.life, &app.cells.rt, |server| create_server_endpoints(&app.cells.rt.srv_addr.read(), &ctxt.layout.pools, ctxt.layout.legacy, server))
        .or_boot_error("Invalid command line arguments")?;
    *app.cells.rt.endpoints.write() = endpoints;
    *app.cells.rt.nodes.write() = app.cells.rt.endpoints.read().get_nodes();

    app.cells.rt.is_erasure.store(setup_type == ErasureSetupType || setup_type == DistErasureSetupType, Ordering::SeqCst);
    app.cells.rt.is_dist_erasure.store(setup_type == DistErasureSetupType, Ordering::SeqCst);
    app.cells.rt.is_erasure_sd.store(setup_type == ErasureSDSetupType, Ordering::SeqCst);
    require_fixed_port(app.cells.rt.dynamic_api_port.load(Ordering::SeqCst), setup_type == DistErasureSetupType, &ctxt.addr)
}

/// A distributed setup cannot let the system choose the port of the server (the other nodes could not find it).
pub(crate) fn require_fixed_port(dynamic_port: bool, distributed: bool, address: &str) -> BootResult<()> {
    if dynamic_port && distributed {
        return Err(BootError::fatal(format!("Invalid --address=\"{address}\", port '0' is not allowed in a distributed erasure coded setup"), RequestError::InvalidArgument));
    }
    Ok(())
}

/// The transports to the other nodes and to the remote targets, the proxy endpoints and the forwarder over them.
pub(crate) fn setup_transports(app: App, ctxt: &ServerCtxt) {
    // allow transport to be HTTP/1.1 for proxying.
    *app.infra.internode_transport.write() = Some(new_internode_http_transport(app.host_ports(), ctxt.max_idle_conns_per_host as i32)());
    *app.repl.remote_target_transport.write() = Some(new_remote_target_http_transport(app.host_ports(), false)());
    *app.cells.rt.proxy_endpoints.write() = get_proxy_endpoints(&app.cells.rt.endpoints.read(), app.repl.remote_target_transport.read().clone());

    *app.infra.forwarder.write() = Some(Arc::new(handlers::new_forwarder(handlers::Forwarder {
        pass_host: true,
        source_trust: Arc::new(handlers::SourceTrust::from_env().0),
        round_tripper: None, // TODO(compile): Forwarder.RoundTripper is a reqwest::Client (defaults to a new client); should be globalRemoteTargetTransport
        logger: Some(Arc::new(|err: &Error| {
            if !logger::errors_is_msg(err, "context canceled") {
                proxy_log_if(&GLOBAL_CONTEXT, Some(err), &[]);
            }
        })),
        ..Default::default()
    })));
}

pub(crate) fn fatal_server_config_error(err: &Error) -> bool {
    if s3lite_errkit::find::<_, config::Err>(&err).is_some() {
        return true;
    }
    s3lite_errkit::find::<_, notify::LegacyDatabaseTargetError>(&err).is_some()
}
