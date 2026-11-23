use crate::internal::handlers::proxy::part_01_x_forwarded_for::SourceIPTrust::TrustAnyPeer;
use crate::internal::handlers::proxy::part_01_x_forwarded_for::SourceIPTrust::TrustListedPeers;
use crate::internal::handlers::proxy::part_01_x_forwarded_for::SourceIPTrust::TrustNoPeer;
use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;
use crate::internal::handlers::proxy::constants::{ENV_TRUSTED_PROXIES, ENV_XFF_HEADER, FORWARDED, MAX_FORWARDED_HOPS, TRUST_NO_PROXIES, X_FORWARDED_FOR, X_REAL_IP};
use crate::internal::handlers::proxy::source_ip_trust::SourceIPTrust;
use crate::internal::handlers::proxy::source_req::SourceReq;
use crate::internal::handlers::proxy::ip_forwarded::{canonical_source_ip, first_forwarded_for, forwarded_for_addr, hdr_values, last_value, net_parse_ip, real_ip_or_forwarded, remote_addr, trusts_forwarded_headers};

// SourceTrust is the trust decision about the source address a request claims, made once at start and handed to everything that
// reads a request (the connection facts of the server carry it, the request head holds it). The default trusts any peer and
// honours X-Forwarded-For, which is what an unset environment means.
#[derive(Clone, Debug)]
pub struct SourceTrust {
    pub(super) policy: SourceIPTrust,
    pub(super) proxies: config::TrustedProxies,
    // enableXFFHeader carries upstream's X-Forwarded-For parsing switch. It applies
    // within whichever trust policy is in force, and is orthogonal to it.
    pub(super) xff_header_enabled: bool,
}

impl Default for SourceTrust {
    fn default() -> SourceTrust {
        SourceTrust::trust_any_peer()
    }
}

impl SourceTrust {
const fn trust_any_peer() -> SourceTrust {
        SourceTrust { policy: TrustAnyPeer, proxies: config::TrustedProxies(Vec::new()), xff_header_enabled: true }
    }

// The default trust, for a request head that was not given one (a request that did not come through a server).
    pub fn any_peer() -> &'static SourceTrust {
        static ANY_PEER: SourceTrust = SourceTrust::trust_any_peer();
        &ANY_PEER
    }

// The trust policy of the process environment, to be read after the environment files are loaded: a policy read earlier
    // would miss every deployment that configures s3.lite through an environment file and would silently leave the historical
    // trust-any-peer mode in place. A malformed value yields trustNoPeer alongside the error, so that a caller which fails to
    // check the error still fails closed.
    pub fn from_env() -> (SourceTrust, Option<Error>) {
        let xff_header_enabled = env::get_value(ENV_XFF_HEADER, config::ENABLE_ON) == config::ENABLE_ON;
        // Read through LookupEnv rather than env.Get, which discards the error from a
        // remote env:// lookup and hands back the empty string. That would read here
        // as "unset" and quietly reinstate the trust-any-peer default: a fetch that
        // failed is not a statement that no proxy is trusted.
        let (mut trust, error) = match env::lookup_env(ENV_TRUSTED_PROXIES) {
            Err(error) => (SourceTrust::default().closed(), Some(config::errorf(format!("{} could not be read: {}", ENV_TRUSTED_PROXIES, error)))),
            Ok((value, _, _)) => SourceTrust::lookup(&value),
        };
        trust.xff_header_enabled = xff_header_enabled;
        (trust, error)
    }

