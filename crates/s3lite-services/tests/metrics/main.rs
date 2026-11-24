//! The metrics of a running node, scraped through the entry points of the router: the legacy and v2 endpoints, the v3
//! groups, the realtime metrics of the admin API and the authorization of a scrape.
#![recursion_limit = "512"]
mod authorize;
mod bare_node;
mod drive_faults;
mod fake_target;
mod heal_metrics;
mod idle_state;
mod legacy;
mod realtime;
mod support;
mod v2_idle;
mod v2_resource;
mod v2_traffic;
mod v2_usage;
mod v3_cluster;
mod v3_gaps;
mod v3_requests;
mod v3_system;
mod v2_dependencies;
