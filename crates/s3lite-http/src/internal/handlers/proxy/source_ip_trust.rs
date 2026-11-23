use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;

// sourceIPTrust decides which peers may tell the server where a request came
// from. The address they choose becomes aws:SourceIp and the audit client
// address, so this is an access-control decision, not a logging preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceIPTrust {
    // trustAnyPeer honors forwarded headers from whoever sent them. Historical
    // default, sound only where every route to the API port passes through a
    // proxy that overwrites those headers.
    TrustAnyPeer = 0,

    // trustNoPeer ignores forwarded headers; the source address is the TCP peer.
    TrustNoPeer = 1,

    // trustListedPeers honors forwarded headers only from allow-listed peers.
    TrustListedPeers = 2,
}