// lookupSourceIPTrust derives the trust policy from EnvTrustedProxies. A
    // malformed allow-list yields trustNoPeer alongside the error, so that a caller
    // which fails to check the error still fails closed.
    pub fn lookup(proxies: &str) -> (SourceTrust, Option<Error>) {
        let lowered = proxies.trim().to_lowercase();
        if lowered.is_empty() {
            return (SourceTrust::default(), None);
        }
        if lowered == TRUST_NO_PROXIES || lowered == config::ENABLE_OFF {
            return (SourceTrust::default().closed(), None);
        }
        let prefixes = match config::parse_trusted_proxies(proxies, ENV_TRUSTED_PROXIES) {
            Err(error) => return (SourceTrust::default().closed(), Some(error)),
            Ok(parsed) => parsed,
        };
        if prefixes.len() == 0 {
            // Separators and nothing else. The value is not blank, so it was written
            // on purpose, yet it names no proxy. Falling back to the permissive
            // default here would answer a deliberate configuration with the one
            // behavior it cannot have been asking for.
            let error = config::errorf(format!("{} {:?} names no proxy", ENV_TRUSTED_PROXIES, proxies));
            return (SourceTrust::default().closed(), Some(error));
        }
        (SourceTrust { policy: TrustListedPeers, proxies: prefixes, xff_header_enabled: true }, None)
    }

// The policy that believes no forwarded header from anyone.
    fn closed(self) -> SourceTrust {
        SourceTrust { policy: TrustNoPeer, proxies: config::TrustedProxies::default(), ..self }
    }

pub fn policy(&self) -> SourceIPTrust {
        self.policy
    }

// The allow-listed peers (empty unless the policy lists peers).
    pub fn proxies(&self) -> &config::TrustedProxies {
        &self.proxies
    }
}

impl SourceTrust {
pub(super) fn source_ip_from_headers(&self, source_request: &SourceReq<'_>) -> String {
        match self.policy {
            TrustNoPeer => String::new(),
            TrustListedPeers if !self.peer_may_forward(source_request) => String::new(),
            TrustListedPeers => self.forwarded_source_ip(source_request),
            TrustAnyPeer => self.unverified_source_ip(source_request),
        }
    }

// unverifiedSourceIP reads the headers the way s3.lite always has, taking the
    // left-most X-Forwarded-For entry and falling back through X-Real-IP to RFC 7239
    // Forwarded. Every value here is a claim by whoever sent it.
    fn unverified_source_ip(&self, source_request: &SourceReq<'_>) -> String {
        let address = if self.xff_header_enabled { first_forwarded_for(source_request) } else { String::new() };
        if address != "" {
            return address;
        }
        real_ip_or_forwarded(source_request)
    }
}

