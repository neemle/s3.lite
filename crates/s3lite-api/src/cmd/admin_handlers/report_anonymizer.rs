use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::constants::{ANONYMIZE_PARAM, ANONYMIZE_STRICT, POOL_ARGUMENT, SERVER_COMMAND};
use crate::cmd::admin_handlers::host_anonymizer::HostAnonymizer;

/// What the health report shows instead of the hosts, when the request asks for the `strict` anonymization.
pub(crate) struct ReportAnonymizer {
    pub strict: bool,
    pub hosts: HostAnonymizer,
    pub distributed: bool,
    pub local_node_name: String,
}

impl ReportAnonymizer {
pub(crate) fn new(app: &'static AppState, query: &url::Values) -> ReportAnonymizer {
        let host = app.host_ports();
        ReportAnonymizer {
            strict: query.get_value(ANONYMIZE_PARAM) == ANONYMIZE_STRICT,
            hosts: HostAnonymizer::of_deployment(app.host_ports()),
            distributed: host.node.is_dist_erasure(),
            local_node_name: host.node.local_node_name(),
        }
    }

// anonAddr - Anonymizes hosts in given input string
    // (only if the anonymize param is set to strict).
    pub(crate) fn address(&self, address: &str) -> String {
        if !self.strict {
            return address.to_string();
        }
        // If the given addr doesn't contain any of the hosts it is returned as is. Can happen for drive paths in
        // non-distributed mode
        self.hosts.get(address).cloned().unwrap_or_else(|| address.to_string())
    }

// anonymizedAddr - Updated the addr of the node info with anonymized one
    pub(super) fn node(&self, info: &mut dyn admin_types::NodeInfo) {
        info.set_addr(&self.address(&info.get_addr()));
    }

/// Adds the nodes to the list of a section of the report, with their addresses anonymized.
    pub(super) fn collect<T: admin_types::NodeInfo>(&self, section: &mut Vec<T>, nodes: impl IntoIterator<Item = T>) {
        for mut node in nodes {
            self.node(&mut node);
            section.push(node);
        }
    }

pub(super) fn process(&self, info: &mut admin_types::ProcInfo) {
        info.cmd_line = self.cmd_line(&info.cmd_line);
        self.node(info);
    }

pub(crate) fn cmd_line(&self, cmd_line: &str) -> String {
        if !self.strict {
            return cmd_line.to_string();
        }
        if !self.distributed {
            // FS mode - single server - hard code to `server1`
            return cmd_line.replace(self.local_node_name.as_str(), "server1");
        }
        // stays unchanged in the anonymized version
        let cmd_line_without_pools = SERVER_COMMAND.replace_all(cmd_line, "${1}${2}").to_string();
        // to be anonymized
        let pools_args = SERVER_COMMAND.replace_all(cmd_line, "${3}").to_string();
        let anon_pools = if pools_args.contains('{') && pools_args.contains('}') { Self::ellipses_pools(&pools_args) } else { self.plain_pools(&pools_args) };
        cmd_line_without_pools + &anon_pools.join(" ")
    }

/// No ellipses pattern. Anonymize host name from every pool arg
    fn plain_pools(&self, pools_args: &str) -> Vec<String> {
        pools_args.split_whitespace().map(|pool| self.address(pool)).collect()
    }

/// Replaces the server prefix/suffix with anonymized ones.
    fn ellipses_pools(pools_args: &str) -> Vec<String> {
        POOL_ARGUMENT
            .captures_iter(pools_args)
            .map(|captures| Self::anonymize_pool_groups(captures.iter().map(|group| group.map_or(String::new(), |group| group.as_str().to_string())).collect()))
            .collect()
    }

/// The groups of one pool argument with the server prefix and suffix hashed, joined without the whole match.
    fn anonymize_pool_groups(mut groups: Vec<String>) -> String {
        for (index, label) in [(1, "spfx"), (3, "ssfx")] {
            if !groups[index].is_empty() {
                groups[index] = format!("{}{}", label, crc32fast::hash(groups[index].as_bytes()));
            }
        }
        // Remove the original pools args present at index 0
        groups[1..].join("")
    }

fn network(&self, network: &HashMap<String, String>) -> HashMap<String, String> {
        network.iter().map(|(endpoint, status)| (self.address(endpoint), status.clone())).collect()
    }

fn drives(&self, drives: &[admin_types::Disk]) -> Vec<admin_types::Disk> {
        drives.iter().map(|drive| admin_types::Disk { endpoint: self.address(&drive.endpoint), ..drive.clone() }).collect()
    }

pub(crate) fn server(&self, server: &admin_types::ServerProperties) -> admin_types::ServerInfo {
        admin_types::ServerInfo {
            state: server.state.clone(),
            endpoint: self.address(&server.endpoint),
            uptime: server.uptime,
            version: server.version.clone(),
            commit_id: server.commit_id.clone(),
            network: self.network(&server.network),
            drives: self.drives(&server.disks),
            // i64::MAX indicates that the pool number is unset.
            pool_number: match server.pool_numbers[..] {
                [only] => only,
                _ => i64::MAX,
            },
            pool_numbers: server.pool_numbers.clone(),
            mem_stats: admin_types::MemStats {
                alloc: server.mem_stats.alloc,
                total_alloc: server.mem_stats.total_alloc,
                mallocs: server.mem_stats.mallocs,
                frees: server.mem_stats.frees,
                heap_alloc: server.mem_stats.heap_alloc,
            },
            go_max_procs: server.go_max_procs,
            num_cpu: server.num_cpu,
            runtime_version: server.runtime_version.clone(),
            gc_stats: server.gc_stats.clone(),
            srv_env_vars: server.srv_env_vars.clone(),
            ..Default::default()
        }
    }
}
