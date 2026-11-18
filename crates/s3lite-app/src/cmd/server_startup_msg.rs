//! PORT OF go-src/cmd/server-startup-msg.go (196 lines)
#![warn(unused_must_use)]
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
fn sprintf_s(format_str: &str, text: &str) -> String {
    let width: usize = format_str.trim_start_matches('%').trim_end_matches('s').parse().unwrap_or(0);
    format!("{text:>width$}")
}

// Go: net.SplitHostPort
fn net_split_host_port(hostport: &str) -> Result<(String, String)> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let Some(end) = rest.find(']') else { bail!("missing ']' in address") };
        let host = &rest[..end];
        let after = &rest[end + 1..];
        match after.strip_prefix(':') {
            Some(port) => return Ok((host.to_string(), port.to_string())),
            None => bail!("missing port in address"),
        }
    }
    match hostport.matches(':').count() {
        0 => bail!("missing port in address"),
        1 => {
            let (host, port) = hostport.rsplit_once(':').unwrap();
            Ok((host.to_string(), port.to_string()))
        }
        _ => bail!("too many colons in address"),
    }
}

// generates format string depending on the string length and padding.
pub(crate) fn get_format_str(str_len: usize, padding: usize) -> String {
    let format_str = format!("{}s", str_len + padding);
    format!("%{format_str}")
}

// Prints the formatted startup message.
pub(crate) fn print_startup_message(app: App, api_endpoints: Vec<String>, err: Option<Error>) {
    let banner = "-".repeat(SRV_BANNER_NAME.len());
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        logger::startup(&color::bold(&banner), &[]);
    }
    logger::startup(&color::bold(SRV_BANNER_NAME), &[]);
    if let Some(err) = &err
        && let Some(sys) = app.tele.console_sys.read().clone() {
            let message = format!("Server startup failed with '{err}', some features may be missing");
            // TODO(port): Send is async in Rust; fire and forget
            tokio::spawn(async move { let _ = sys.deliver_entry(&GLOBAL_CONTEXT, &message).await; });
        }

    let mut builder: Vec<u8> = Vec::new();
    startup_banner(&mut builder);
    logger::startup(&String::from_utf8_lossy(&builder), &[]);

    let stripped_api_endpoints = strip_standard_ports(api_endpoints, &app.rt.srv_host.read());

    // Prints credential and region.
    print_server_common_msg(app, stripped_api_endpoints.clone());

    // Prints documentation message.
    print_object_api_msg();
    if app.rt.is_dist_erasure.load(Ordering::SeqCst) {
        logger::startup(&color::bold(&banner), &[]);
    }
}

// Returns true if input is IPv6
pub(crate) fn is_i_pv6(host: &str) -> bool {
    let host_part = match net_split_host_port(host) {
        Ok((host_part, _)) => host_part,
        Err(_) => host.to_string(),
    };
    match host_part.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v6)) => v6.to_ipv4_mapped().is_none(),
        _ => false,
    }
}

// strip api endpoints list with standard ports such as
// port "80" and "443" before displaying on the startup
// banner.  Returns a new list of API endpoints.
pub(crate) fn strip_standard_ports(api_endpoints: Vec<String>, host: &str) -> Vec<String> {
    if api_endpoints.len() == 1 {
        return api_endpoints;
    }
    let mut new_api_endpoints: Vec<String> = vec![String::new(); api_endpoints.len()];
    // Check all API endpoints for standard ports and strip them.
    for (i, api_endpoint) in api_endpoints.iter().enumerate() {
        if xnet::parse_httpurl(api_endpoint).is_err() {
            continue;
        }
        let Ok(mut endpoint_url) = url::Url::parse(api_endpoint) else { continue };
        let hostname = endpoint_url.host_str().unwrap_or("").trim_start_matches('[').trim_end_matches(']').to_string();
        if host == "" && is_i_pv6(&hostname) {
            // Skip all IPv6 endpoints
            continue;
        }
        let port = endpoint_url.port().map(|port_number| port_number.to_string()).unwrap_or_default();
        if port == "80" && endpoint_url.scheme() == "http" || port == "443" && endpoint_url.scheme() == "https" {
            // u.Host = u.Hostname()
            let _ = endpoint_url.set_port(None);
        }
        let mut rendered = endpoint_url.to_string();
        if !api_endpoint.ends_with('/') && rendered.ends_with('/') && endpoint_url.path() == "/" {
            rendered.pop();
        }
        new_api_endpoints[i] = rendered;
    }
    new_api_endpoints
}

// Prints common server startup message. Prints credential and region.
pub(crate) fn print_server_common_msg(app: App, api_endpoints: Vec<String>) {
    // Get saved credentials.
    let credentials = app.iam.active_cred.read().clone();

    // Get saved region.
    let region = app.cfg.site.read().region();

    let api_endpoint_str = api_endpoints.join("  ").trim().to_string();
    // Colorize the message and print.
    logger::startup(&(color::blue("API: ") + &color::bold(&format!("{api_endpoint_str} "))), &[]);
    if color::is_terminal() && (!app.rt.server_ctxt.read().anonymous && !app.rt.server_ctxt.read().json && app.cfg.api_config.permit_root_access()) {
        logger::startup(&(color::blue("   RootUser: ") + &color::bold(&format!("{} ", credentials.access_key))), &[]);
        logger::startup(&(color::blue("   RootPass: ") + &color::bold(&format!("{} \n", credentials.secret_key))), &[]);
        if region != "" {
            logger::startup(&(color::blue("   Region: ") + &color::bold(&sprintf_s(&get_format_str(region.len(), 2), &region))), &[]);
        }
    }

    print_event_notifiers(app);
}

// Prints startup message for Object API access, prints link to our SDK documentation.
pub(crate) fn print_object_api_msg() {
    logger::startup(&(color::blue("\nDocs: ") + "https://s3.lite/docs/docs/"), &[]);
}

// Prints bucket notification configurations.
pub(crate) fn print_event_notifiers(app: App) {
    if app.notify.notification_sys.read().is_none() {
        return;
    }

    let arns = app.notify.event_notifier.read().clone().unwrap().get_arn_list();
    if arns.is_empty() {
        return;
    }

    let mut arn_msg = color::blue("SQS ARNs: ");
    for arn in arns {
        arn_msg += &color::bold(&format!("{arn} "));
    }

    logger::startup(&(arn_msg + "\n"), &[]);
}

#[cfg(test)]
mod tests;
