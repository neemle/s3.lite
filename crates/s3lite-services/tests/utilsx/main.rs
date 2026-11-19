//! Helpers of the services that need process-wide state or a real node: the audit entry of internal activity, the TLS
//! configuration the environment shapes, and the guard that keeps a replica from replacing the content of a protected version.
#![recursion_limit = "512"]
mod audit;
mod prelude;
mod replica;
mod tls;