impl SourceTrust {
// forwardedSourceIP resolves the client address for a request whose peer is an
    // allow-listed proxy.
    //
    // The forwarding chains are read right-to-left, stepping over entries that name
    // a configured proxy, and the first remaining address wins. That direction is
    // what makes the header usable: each proxy appends the peer it actually saw, so
    // an entry a client injected sits to the left of the one its proxy wrote, and
    // the walk stops before reaching it.
    //
    // That holds only while the allow-list names proxies. A list broad enough to
    // cover addresses clients also occupy makes those clients skippable too, and the
    // walk then continues past a real client into whatever it placed to the left. A
    // broad list therefore does not merely trust more peers - it lets those peers
    // forge. Configure proxy addresses, not the subnet the proxies sit in.
    //
    // X-Real-IP carries no chain and so cannot be checked against the allow-list; it
    // is taken at face value, and only when the chain headers yield nothing. The
    // deployment contract is that a configured proxy overwrites whichever headers it
    // sets. A proxy that instead relays a client's copy is choosing to let the
    // client answer this question, and no amount of parsing here can undo that.
    //
    // Note this orders the headers differently from getSTSLDAPTrustedProxySourceIP
    // (cmd/sts-handlers.go), which prefers X-Real-IP. Neither order is safe for
    // every proxy - preferring X-Real-IP is wrong where the proxy authors only
    // X-Forwarded-For and relays the client's X-Real-IP (AWS ALB), and preferring
    // X-Forwarded-For is wrong in the mirror case (an nginx that sets only
    // X-Real-IP). The chain-validated header is preferred here because this decides
    // access control rather than rate-limit bucketing, so the value that can be
    // checked against the allow-list should win; it also keeps the header precedence
    // identical to the default mode. Deployments whose proxy authors only X-Real-IP
    // must strip X-Forwarded-For at the edge.
    pub(crate) fn forwarded_source_ip(&self, source_request: &SourceReq<'_>) -> String {
        if self.xff_header_enabled {
            let address = self.untrusted_hop(&hdr_values(source_request, X_FORWARDED_FOR), canonical_source_ip);
            if address != "" {
                return address;
            }
        }
        let address = canonical_source_ip(&last_value(&hdr_values(source_request, X_REAL_IP)));
        if address != "" {
            return address;
        }
        self.untrusted_hop(&hdr_values(source_request, FORWARDED), forwarded_for_addr)
    }

// untrustedHop walks a forwarding chain from the right and returns the first
    // address that is not itself a trusted hop, using addrOf to read one element.
    //
    // values holds the header's lines in the order received; repeated field lines
    // are equivalent to one comma-joined line, and proxies disagree on which they
    // emit - Go's reverse proxy and nginx rewrite a single line, while HAProxy's
    // forwardfor adds a second. Reading only the first would leave a client's own
    // line ahead of the proxy's, which is the position this walk exists to step over.
    //
    // The scan runs backwards over the raw text rather than over a split slice, so
    // that a long chain costs no allocation.
    pub(crate) fn untrusted_hop(&self, values: &[String], addr_of: fn(&str) -> String) -> String {
        let mut budget = MAX_FORWARDED_HOPS;
        for line in values.iter().rev() {
            if budget <= 0 {
                break;
            }
            if let Some(address) = self.untrusted_in_line(line, &mut budget, addr_of) {
                return address;
            }
        }
        String::new()
    }

// The first address of one header line, read from the right, that is not a trusted hop; every element read costs one hop.
    fn untrusted_in_line(&self, line: &str, budget: &mut i32, addr_of: fn(&str) -> String) -> Option<String> {
        let mut entry: &str = line;
        while entry.len() > 0 && *budget > 0 {
            let (rest, element) = match entry.rfind(',') {
                Some(comma) => (&entry[..comma], &entry[comma + 1..]),
                None => ("", entry),
            };
            entry = rest;
            let address = addr_of(element);
            if address != "" && !self.is_trusted_hop(&address) {
                return Some(address);
            }
            *budget -= 1;
        }
        None
    }

// isTrustedHop reports whether a chain entry names one of the configured
    // proxies, and so is an address to step over rather than attribute a request to.
    //
    // This deliberately does not extend the loopback exemption peerMayForward
    // grants. Loopback is trusted as a *peer* because the local front-ends connect
    // from there; a 127.0.0.1 entry inside a forwarding chain is just an address,
    // and stepping over it would discard a real answer in favor of whatever sits
    // further left.
    pub(crate) fn is_trusted_hop(&self, address: &str) -> bool {
        self.proxies.includes(address)
    }

// peerMayForward reports whether the request's TCP peer is allowed to speak for
    // someone else.
    //
    // Loopback is always allowed, configured or not: a front-end on the same host
    // reaches the S3 layer over 127.0.0.1 and declares the client with
    // X-Forwarded-For, so excluding loopback would attribute every such request to
    // the server itself.
    pub(crate) fn peer_may_forward(&self, source_request: &SourceReq<'_>) -> bool {
        let peer = canonical_source_ip(&remote_addr(source_request));
        if peer == "" {
            return false;
        }
        if net_parse_ip(&peer).is_some_and(|ip| ip.is_loopback()) {
            return true;
        }
        self.proxies.includes(&peer)
    }

// Whether the source-address headers already present on a request may be believed.
    pub(super) fn trusts_forwarded_headers(&self, source_request: &SourceReq<'_>) -> bool {
        match self.policy {
            TrustNoPeer => false,
            TrustListedPeers => self.peer_may_forward(source_request),
            TrustAnyPeer => true,
        }
    }
}
