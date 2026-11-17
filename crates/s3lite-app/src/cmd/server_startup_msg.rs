//! PORT OF go-src/cmd/server-startup-msg.go (196 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use std::sync::atomic::Ordering;
use s3lite_api::pkg::net as xnet;
use s3lite_api::internal::color;
use s3lite_api::internal::logger;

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

// Go: fmt.Sprintf("%<N>s", s) -- right-justify s in a field of the width encoded in formatStr.
fn sprintf_s(formatStr: &str, s: &str) -> String {
    let width: usize = formatStr.trim_start_matches('%').trim_end_matches('s').parse().unwrap_or(0);
    format!("{:>width$}", s, width = width)
}

// Go: net.SplitHostPort
fn net_SplitHostPort(hostport: &str) -> Result<(String, String)> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let end = match rest.find(']') {
            Some(e) => e,
            None => bail!("missing ']' in address"),
        };
        let h = &rest[..end];
        let after = &rest[end + 1..];
        match after.strip_prefix(':') {
            Some(p) => return Ok((h.to_string(), p.to_string())),
            None => bail!("missing port in address"),
        }
    }
    match hostport.matches(':').count() {
        0 => bail!("missing port in address"),
        1 => {
            let (h, p) = hostport.rsplit_once(':').unwrap();
            Ok((h.to_string(), p.to_string()))
        }
        _ => bail!("too many colons in address"),
    }
}

// generates format string depending on the string length and padding.
pub fn getFormatStr(strLen: usize, padding: usize) -> String {
    let formatStr = format!("{}s", strLen + padding);
    format!("%{}", formatStr)
}

// Prints the formatted startup message.
pub fn printStartupMessage(app: App, apiEndpoints: Vec<String>, err: Option<Error>) {
    let banner = "-".repeat(SrvBannerName.len());
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        logger::Startup(&color::Bold(&banner), &[]);
    }
    logger::Startup(&color::Bold(SrvBannerName), &[]);
    if let Some(err) = &err {
        if let Some(sys) = app.tele.console_sys.read().clone() {
            let msg = format!("Server startup failed with '{}', some features may be missing", err);
            // TODO(port): Send is async in Rust; fire and forget
            tokio::spawn(async move { let _ = sys.Send(&GlobalContext, &msg).await; });
        }
    }

    if !app.cfg.subnet_config.read().Registered() {
        let mut builder: Vec<u8> = Vec::new();
        startupBanner(&mut builder);
        logger::Startup(&String::from_utf8_lossy(&builder), &[]);
    }

    let strippedAPIEndpoints = stripStandardPorts(apiEndpoints, &app.rt.srv_host.read());

    // Prints credential, region and browser access.
    printServerCommonMsg(app, strippedAPIEndpoints.clone());

    // Prints `mc` cli configuration message chooses
    // first endpoint as default.
    printCLIAccessMsg(app, &strippedAPIEndpoints[0], "mys3lite");

    // Prints documentation message.
    printObjectAPIMsg();
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        logger::Startup(&color::Bold(&banner), &[]);
    }
}

// Returns true if input is IPv6
pub fn isIPv6(host: &str) -> bool {
    let h = match net_SplitHostPort(host) {
        Ok((h, _)) => h,
        Err(_) => host.to_string(),
    };
    match h.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => v6.to_ipv4_mapped().is_none(),
        _ => false,
    }
}

// strip api endpoints list with standard ports such as
// port "80" and "443" before displaying on the startup
// banner.  Returns a new list of API endpoints.
pub fn stripStandardPorts(apiEndpoints: Vec<String>, host: &str) -> Vec<String> {
    if apiEndpoints.len() == 1 {
        return apiEndpoints;
    }
    let mut newAPIEndpoints: Vec<String> = vec![String::new(); apiEndpoints.len()];
    // Check all API endpoints for standard ports and strip them.
    for (i, apiEndpoint) in apiEndpoints.iter().enumerate() {
        if xnet::ParseHTTPURL(apiEndpoint).is_err() {
            continue;
        }
        let mut u = match url::Url::parse(apiEndpoint) {
            Ok(u) => u,
            Err(_) => continue,
        };
        let hostname = u.host_str().unwrap_or("").trim_start_matches('[').trim_end_matches(']').to_string();
        if host == "" && isIPv6(&hostname) {
            // Skip all IPv6 endpoints
            continue;
        }
        let port = u.port().map(|p| p.to_string()).unwrap_or_default();
        if port == "80" && u.scheme() == "http" || port == "443" && u.scheme() == "https" {
            // u.Host = u.Hostname()
            let _ = u.set_port(None);
        }
        let mut s = u.to_string();
        if !apiEndpoint.ends_with('/') && s.ends_with('/') && u.path() == "/" {
            s.pop();
        }
        newAPIEndpoints[i] = s;
    }
    newAPIEndpoints
}

