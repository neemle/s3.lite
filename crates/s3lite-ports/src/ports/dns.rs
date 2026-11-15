//! DNS record store port (Go `dns.Store`, internal/config/dns/store.go). The trait is owned by crate `s3lite-etcd` next to
//! its two implementations (CoreDNS over etcd, the operator DNS client); this module is the port-side name.
pub use s3lite_etcd::internal::config::dns::Store as DnsStore;
