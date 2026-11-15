//! PORT OF go-src/cmd/ftp-server.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::env::{env, authentication_failed};
use crate::prelude::*;
use crate::internal::logger;
use crate::vendor::ftp; // goftp.io/server/v2
use once_cell::sync::Lazy;

pub static globalRemoteFTPClientTransport: Lazy<Arc<dyn crate::vendor::net_http::RoundTripper>> = Lazy::new(|| env().client_transport());

// srvLogger use an instance of this to log in a standard format
#[derive(Debug, Clone, Default)]
pub struct srvLogger {}

impl ftp::Logger for srvLogger {
    // Print implement Logger
    fn Print(&self, sessionID: &str, message: &dyn std::fmt::Display) {
        let log = self;
        if env().debug_log() {
            println!("{} {}", sessionID, message);
        }
    }

    // Printf implement Logger
    fn Printf(&self, sessionID: &str, args: std::fmt::Arguments<'_>) {
        if env().debug_log() {
            if sessionID != "" {
                println!("{} {}", sessionID, args);
            } else {
                println!("{}", args);
            }
        }
    }

    // PrintCommand implement Logger
    fn PrintCommand(&self, sessionID: &str, command: &str, params: &str) {
        let log = self;
        if env().debug_log() {
            if command == "PASS" {
                println!("{} > PASS ****", sessionID);
            } else {
                println!("{} > {} {}", sessionID, command, params);
            }
        }
    }

    // PrintResponse implement Logger
    fn PrintResponse(&self, sessionID: &str, code: i32, message: &str) {
        let log = self;
        if env().debug_log() {
            println!("{} < {} {}", sessionID, code, message);
        }
    }
}

pub async fn startFTPServer(args: Vec<String>) {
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
    if env().is_tls() && tlsPrivateKey == "" && tlsPublicCert == "" {
        (tlsPrivateKey, tlsPublicCert) = env().tls_key_files();
    }

    let tls = tlsPrivateKey != "" && tlsPublicCert != "";

    if forceTLS && !tls {
        logger::Fatal(anyhow!("invalid TLS arguments provided. force-tls, but missing private key --ftp=\"tls-private-key=path/to/private.key\""), "unable to start FTP server", &[]);
    }

    let mut name = "s3.lite FTP Server";
    if tls {
        name = "s3.lite FTP(Secure) Server";
    }

    let ftpServer = match ftp::NewServer(ftp::Options {
        Name: name.to_string(),
        WelcomeMessage: {
            let (store, license, version) = env().banner();
            format!("Welcome to '{}' FTP Server Version='{}' License='{}'", store, license, version)
        },
        Driver: NewFTPDriver(),
        Port: port,
        Perm: ftp::NewSimplePerm("nobody", "nobody"),
        TLS: tls,
        KeyFile: tlsPrivateKey,
        CertFile: tlsPublicCert,
        ExplicitFTPS: tls,
        Logger: Box::new(srvLogger {}),
        PassivePorts: portRange,
        PublicIP: publicIP.clone(),
        ForceTLS: forceTLS,
        ..Default::default()
    }) {
        Ok(s) => s,
        Err(err) => {
            logger::Fatal(err, "unable to initialize FTP server", &[]);
            return;
        }
    };

    logger::Info(&format!("{} listening on {}", name, crate::domain::kernel::net::join_host_port(&publicIP, &port.to_string())), &[]);

    if let Err(err) = ftpServer.ListenAndServe().await {
        logger::Fatal(err, "unable to start FTP server", &[]);
    }
}
