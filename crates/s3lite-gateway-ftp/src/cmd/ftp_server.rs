//! PORT OF go-src/cmd/ftp-server.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::env::{authentication_failed, GatewayCtx};
use crate::prelude::*;
use crate::internal::logger;
use libunftp::options::{ActivePassiveMode, FtpsRequired, PassiveHost};
use libunftp::ServerBuilder;
use once_cell::sync::Lazy;

// srvLogger use an instance of this to log in a standard format
pub async fn startFTPServer(gw: Arc<GatewayCtx>, args: Vec<String>) {
    let mut port: i32 = 0;
    let mut publicIP = String::new();
    let mut portRange = String::new();
    let mut tlsPrivateKey = String::new();
    let mut tlsPublicCert = String::new();
    let mut forceTLS = false;

    for arg in &args {
        let tokens: Vec<&str> = arg.splitn(2, "=").collect();
        if tokens.len() != 2 {
            logger::Fatal(anyhow!("invalid arguments passed to --ftp={}", arg), "unable to start FTP server", &[]);
        }
        match tokens[0] {
            "address" => {
                let (host, portStr) = match crate::domain::kernel::net::split_host_port(tokens[1]) {
                    Ok(v) => v,
                    Err(err) => {
                        logger::Fatal(anyhow!("invalid arguments passed to --ftp={} ({})", arg, err), "unable to start FTP server", &[]);
                        unreachable!()
                    }
                };
                port = match portStr.parse::<i32>() {
                    Ok(p) => p,
                    Err(err) => {
                        logger::Fatal(anyhow!("invalid arguments passed to --ftp={} ({})", arg, err), "unable to start FTP server", &[]);
                        unreachable!()
                    }
                };
                if port < 1 || port > 65535 {
                    logger::Fatal(anyhow!("invalid arguments passed to --ftp={}, (port number must be between 1 to 65535)", arg), "unable to start FTP server", &[]);
                }
                publicIP = host.to_string();
            }
            "passive-port-range" => {
                portRange = tokens[1].to_string();
            }
            "tls-private-key" => {
                tlsPrivateKey = tokens[1].to_string();
            }
            "tls-public-cert" => {
                tlsPublicCert = tokens[1].to_string();
            }
            "force-tls" => {
                forceTLS = match crate::domain::kernel::parse::parse_bool(tokens[1]) {
                    Ok(b) => b,
                    Err(err) => {
                        logger::Fatal(anyhow!("invalid arguments passed to --ftp={} ({})", arg, err), "unable to start FTP server", &[]);
                        unreachable!()
                    }
                };
            }
            _ => {}
        }
    }

    // Verify if only partial inputs are given for FTP(secure)
    {
        if tlsPrivateKey == "" && tlsPublicCert != "" {
            logger::Fatal(anyhow!("invalid TLS arguments provided missing private key --ftp=\"tls-private-key=path/to/private.key\""), "unable to start FTP server", &[]);
        }

        if tlsPrivateKey != "" && tlsPublicCert == "" {
            logger::Fatal(anyhow!("invalid TLS arguments provided missing public cert --ftp=\"tls-public-cert=path/to/public.crt\""), "unable to start FTP server", &[]);
        }
        if port == 0 {
            port = 8021; // Default FTP port, since no port was given.
        }
    }

    // If no TLS certs were provided, server is running in TLS for S3 API
    // we automatically make FTP also run under TLS mode.
    if gw.env().is_tls() && tlsPrivateKey == "" && tlsPublicCert == "" {
        (tlsPrivateKey, tlsPublicCert) = gw.env().tls_key_files();
    }

    let tls = tlsPrivateKey != "" && tlsPublicCert != "";

    if forceTLS && !tls {
        logger::Fatal(anyhow!("invalid TLS arguments provided. force-tls, but missing private key --ftp=\"tls-private-key=path/to/private.key\""), "unable to start FTP server", &[]);
    }

    let mut name = "s3.lite FTP Server";
    if tls {
        name = "s3.lite FTP(Secure) Server";
    }

    let ftpServer = match buildFTPServer(&gw, &publicIP, &portRange, forceTLS, tls.then(|| (tlsPublicCert, tlsPrivateKey))) {
        Ok(s) => s,
        Err(err) => {
            logger::Fatal(err, "unable to initialize FTP server", &[]);
            return;
        }
    };

    logger::Info(&format!("{} listening on {}", name, crate::domain::kernel::net::join_host_port(&publicIP, &port.to_string())), &[]);

    if let Err(err) = ftpServer.listen(listenAddress(port)).await {
        logger::Fatal(anyhow!("{}", err), "unable to start FTP server", &[]);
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
    let greeting: &'static str = Box::leak(format!("Welcome to '{}' FTP Server Version='{}' License='{}'", store, license, version).into_boxed_str());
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
        let ports = parsePassivePorts(portRange).ok_or_else(|| anyhow!("invalid passive port range {:?}, want the form 30000-40000", portRange))?;
        builder = builder.passive_ports(ports);
    }
    if let Some((cert, key)) = tlsFiles {
        builder = builder.ftps(cert, key);
    }
    builder.build().map_err(|err| anyhow!("{}", err))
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

// the control connection listens on every interface (dual stack when IPv6 is available)
fn listenAddress(port: i32) -> String {
    if std::net::TcpListener::bind(("::", port as u16)).is_ok() {
        return format!("[::]:{}", port);
    }
    format!("0.0.0.0:{}", port)
}
