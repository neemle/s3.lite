//! PORT OF go-src/cmd/ftp-server.go (171 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::env::{authentication_failed, GatewayCtx};
use crate::prelude::*;
use crate::internal::logger;
use libunftp::options::{ActivePassiveMode, FtpsRequired, PassiveHost};
use libunftp::ServerBuilder;
use std::sync::LazyLock;

// failStart reports why the FTP server cannot start and stops the gateway.
fn failStart(err: Error) {
    logger::Fatal(err, "unable to start FTP server", &[]);
}

// The settings of --ftp=key=value.
#[derive(Default)]
struct FtpOptions {
    port: i32,
    publicIP: String,
    portRange: String,
    tlsPrivateKey: String,
    tlsPublicCert: String,
    forceTLS: bool,
}

// orFailArg is the parsed value, or the start stops with the error of the invalid `arg`.
fn orFailArg<T, E: std::fmt::Display>(parsed: std::result::Result<T, E>, arg: &str) -> T {
    match parsed {
        Ok(v) => v,
        Err(err) => {
            failStart(anyhow!("invalid arguments passed to --ftp={arg} ({err})"));
            unreachable!()
        }
    }
}

fn parseFTPArgs(args: &[String]) -> FtpOptions {
    let mut opts = FtpOptions::default();
    for arg in args {
        let tokens: Vec<&str> = arg.splitn(2, '=').collect();
        if tokens.len() != 2 {
            failStart(anyhow!("invalid arguments passed to --ftp={arg}"));
        }
        applyFTPArg(&mut opts, arg, tokens[0], tokens[1]);
    }
    opts
}

fn applyFTPArg(opts: &mut FtpOptions, arg: &str, key: &str, value: &str) {
    match key {
        "address" => applyFTPAddress(opts, arg, value),
        "passive-port-range" => opts.portRange = value.to_string(),
        "tls-private-key" => opts.tlsPrivateKey = value.to_string(),
        "tls-public-cert" => opts.tlsPublicCert = value.to_string(),
        "force-tls" => opts.forceTLS = orFailArg(crate::domain::kernel::parse::parse_bool(value), arg),
        _ => {}
    }
}

fn applyFTPAddress(opts: &mut FtpOptions, arg: &str, value: &str) {
    let (host, portStr) = orFailArg(crate::domain::kernel::net::split_host_port(value), arg);
    opts.port = orFailArg(portStr.parse::<i32>(), arg);
    if !(1..=65535).contains(&opts.port) {
        failStart(anyhow!("invalid arguments passed to --ftp={arg}, (port number must be between 1 to 65535)"));
    }
    opts.publicIP = host.to_string();
}

// Verify if only partial inputs are given for FTP(secure); the default port applies when none was given.
fn verifyPartialTLS(opts: &mut FtpOptions) {
    if opts.tlsPrivateKey == "" && opts.tlsPublicCert != "" {
        failStart(anyhow!("invalid TLS arguments provided missing private key --ftp=\"tls-private-key=path/to/private.key\""));
    }

    if opts.tlsPrivateKey != "" && opts.tlsPublicCert == "" {
        failStart(anyhow!("invalid TLS arguments provided missing public cert --ftp=\"tls-public-cert=path/to/public.crt\""));
    }
    if opts.port == 0 {
        opts.port = 8021; // Default FTP port, since no port was given.
    }
}

// srvLogger use an instance of this to log in a standard format
pub async fn startFTPServer(gw: Arc<GatewayCtx>, args: Vec<String>) {
    let mut opts = parseFTPArgs(&args);
    verifyPartialTLS(&mut opts);

    // If no TLS certs were provided, server is running in TLS for S3 API
    // we automatically make FTP also run under TLS mode.
    if gw.env().is_tls() && opts.tlsPrivateKey == "" && opts.tlsPublicCert == "" {
        (opts.tlsPrivateKey, opts.tlsPublicCert) = gw.env().tls_key_files();
    }

    let tls = opts.tlsPrivateKey != "" && opts.tlsPublicCert != "";

    if opts.forceTLS && !tls {
        failStart(anyhow!("invalid TLS arguments provided. force-tls, but missing private key --ftp=\"tls-private-key=path/to/private.key\""));
    }

    let name = if tls { "s3.lite FTP(Secure) Server" } else { "s3.lite FTP Server" };

    let tlsFiles = tls.then_some((opts.tlsPublicCert, opts.tlsPrivateKey));
    let ftpServer = match buildFTPServer(&gw, &opts.publicIP, &opts.portRange, opts.forceTLS, tlsFiles) {
        Ok(s) => s,
        Err(err) => {
            logger::Fatal(err, "unable to initialize FTP server", &[]);
            return;
        }
    };

    logger::Info(&format!("{} listening on {}", name, crate::domain::kernel::net::join_host_port(&opts.publicIP, &opts.port.to_string())), &[]);

    if let Err(err) = ftpServer.listen(listenAddress(opts.port)).await {
        failStart(anyhow!("{err}"));
    }
}

// the FTP server of the gateway: libunftp over the S3 backend, the login against the identity store, passive and active
// data connections, FTPS from the certificate and key files
fn buildFTPServer(
    gw: &Arc<GatewayCtx>,
    publicIP: &str,
    portRange: &str,
    forceTLS: bool,
    tlsFiles: Option<(String, String)>,
) -> Result<libunftp::Server<ftpDriver, FtpUser>> {
    let (store, license, version) = gw.env().banner();
    // the server lives as long as the process: the greeting is leaked once
    let greeting: &'static str = Box::leak(format!("Welcome to '{store}' FTP Server Version='{license}' License='{version}'").into_boxed_str());
    let driverGw = gw.clone();
    let mut builder = ServerBuilder::<ftpDriver, FtpUser>::with_user_detail_provider::<FtpUser>(
        Box::new(move || NewFTPDriver(driverGw.clone())),
        Arc::new(FtpUserProvider),
    )
    .authenticator(Arc::new(FtpAuthenticator { gw: gw.clone() }))
    .greeting(greeting)
    .active_passive_mode(ActivePassiveMode::ActiveAndPassive)
    .passive_host(passiveHost(publicIP))
    .ftps_required(forceTLS, forceTLS);
    if portRange != "" {
        let ports = parsePassivePorts(portRange).ok_or_else(|| anyhow!("invalid passive port range {portRange:?}, want the form 30000-40000"))?;
        builder = builder.passive_ports(ports);
    }
    if let Some((cert, key)) = tlsFiles {
        builder = builder.ftps(cert, key);
    }
    builder.build().map_err(|err| anyhow!("{err}"))
}

// the address passive mode announces: the configured public IP, or the address of the control connection
fn passiveHost(publicIP: &str) -> PassiveHost {
    match publicIP.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => PassiveHost::Ip(ip),
        Err(_) if publicIP.is_empty() => PassiveHost::FromConnection,
        Err(_) => PassiveHost::Dns(publicIP.to_string()),
    }
}

// "30000-40000" as the range of passive data ports
fn parsePassivePorts(s: &str) -> Option<std::ops::RangeInclusive<u16>> {
    let (lo, hi) = s.split_once('-')?;
    let (lo, hi) = (lo.trim().parse::<u16>().ok()?, hi.trim().parse::<u16>().ok()?);
    (lo <= hi).then_some(lo..=hi)
}

// the control connection listens on every IPv4 interface: libunftp builds the PASV reply from the local address of the
// connection and ends the control connection when that address is IPv6 (a `[::]` socket reports IPv4 clients as such)
fn listenAddress(port: i32) -> String {
    format!("0.0.0.0:{port}")
}