// Prints common server startup message. Prints credential, region and browser access.
pub fn printServerCommonMsg(app: App, apiEndpoints: Vec<String>) {
    // Get saved credentials.
    let cred = app.iam.active_cred.read().clone();

    // Get saved region.
    let region = app.cfg.site.read().Region();

    let apiEndpointStr = apiEndpoints.join("  ").trim().to_string();
    // Colorize the message and print.
    logger::Startup(&(color::Blue("API: ") + &color::Bold(&format!("{} ", apiEndpointStr))), &[]);
    if color::IsTerminal() && (!app.rt.server_ctxt.read().Anonymous && !app.rt.server_ctxt.read().JSON && app.cfg.api_config.permitRootAccess()) {
        logger::Startup(&(color::Blue("   RootUser: ") + &color::Bold(&format!("{} ", cred.AccessKey))), &[]);
        logger::Startup(&(color::Blue("   RootPass: ") + &color::Bold(&format!("{} \n", cred.SecretKey))), &[]);
        if region != "" {
            logger::Startup(&(color::Blue("   Region: ") + &color::Bold(&format!("{}", sprintf_s(&getFormatStr(region.len(), 2), &region)))), &[]);
        }
    }

    if app.cfg.browser_enabled.load(Ordering::SeqCst) {
        let consoleEndpointStr = stripStandardPorts(getConsoleEndpoints(app), &app.rt.srv_console_host.read()).join(" ");
        logger::Startup(&(color::Blue("WebUI: ") + &color::Bold(&format!("{} ", consoleEndpointStr))), &[]);
        if color::IsTerminal() && (!app.rt.server_ctxt.read().Anonymous && !app.rt.server_ctxt.read().JSON && app.cfg.api_config.permitRootAccess()) {
            logger::Startup(&(color::Blue("   RootUser: ") + &color::Bold(&format!("{} ", cred.AccessKey))), &[]);
            logger::Startup(&(color::Blue("   RootPass: ") + &color::Bold(&format!("{} ", cred.SecretKey))), &[]);
        }
    }

    printEventNotifiers(app);
    printLambdaTargets(app);
}

// Prints startup message for Object API access, prints link to our SDK documentation.
pub fn printObjectAPIMsg() {
    logger::Startup(&(color::Blue("\nDocs: ") + "https://s3.lite/docs/docs/"), &[]);
}

pub fn printLambdaTargets(app: App) {
    let list = app.notify.lambda_target_list.read().clone();
    let list = match list {
        Some(l) if !l.Empty() => l,
        _ => return,
    };

    let mut arnMsg = color::Blue("Object Lambda ARNs: ");
    for arn in list.List(&app.cfg.site.read().Region()) {
        arnMsg += &color::Bold(&format!("{} ", arn));
    }
    logger::Startup(&(arnMsg + "\n"), &[]);
}

// Prints bucket notification configurations.
pub fn printEventNotifiers(app: App) {
    if app.notify.notification_sys.read().is_none() {
        return;
    }

    let arns = app.notify.event_notifier.read().clone().unwrap().GetARNList();
    if arns.len() == 0 {
        return;
    }

    let mut arnMsg = color::Blue("SQS ARNs: ");
    for arn in arns {
        arnMsg += &color::Bold(&format!("{} ", arn));
    }

    logger::Startup(&(arnMsg + "\n"), &[]);
}

// Prints startup message for command line access. Prints link to our documentation
// and custom platform specific message.
pub fn printCLIAccessMsg(app: App, endPoint: &str, alias: &str) {
    // Get saved credentials.
    let cred = app.iam.active_cred.read().clone();

    const mcQuickStartGuide: &str = "https://s3.lite/docs/reference/s3.lite-mc/#quickstart";

    // Configure mc and print platform-specific connection information.
    if color::IsTerminal() && (!app.rt.server_ctxt.read().Anonymous && app.cfg.api_config.permitRootAccess()) {
        logger::Startup(&(color::Blue("\nCLI: ") + mcQuickStartGuide), &[]);
        let mcMessage = format!("$ mc alias set '{}' '{}' '{}' '{}'", alias,
            endPoint, cred.AccessKey, cred.SecretKey);
        logger::Startup(&sprintf_s(&getFormatStr(mcMessage.len(), 3), &mcMessage), &[]);
    }
}
