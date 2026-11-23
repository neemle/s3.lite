use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;

// Originally from https://github.com/gorilla/handlers with following license
// https://raw.githubusercontent.com/gorilla/handlers/master/LICENSE, forked
// and heavily modified for s3.lite's internal needs.









 // TODO(port): pkg/env

// De-facto standard header keys.
pub(crate) const X_FORWARDED_FOR: &str = "X-Forwarded-For";

pub(crate) const X_FORWARDED_HOST: &str = "X-Forwarded-Host";

pub(crate) const X_FORWARDED_PORT: &str = "X-Forwarded-Port";

pub(crate) const X_FORWARDED_PROTO: &str = "X-Forwarded-Proto";

pub(crate) const X_FORWARDED_SCHEME: &str = "X-Forwarded-Scheme";

pub(crate) const X_REAL_IP: &str = "X-Real-IP";

// RFC7239 defines a new "Forwarded: " header designed to replace the
// existing use of X-Forwarded-* headers.
// e.g. Forwarded: for=192.0.2.60;proto=https;by=203.0.113.43
pub(crate) const FORWARDED: &str = "Forwarded";

// Allows for a sub-match of the first value after 'for=' to the next
// comma, semi-colon or space. The match is case-insensitive.
pub(crate) static FOR_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:for=)([^(;|,| )]+)(.*)").unwrap());

// Allows for a sub-match for the first instance of scheme (http|https)
// prefixed by 'proto='. The match is case-insensitive.
pub(crate) static PROTO_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(;|,| )+(?:proto=)(https|http)").unwrap());

// Environment variables governing how much of a request's claimed source address
// the server is willing to believe.

// EnvXFFHeader disables processing of X-Forwarded-For, and only of
// X-Forwarded-For. Inherited from upstream with its meaning deliberately
// unchanged: it is a parsing switch, not a trust boundary. Setting it to
// "off" still leaves X-Real-IP and RFC 7239 Forwarded honored, so it is not
// a way to stop a client naming its own address - EnvTrustedProxies is.
pub(crate) const ENV_XFF_HEADER: &str = "_S3LITE_API_XFF_HEADER";

// EnvTrustedProxies selects the trust policy. Unset honors forwarded headers
// from any peer, which is the historical behavior; TrustNoProxies believes
// none of them; anything else is a list of peer addresses and CIDR blocks
// whose headers are honored, which turns the source address from a claim any
// client can make into one only a named proxy can make.
pub const ENV_TRUSTED_PROXIES: &str = "S3LITE_API_TRUSTED_PROXIES";

// TrustNoProxies is the EnvTrustedProxies value that believes no forwarded
// source-address header from anyone, whichever of the three it arrives in.
pub(crate) const TRUST_NO_PROXIES: &str = "none";

// maxForwardedHops bounds how far back along a chain the walk will look.
//
// Real chains are a handful of hops and the answer sits at the right-hand end,
// so this is far above anything a deployment produces. It exists because the
// chain arrives from the network: without it, a client behind a trusted proxy
// could spend a megabyte of header on a walk this server has to finish. Running
// out of budget yields no address, so the request falls back to the peer - the
// same safe direction as a chain of entirely trusted hops.
pub(crate) const MAX_FORWARDED_HOPS: i32 = 100;
