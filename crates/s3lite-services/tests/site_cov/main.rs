//! The arms of site replication that the happy paths of `tests/site` do not reach: the healing steps run on a status that is
//! built by hand, and the peers and drives that fail at a chosen call. The sites are those of `tests/site`.
#![recursion_limit = "512"]
#[path = "../site/fixture.rs"]
#[allow(dead_code, unused_imports, reason = "the fixture of tests/site, of which only a part is used here")]
mod fixture;
#[path = "../site/heal_support.rs"]
#[allow(dead_code, reason = "the support of tests/site, of which only a part is used here")]
mod heal_support;
mod status_info;
mod heal_bucket;
mod peer_handlers;
mod heal_config;
mod heal_iam;
mod sync_sweeps;
mod topology_more;
mod tombstones;
mod object_layer_sweeps;
mod broken_peer;
mod ldap_peers;
mod dns_peers;
mod setup_more;
mod peers_iam_more;
mod gone_services;
mod outage_sweeps;
mod status_entities;
mod peers_more;
mod joining;
mod peers_third;
mod heal_config_more;
mod heal_iam_temp;
mod gap_batch;
mod gap_batch2;
mod heal_routine;
mod bad_endpoints;
mod missing_bucket;
mod openid_site;
mod equal_sites;
